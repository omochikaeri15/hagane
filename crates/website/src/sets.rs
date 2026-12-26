use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use tracing::{info, warn};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{FileSystemDirectoryHandle, FileSystemGetDirectoryOptions, FileSystemRemoveOptions};

use crate::platform::Fetched;
use crate::platform::studio::{StudioCommand, StudioShelf};
use crate::protocol::Reply;
use crate::worker::{self, Engine};

pub(crate) const FOLDER: &str = "studio";

const UNNAMED: &str = "that is not a set name";
const UNKNOWN: &str = "that set is no longer here";
const TAKEN: &str = "a set of that name is already here";
const BANNED: [char; 2] = ['/', '\\'];

#[derive(Default)]
struct Shelf {
    dir: Option<FileSystemDirectoryHandle>,
    sought: bool,
    memory: BTreeMap<String, Fetched>,
}

thread_local! {
    static SHELF: RefCell<Shelf> = RefCell::new(Shelf::default());
}

fn ordinary(name: &str) -> bool {
    !name.trim().is_empty() && name != "." && name != ".." && !name.contains(BANNED)
}

async fn folder(engine: &Engine) -> Option<FileSystemDirectoryHandle> {
    if SHELF.with(|shelf| shelf.borrow().sought) {
        return SHELF.with(|shelf| shelf.borrow().dir.clone());
    }

    let dir = match engine.root.as_ref() {
        Some(root) => seat(root, FOLDER, true)
            .await
            .inspect_err(|err| warn!("Browser storage gave no place for Studio sets, they last until the page closes: {}", worker::describe(err.clone())))
            .ok(),
        None => None,
    };

    info!(lasting = dir.is_some(), "The Studio sets folder was sought");
    SHELF.with(|shelf| {
        let mut shelf = shelf.borrow_mut();

        shelf.sought = true;
        shelf.dir = dir.clone();
    });

    dir
}

async fn seat(dir: &FileSystemDirectoryHandle, name: &str, create: bool) -> Result<FileSystemDirectoryHandle, JsValue> {
    let options = FileSystemGetDirectoryOptions::new();

    options.set_create(create);

    JsFuture::from(dir.get_directory_handle_with_options(name, &options)).await?.dyn_into()
}

async fn wipe(dir: &FileSystemDirectoryHandle, name: &str) -> Result<(), JsValue> {
    let options = FileSystemRemoveOptions::new();

    options.set_recursive(true);

    JsFuture::from(dir.remove_entry_with_options(name, &options)).await.map(|_| ())
}

async fn listed(dir: Option<&FileSystemDirectoryHandle>) -> Vec<String> {
    let mut found = match dir {
        Some(dir) => worker::keys(dir).await.unwrap_or_else(|err| {
            warn!("The Studio sets could not be listed: {}", worker::describe(err));

            Vec::new()
        }),
        None => SHELF.with(|shelf| shelf.borrow().memory.keys().cloned().collect()),
    };

    found.sort_by_key(|name| name.to_lowercase());
    found
}

async fn read(dir: Option<&FileSystemDirectoryHandle>, set: &str) -> Result<Fetched, String> {
    let Some(dir) = dir else {
        return SHELF.with(|shelf| shelf.borrow().memory.get(set).cloned()).ok_or_else(|| UNKNOWN.to_owned());
    };
    let held = seat(dir, set, false).await.map_err(|_| UNKNOWN.to_owned())?;
    let mut names = worker::keys(&held).await.map_err(worker::describe)?;
    let mut files = Vec::with_capacity(names.len());

    names.sort();

    for name in names {
        match worker::read_root(&held, &name).await {
            Some(bytes) => files.push((Box::from(name), Arc::from(bytes))),
            None => warn!("{name} of the set {set} could not be read back"),
        }
    }

    Ok(files)
}

async fn keep(dir: Option<&FileSystemDirectoryHandle>, set: &str, files: Fetched, gone: Vec<Box<str>>) -> Result<(), String> {
    let Some(dir) = dir else {
        SHELF.with(|shelf| {
            let mut shelf = shelf.borrow_mut();
            let held = shelf.memory.entry(set.to_owned()).or_default();

            held.retain(|(name, _)| !gone.contains(name) && !files.iter().any(|(fresh, _)| fresh == name));
            held.extend(files);
            held.sort_by(|(left, _), (right, _)| left.cmp(right));
        });

        return Ok(());
    };
    let held = seat(dir, set, true).await.map_err(worker::describe)?;

    for (name, bytes) in &files {
        worker::write_root(&held, name, bytes).await.map_err(worker::describe)?;
    }

    for name in &gone {
        if JsFuture::from(held.get_file_handle(name)).await.is_err() {
            continue;
        }

        if let Err(err) = JsFuture::from(held.remove_entry(name)).await {
            warn!("{name} could not be removed from the set {set}: {}", worker::describe(err));
        }
    }

    Ok(())
}

async fn rename(dir: Option<&FileSystemDirectoryHandle>, from: &str, to: &str) -> Result<(), String> {
    if from == to {
        return Ok(());
    }

    if listed(dir).await.iter().any(|held| held == to) {
        return Err(TAKEN.to_owned());
    }

    let files = read(dir, from).await?;

    keep(dir, to, files, Vec::new()).await?;
    drop_set(dir, from).await
}

async fn drop_set(dir: Option<&FileSystemDirectoryHandle>, set: &str) -> Result<(), String> {
    match dir {
        Some(dir) => wipe(dir, set).await.map_err(worker::describe),
        None => SHELF.with(|shelf| shelf.borrow_mut().memory.remove(set)).map(|_| ()).ok_or_else(|| UNKNOWN.to_owned()),
    }
}

pub(crate) async fn command(engine: &Engine, command: StudioCommand) -> Reply {
    let dir = folder(engine).await;
    let dir = dir.as_ref();
    let named = match &command {
        StudioCommand::Held => true,
        StudioCommand::Open(set) | StudioCommand::Drop(set) | StudioCommand::Keep { set, .. } => ordinary(set),
        StudioCommand::Rename { from, to } => ordinary(from) && ordinary(to),
    };
    let outcome = match command {
        _ if !named => Err(UNNAMED.to_owned()),
        StudioCommand::Held => Ok(Vec::new()),
        StudioCommand::Open(set) => read(dir, &set).await,
        StudioCommand::Keep { set, files, gone } => keep(dir, &set, files, gone).await.map(|_| Vec::new()),
        StudioCommand::Rename { from, to } => rename(dir, &from, &to).await.map(|_| Vec::new()),
        StudioCommand::Drop(set) => drop_set(dir, &set).await.map(|_| Vec::new()),
    };
    let (files, refused) = match outcome {
        Ok(files) => (files, None),
        Err(reason) => {
            warn!("A Studio set request was refused: {reason}");

            (Vec::new(), Some(reason))
        }
    };

    Reply::Studio(StudioShelf { sets: listed(dir).await, files, lasting: dir.is_some(), refused })
}
