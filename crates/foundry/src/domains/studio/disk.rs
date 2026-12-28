use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

use tracing::{debug, info, warn};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::common::system::architecture::STUDIO;

use super::{aim, blank, fitted, sanitize, seats, stem_of, track_file, Aim, Home, Set, Slot, ANIM_EXT, CUTS_EXT, DEFAULT_NAME, MODEL_EXT, SHEET_EXT};

pub use crate::domains::mods::assets_root;

const EXPORT_DIR: &str = "exports";

pub fn root() -> PathBuf {
    PathBuf::from(STUDIO)
}

pub fn sets() -> Vec<String> {
    let Ok(entries) = fs::read_dir(root()) else {
        return Vec::new();
    };

    let mut listed: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .collect();

    listed.sort_by_key(|name| name.to_lowercase());
    listed
}

pub fn ledger_folder(set: &Set) -> Option<PathBuf> {
    if set.home() != Home::Studio {
        return None;
    }

    set.files().first()?.parent().map(Path::to_path_buf)
}

pub fn load(name: &str) -> Set {
    let folder = root().join(name);
    let mut set = Set { name: name.to_owned(), ..Set::default() };

    let Ok(entries) = fs::read_dir(&folder) else {
        warn!(name, "Studio could not read the set folder");

        return set;
    };

    let mut found: Vec<PathBuf> =
        entries.flatten().map(|entry| entry.path()).filter(|path| path.is_file()).collect();

    found.sort();

    for path in found {
        match extension(&path).as_deref() {
            Some(SHEET_EXT) if set.sheet.is_none() => set.sheet = Some(path),
            Some(CUTS_EXT) if set.cuts.is_none() => set.cuts = Some(path),
            Some(MODEL_EXT) if set.model.is_none() => set.model = Some(path),
            Some(ANIM_EXT) => set.anims.push(path),
            _ => {}
        }
    }

    set
}

pub fn siblings(picked: &Path) -> Set {
    let stem = picked.with_extension("");
    let name = stem.file_name().and_then(OsStr::to_str).unwrap_or(DEFAULT_NAME).to_owned();

    let held = |ext: &str| {
        let path = stem.with_extension(ext);

        path.is_file().then_some(path)
    };

    let mut set = Set {
        name,
        sheet: held(SHEET_EXT),
        cuts: held(CUTS_EXT),
        model: held(MODEL_EXT),
        anims: Vec::new(),
    };

    if let Some(folder) = picked.parent() {
        set.anims = kin(folder, &stem);
    }

    set
}

fn kin(folder: &Path, stem: &Path) -> Vec<PathBuf> {
    let Some(base) = stem.file_name().and_then(OsStr::to_str) else {
        return Vec::new();
    };

    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };

    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| extension(path).as_deref() == Some(ANIM_EXT))
        .filter(|path| {
            path.file_stem().and_then(OsStr::to_str).is_some_and(|name| name.starts_with(base))
        })
        .collect();

    found.sort();
    found
}

pub fn vacant(wanted: &str) -> String {
    let base = sanitize(wanted);

    if !root().join(&base).exists() {
        return base;
    }

    (1..)
        .map(|at| format!("{}{}", base, at))
        .find(|name| !root().join(name).exists())
        .unwrap_or(base)
}

pub fn adopt(name: &str, set: &Set) -> io::Result<Set> {
    let folder = root().join(name);

    fs::create_dir_all(&folder)?;

    let seat = |source: &Path| -> io::Result<PathBuf> {
        let file = source.file_name().unwrap_or_else(|| OsStr::new("asset"));
        let destination = folder.join(file);

        if source != destination {
            fs::copy(source, &destination)?;
        }

        Ok(destination)
    };

    let mut adopted = Set { name: name.to_owned(), ..Set::default() };

    for slot in Slot::ALL {
        if let Some(source) = set.slot(slot) {
            adopted.place(slot, Some(seat(source)?));
        }
    }

    for anim in &set.anims {
        adopted.anims.push(seat(anim)?);
    }

    info!(name, files = adopted.files().len(), "Studio adopted a set");

    Ok(adopted)
}

pub fn discard(name: &str) -> io::Result<()> {
    let held = Path::new(name);
    let ordinary = name == sanitize(name)
        && held.components().count() == 1
        && matches!(held.components().next(), Some(Component::Normal(_)));

    if !ordinary {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "that is not a set folder name"));
    }

    let folder = root().join(held);

    if !folder.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no set folder of that name"));
    }

    fs::remove_dir_all(&folder)?;
    info!(name, "Studio discarded a set");

    Ok(())
}

pub fn rename(from: &str, to: &str) -> io::Result<()> {
    let (source, destination) = (root().join(from), root().join(to));

    if source == destination {
        return Ok(());
    }

    fs::rename(&source, &destination)?;
    debug!(from, to, "Studio renamed a set folder");

    Ok(())
}

pub fn seed(name: &str) -> io::Result<Set> {
    let folder = root().join(name);

    fs::create_dir_all(&folder)?;

    let seated = |stem: &str, extension: &str| folder.join(format!("{}.{}", stem, extension));

    let sheet = seated(name, SHEET_EXT);
    let cuts = seated(name, CUTS_EXT);
    let model = seated(name, MODEL_EXT);
    let anim = seated(&format!("{}{}", name, blank::SEED_SUFFIX), ANIM_EXT);

    fs::write(&sheet, blank::sheet())?;
    fs::write(&cuts, blank::cuts(name))?;
    fs::write(&model, blank::model())?;
    fs::write(&anim, blank::track())?;

    info!(name, "Studio seeded a new set");

    Ok(Set { name: name.to_owned(), sheet: Some(sheet), cuts: Some(cuts), model: Some(model), anims: vec![anim] })
}

