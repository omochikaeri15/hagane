use std::fs;
use std::path::{Path, PathBuf};

use tracing::{info, warn};

use crate::domains::mods;
use crate::domains::stage::authoring;
use crate::Vfs;

pub use crate::systems::nameplate::{accepted, draw, encode, Kind, HEIGHT, WIDTH};

pub fn lone(vfs: &Vfs, kind: Kind, file: &str) -> bool {
    kind == Kind::Stage && vfs.find(&authoring::cut_name(file)).is_none()
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub plate: PathBuf,
    pub cut: Option<PathBuf>,
}

pub fn save(target_mod: Option<&str>, file: &str, game: Option<&Path>, bytes: &[u8], lone: bool) -> Option<Placed> {
    let Some(target) = target_mod else {
        let Some(path) = game else {
            warn!(file, "The nameplate has no game file to write over");

            return None;
        };

        fs::write(path, bytes).inspect_err(|err| warn!(path = %path.display(), "The nameplate could not be written: {}", err)).ok()?;
        info!(path = %path.display(), "Wrote a nameplate over the game file");

        return Some(Placed { plate: path.to_path_buf(), cut: None });
    };

    let plate = mods::create(target, file, bytes)
        .inspect_err(|err| warn!(file, target, "The nameplate could not be written into the mod: {}", err))
        .ok()?;

    info!(path = %plate.display(), "Wrote a nameplate into the mod");

    let cut = lone
        .then(|| authoring::stage_cut(file))
        .and_then(|held| {
            mods::create(target, &held.name, &held.bytes)
                .inspect_err(|err| warn!(file = held.name, target, "The nameplate's cut file could not be written into the mod: {}", err))
                .ok()
        });

    Some(Placed { plate, cut })
}

pub fn index(vfs: &Vfs, target: &str, placed: &Placed) {
    for path in [Some(&placed.plate), placed.cut.as_ref()].into_iter().flatten() {
        if let Err(err) = vfs.create((target, path.as_path())) {
            warn!(path = %path.display(), "A nameplate was written but the index would not take it: {}", err);
        }
    }
}
