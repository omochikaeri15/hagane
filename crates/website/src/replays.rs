use std::cell::RefCell;
use std::collections::HashMap;

use tracing::{info, warn};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{FileSystemDirectoryHandle, FileSystemGetDirectoryOptions};

use foundry::domains::sandbox::replay::{Rack, Racked};

use crate::platform::battle::{ShelfCommand, Shelved};
use crate::worker::{self, Engine};

pub(crate) const FOLDER: &str = "replays";

const INDEX: &str = "index.bin";
const RECORDING: &str = "rec";
const BUNDLE: &str = "bcv";
const UNKNOWN: &str = "that replay is no longer in the library";
const UNMOVED: &str = "that cannot be moved there";
const UNNAMED: &str = "that name cannot be used here";

#[derive(Default)]
struct Library {
    dir: Option<FileSystemDirectoryHandle>,
    sought: bool,
    rack: Option<Rack>,
    memory: HashMap<String, Vec<u8>>,
}

thread_local! {
    static LIBRARY: RefCell<Library> = RefCell::new(Library::default());
}

async fn seat(dir: &FileSystemDirectoryHandle, name: &str) -> Result<FileSystemDirectoryHandle, JsValue> {
    let options = FileSystemGetDirectoryOptions::new();

    options.set_create(true);

    JsFuture::from(dir.get_directory_handle_with_options(name, &options)).await?.dyn_into()
}

async fn folder(engine: &Engine) -> Option<FileSystemDirectoryHandle> {
    if LIBRARY.with(|library| library.borrow().sought) {
        return LIBRARY.with(|library| library.borrow().dir.clone());
    }

    let dir = match engine.root.as_ref() {
        Some(root) => seat(root, FOLDER)
            .await
            .inspect_err(|err| warn!("Browser storage gave no place for saved replays, they last until the page closes: {}", worker::describe(err.clone())))
            .ok(),
        None => None,
    };

    info!(lasting = dir.is_some(), "The replay library was sought");
    LIBRARY.with(|library| {
        let mut library = library.borrow_mut();

        library.sought = true;
        library.dir = dir.clone();
    });

    dir
}

fn file(racked: &Racked) -> String {
    format!("{}.{}", racked.id, if racked.bundle { BUNDLE } else { RECORDING })
}

async fn read(dir: Option<&FileSystemDirectoryHandle>, name: &str) -> Option<Vec<u8>> {
    match dir {
        Some(dir) => worker::read_root(dir, name).await,
        None => LIBRARY.with(|library| library.borrow().memory.get(name).cloned()),
    }
}

async fn write(dir: Option<&FileSystemDirectoryHandle>, name: &str, bytes: &[u8]) -> Result<(), String> {
    match dir {
        Some(dir) => worker::write_root(dir, name, bytes).await.map_err(worker::describe),
        None => {
            LIBRARY.with(|library| library.borrow_mut().memory.insert(name.to_owned(), bytes.to_vec()));

            Ok(())
        }
    }
}

async fn erase(dir: Option<&FileSystemDirectoryHandle>, name: &str) {
    let Some(dir) = dir else {
        LIBRARY.with(|library| library.borrow_mut().memory.remove(name));

        return;
    };

    if JsFuture::from(dir.get_file_handle(name)).await.is_err() {
        return;
    }

    if let Err(err) = JsFuture::from(dir.remove_entry(name)).await {
        warn!("{name} could not be removed from the replay library: {}", worker::describe(err));
    }
}

pub(crate) async fn rack(engine: &Engine) -> Rack {
    if let Some(held) = LIBRARY.with(|library| library.borrow().rack.clone()) {
        return held;
    }

    let dir = folder(engine).await;
    let rack = read(dir.as_ref(), INDEX)
        .await
        .and_then(|bytes| postcard::from_bytes::<Rack>(&bytes).inspect_err(|err| warn!("The replay library's list could not be read back: {err}")).ok())
        .unwrap_or_default();

    LIBRARY.with(|library| library.borrow_mut().rack = Some(rack.clone()));

    rack
}

async fn settle(engine: &Engine, rack: &Rack) -> Result<(), String> {
    let dir = folder(engine).await;
    let bytes = postcard::to_allocvec(rack).map_err(|err| format!("the replay library's list could not be encoded: {err}"))?;

    LIBRARY.with(|library| library.borrow_mut().rack = Some(rack.clone()));
    write(dir.as_ref(), INDEX, &bytes).await
}

pub(crate) async fn listed(engine: &Engine, landed: Option<String>, refused: Option<String>) -> Shelved {
    let rack = rack(engine).await;
    let lasting = folder(engine).await.is_some();

    Shelved { rack, landed, refused, lasting }
}

pub(crate) async fn shelve(engine: &Engine, folder_path: &str, name: &str, bundle: bool, bytes: &[u8]) -> Result<Racked, String> {
    let dir = folder(engine).await;
    let mut rack = rack(engine).await;
    let racked = rack.shelve(folder_path, name, bundle);

    write(dir.as_ref(), &file(&racked), bytes).await?;

    if let Err(reason) = settle(engine, &rack).await {
        erase(dir.as_ref(), &file(&racked)).await;
        LIBRARY.with(|library| library.borrow_mut().rack = None);

        return Err(reason);
    }

    info!(id = racked.id, bytes = bytes.len(), bundle, "A replay was put in the library");

    Ok(racked)
}

pub(crate) async fn load(engine: &Engine, id: u32) -> Result<(Racked, Vec<u8>), String> {
    let racked = rack(engine).await.held(id).cloned().ok_or_else(|| UNKNOWN.to_owned())?;
    let dir = folder(engine).await;
    let bytes = read(dir.as_ref(), &file(&racked)).await.ok_or_else(|| UNKNOWN.to_owned())?;

    Ok((racked, bytes))
}

pub(crate) async fn change(engine: &Engine, command: ShelfCommand) -> Shelved {
    let dir = folder(engine).await;
    let mut rack = rack(engine).await;
    let reach = |limit: Option<u32>| limit.map(|limit| limit as usize);
    let (outcome, gone) = match command {
        ShelfCommand::List | ShelfCommand::Save { .. } => (Ok(None), Vec::new()),
        ShelfCommand::CreateFolder { parent, limit } => (rack.create_folder(&parent, reach(limit)).map(Some), Vec::new()),
        ShelfCommand::Rename { path, name } => (rack.rename(&path, &name).map(Some).ok_or_else(|| UNNAMED.to_owned()), Vec::new()),
        ShelfCommand::Move { item, folder, limit } => (rack.move_into(&item, &folder, reach(limit)).map(Some).ok_or_else(|| UNMOVED.to_owned()), Vec::new()),
        ShelfCommand::Remove(path) => {
            let gone: Vec<Racked> = rack.replays().iter().filter(|replay| replay.path == path || replay.path.starts_with(&format!("{path}/"))).cloned().collect();

            rack.remove(&path);

            (Ok(None), gone)
        }
    };
    let settled = match outcome {
        Ok(landed) => settle(engine, &rack).await.map(|()| landed),
        Err(reason) => Err(reason),
    };

    match settled {
        Ok(landed) => {
            for racked in &gone {
                erase(dir.as_ref(), &file(racked)).await;
            }

            listed(engine, landed, None).await
        }
        Err(reason) => {
            LIBRARY.with(|library| library.borrow_mut().rack = None);

            listed(engine, None, Some(reason)).await
        }
    }
}