pub fn seed_track(set: &Set) -> io::Result<PathBuf> {
    let Some(model) = set.model.as_deref() else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "the set holds no model"));
    };

    let folder = model.parent().unwrap_or_else(|| Path::new(""));
    let base = stem_of(model);

    let path = (0..)
        .map(|at| folder.join(track_file(&base, at)))
        .find(|path| !path.exists())
        .unwrap_or_else(|| folder.join(format!("{}.{}", base, ANIM_EXT)));

    fs::write(&path, blank::track())?;
    info!(path = %path.display(), "Studio seeded a new track");

    Ok(path)
}

pub fn rename_track(track: &Path, wanted: &str) -> io::Result<PathBuf> {
    let folder = track.parent().unwrap_or_else(|| Path::new(""));
    let destination = folder.join(format!("{}.{}", sanitize(wanted), ANIM_EXT));

    if destination == track {
        return Ok(destination);
    }

    if destination.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "a track of that name is already here"));
    }

    fs::rename(track, &destination)?;
    debug!(from = %track.display(), to = %destination.display(), "Studio renamed a track");

    Ok(destination)
}

pub fn export(set: &Set, named: Option<&str>) -> io::Result<PathBuf> {
    let files = set.files();

    if files.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "the set holds no files"));
    }

    let folder = PathBuf::from(EXPORT_DIR);

    fs::create_dir_all(&folder)?;

    let stem = match named.map(str::trim).filter(|held| !held.is_empty()) {
        Some(held) => sanitize(held),
        None => match set.name.trim() {
            "" => set.model.as_deref().map_or_else(|| DEFAULT_NAME.to_owned(), stem_of),
            held => sanitize(held),
        },
    };

    let mut path = folder.join(format!("{}.zip", stem));
    let mut counter = 1;

    while path.exists() {
        path = folder.join(format!("{}{}.zip", stem, counter));
        counter += 1;
    }

    let mut zip = ZipWriter::new(File::create(&path)?);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);

    for file in &files {
        let Some(name) = file.file_name().and_then(OsStr::to_str) else {
            continue;
        };

        let body = fs::read(file)?;

        zip.start_file(name, options)?;
        io::Write::write_all(&mut zip, &body)?;
    }

    zip.finish()?;
    info!(path = %path.display(), files = files.len(), "Studio exported a set");

    Ok(path)
}

pub fn occupied(set: &Set, target: &Aim, root: &Path) -> Vec<String> {
    seats(set, target).into_iter().filter(|seat| root.join(seat).exists()).collect()
}

pub struct Landed {
    pub model: PathBuf,
    pub stray: usize,
}

pub fn install(set: &Set, target: &Aim, root: &Path) -> io::Result<Landed> {
    let (Some(stem), Some(unit)) = (target.stem(), target.unit()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the target names no entity"));
    };

    if set.model.is_none() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "the set holds no model"));
    }

    let plan = aim::plan(set, &stem);

    fs::create_dir_all(root)?;

    for (source, seat) in &plan.seats {
        let landed = root.join(seat);
        let body = fitted(seat, fs::read(source)?, &stem, unit);

        fs::write(&landed, body)?;
    }

    if plan.stray > 0 {
        warn!(root = %root.display(), stem, stray = plan.stray, "Studio could not map every track onto the entity");
    }

    info!(root = %root.display(), stem, unit, files = plan.seats.len(), "Studio installed a set onto an entity");

    Ok(Landed { model: root.join(format!("{stem}.{MODEL_EXT}")), stray: plan.stray })
}

fn extension(path: &Path) -> Option<String> {
    path.extension().and_then(OsStr::to_str).map(str::to_lowercase)
}

#[cfg(test)]
mod tests {
    use std::env;

    use crate::systems::animation::authoring::Maanim;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let root = env::temp_dir().join(format!("bcc-studio-{}-{}", name, std::process::id()));

        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("the scratch folder is made");

        root
    }

    #[test]
    fn a_seeded_track_takes_the_next_free_ordinal_and_parses_back() {
        let root = scratch("seed-track");
        let model = root.join("Rig.mamodel");

        fs::write(&model, blank::model()).expect("the model is written");
        fs::write(root.join("Rig00.maanim"), blank::track()).expect("the first track is written");

        let set = Set { model: Some(model), ..Set::default() };
        let seeded = seed_track(&set).expect("a track is seeded");

        assert_eq!(seeded.file_name().and_then(OsStr::to_str), Some("Rig01.maanim"));
        assert!(Maanim::parse(&fs::read(&seeded).expect("the seed reads")).is_ok());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn renaming_a_track_keeps_the_extension_and_refuses_a_collision() {
        let root = scratch("rename-track");
        let held = root.join("Rig00.maanim");
        let taken = root.join("Taken.maanim");

        fs::write(&held, blank::track()).expect("the track is written");
        fs::write(&taken, blank::track()).expect("the rival is written");

        assert!(rename_track(&held, "Taken").is_err(), "an occupied name is refused");
        assert!(held.is_file(), "and the original is left alone");

        let moved = rename_track(&held, "Walk Cycle").expect("the track is renamed");

        assert_eq!(moved, root.join("Walk Cycle.maanim"));
        assert!(!held.exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discarding_refuses_anything_that_is_not_one_folder_under_studio() {
        // remove_dir_all is not something to hand a traversal.
        for name in ["..", ".", "", "../..", "a/b"] {
            let err = discard(name).expect_err("the name is refused");

            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{name} slipped through");
        }

        assert_eq!(
            discard("a set that is not there").map_err(|err| err.kind()),
            Err(io::ErrorKind::NotFound)
        );
    }
}
