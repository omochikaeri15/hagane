mod aim;
mod blank;
#[cfg(feature = "studio")]
mod disk;
#[cfg(feature = "studio")]
mod ledger;

use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use codex::{combat::{Entity, Faction}, graphics::{rig::Pose, tools::crash::Side}};

pub use aim::{resolve, Aim, Roster};

use crate::common::{system::architecture::{GAME, MODS, STUDIO}, files::io::filename};
use crate::domains::settings::FrameCount;
use crate::systems::animation::{self, Loop, Motion, MotionSet, Rigging};
use crate::{Source, Vfs};

pub use blank::SEED_SUFFIX;
#[cfg(feature = "studio")]
pub use disk::*;
#[cfg(feature = "studio")]
pub use ledger::{Kind, Ledger, Snapshot};

const SHEET_EXT: &str = "png";
const CUTS_EXT: &str = "imgcut";
const MODEL_EXT: &str = "mamodel";
const ANIM_EXT: &str = "maanim";
pub const DEFAULT_NAME: &str = "New Set";
pub const SEED_NAME: &str = "New";
const ATTACK_SLOT: &str = "02";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Sheet,
    Cuts,
    Model,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Sheet, Slot::Cuts, Slot::Model];

    pub fn label(self) -> &'static str {
        match self {
            Slot::Sheet => "PNG",
            Slot::Cuts => "IMGCUT",
            Slot::Model => "MAMODEL",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Slot::Sheet => SHEET_EXT,
            Slot::Cuts => CUTS_EXT,
            Slot::Model => MODEL_EXT,
        }
    }

    pub fn filter(self) -> &'static [&'static str] {
        match self {
            Slot::Sheet => &[SHEET_EXT],
            Slot::Cuts => &[CUTS_EXT],
            Slot::Model => &[MODEL_EXT],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Home {
    Game,
    Mod,
    Studio,
    Loose,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Set {
    pub name: String,
    pub sheet: Option<PathBuf>,
    pub cuts: Option<PathBuf>,
    pub model: Option<PathBuf>,
    pub anims: Vec<PathBuf>,
}

impl Set {
    pub fn slot(&self, slot: Slot) -> Option<&Path> {
        match slot {
            Slot::Sheet => self.sheet.as_deref(),
            Slot::Cuts => self.cuts.as_deref(),
            Slot::Model => self.model.as_deref(),
        }
    }

    pub fn place(&mut self, slot: Slot, path: Option<PathBuf>) {
        match slot {
            Slot::Sheet => self.sheet = path,
            Slot::Cuts => self.cuts = path,
            Slot::Model => self.model = path,
        }
    }

    pub fn rigged(&self) -> bool {
        self.sheet.is_some() && self.cuts.is_some() && self.model.is_some()
    }

    pub fn files(&self) -> Vec<PathBuf> {
        Slot::ALL
            .into_iter()
            .filter_map(|slot| self.slot(slot).map(Path::to_path_buf))
            .chain(self.anims.iter().cloned())
            .collect()
    }

    pub fn key(&self, frames: FrameCount, stats: Option<&Entity>) -> String {
        let mut key = format!("{frames:?}|{:?}|{}", stats.map(animation::stance), self.name);

        for path in self.files() {
            key.push('|');
            key.push_str(&path.to_string_lossy());
        }

        key
    }

    pub fn rig_id(&self) -> String {
        let (Some(sheet), Some(cuts), Some(model)) = (&self.sheet, &self.cuts, &self.model) else {
            return String::new();
        };

        format!("{}|{}|{}", sheet.display(), cuts.display(), model.display())
    }

    pub fn home(&self) -> Home {
        self.files().first().map_or(Home::Loose, |path| home(path))
    }

    pub fn slot_label(&self, anim: &Path) -> Option<String> {
        let named = self.addressed().and_then(|unit| slotted_name(&unit, anim));

        match named {
            Some(name) => Some(name.to_owned()),
            None => anim.file_stem()?.to_str().map(str::to_owned),
        }
    }

    pub fn addressed(&self) -> Option<String> {
        if !matches!(self.home(), Home::Game | Home::Mod) {
            return None;
        }

        let stem = self.model.as_deref()?.file_stem()?.to_str()?;

        stem_id(stem).map(|_| stem.to_owned())
    }

    pub fn unit(&self) -> Option<(Faction, u32, usize)> {
        let stem = self.addressed()?;
        let id = u32::try_from(stem_id(&stem)?).ok()?;
        let (_, tail) = stem.split_once('_')?;

        if tail.starts_with(aim::ENEMY_SUFFIX) {
            return Some((Faction::Enemy, id, 0));
        }

        let form = aim::FORMS.iter().position(|form| tail.starts_with(*form))?;

        Some((Faction::Cat, id, form))
    }

    pub fn motions(&self, frames: FrameCount, vfs: &Vfs, stats: Option<&Entity>) -> MotionSet {
        let (Some(sheet), Some(cuts), Some(model)) = (&self.sheet, &self.cuts, &self.model) else {
            return MotionSet::default();
        };

        let rig = Arc::new(Rigging {
            id: self.rig_id(),
            png: Source::disk(sheet.clone()),
            cut: Source::disk(cuts.clone()),
            model: Source::disk(model.clone()),
        });

        let unit = self.addressed();
        let faction = self.unit().map(|(faction, _, _)| faction);

        let mut motions: Vec<Motion> = self
            .anims
            .iter()
            .map(|anim| {
                let named = unit.as_deref().and_then(|unit| slotted(unit, anim));
                let special = unit
                    .as_deref()
                    .and_then(|unit| anim.file_stem()?.to_str()?.strip_prefix(unit))
                    .zip(stats.zip(faction))
                    .and_then(|(suffix, (stats, faction))| animation::special_pose(vfs, suffix, stats, faction));

                let soul = matches!(special, Some(Pose::Soul { .. })).then_some(animation::SOUL_NAME);

                Motion {
                    name: named.map(|(name, _, _)| name).or(soul).map(str::to_owned),
                    slot: named.map(|(_, slot, _)| slot),
                    role: named.map(|(_, _, role)| role),
                    looping: match (named, faction, special) {
                        (Some((_, _, role)), Some(faction), _) => role.looping(faction),
                        (None, _, Some(pose)) => Loop::Pose(pose),
                        _ => frames.looping(),
                    },
                    rig: Arc::clone(&rig),
                    file: Some(Source::disk(anim.clone())),
                    combat: None,
                }
            })
            .collect();

        motions.push(Motion::model(rig));

        MotionSet { name: self.name.clone(), motions, offsets: Vec::new() }
    }
}

pub fn home(path: &Path) -> Home {
    let anchored = env::current_dir()
        .ok()
        .and_then(|cwd| path.strip_prefix(cwd).ok().map(Path::to_path_buf))
        .unwrap_or_else(|| path.to_path_buf());

    if anchored.starts_with(GAME) {
        return Home::Game;
    }

    if anchored.starts_with(MODS) {
        return Home::Mod;
    }

    if anchored.starts_with(STUDIO) {
        return Home::Studio;
    }

    Home::Loose
}

pub fn folder_name(set: &Set) -> Option<String> {
    let path = set.files().into_iter().find(|path| home(path) == Home::Studio)?;

    path.parent()
        .and_then(Path::file_name)
        .and_then(OsStr::to_str)
        .map(str::to_owned)
}

pub fn pullable(set: &Set, unlocked: bool) -> bool {
    set.files().iter().any(|path| match home(path) {
        Home::Studio | Home::Mod => false,
        Home::Game => !unlocked,
        Home::Loose => true,
    })
}

pub fn sanitize(wanted: &str) -> String {
    Some(filename(wanted)).filter(|name| !name.is_empty()).unwrap_or_else(|| DEFAULT_NAME.to_owned())
}

pub fn stem_id(stem: &str) -> Option<i32> {
    let (head, tail) = stem.split_once('_')?;
    let known = aim::FORMS.iter().any(|form| tail.starts_with(*form)) || tail.starts_with(aim::ENEMY_SUFFIX);

    (known && tail.len() == 1).then(|| head.parse::<i32>().ok())?
}

fn slotted(unit: &str, anim: &Path) -> Option<(&'static str, usize, animation::Role)> {
    let index = anim.file_stem()?.to_str()?.strip_prefix(unit)?.parse().ok()?;

    animation::standard(index)
}

fn slotted_name(unit: &str, anim: &Path) -> Option<&'static str> {
    slotted(unit, anim).map(|(name, _, _)| name)
}

pub fn stem_side(stem: &str) -> Option<Side> {
    let (_, tail) = stem.split_once('_')?;

    if tail.len() != 1 {
        return None;
    }

    if tail.starts_with(aim::ENEMY_SUFFIX) {
        return Some(Side::Enemy);
    }

    aim::FORMS.iter().any(|form| tail.starts_with(*form)).then_some(Side::Cat)
}

pub fn attack_slot(anim: &Path) -> bool {
    anim.file_stem()
        .and_then(OsStr::to_str)
        .and_then(|stem| stem.strip_suffix(ATTACK_SLOT))
        .is_some_and(|unit| stem_id(unit).is_some())
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map_or_else(|| DEFAULT_NAME.to_owned(), |stem| stem.to_string_lossy().into_owned())
}

pub struct Shipment {
    pub files: Vec<(String, Vec<u8>)>,
    pub stray: usize,
}

pub fn seeded(name: &str) -> [(String, Vec<u8>); 4] {
    [
        (format!("{}.{}", name, SHEET_EXT), blank::sheet()),
        (format!("{}.{}", name, CUTS_EXT), blank::cuts(name).into_bytes()),
        (format!("{}.{}", name, MODEL_EXT), blank::model().into_bytes()),
        (format!("{}{}.{}", name, blank::SEED_SUFFIX, ANIM_EXT), blank::track().into_bytes()),
    ]
}

pub fn seeded_track() -> Vec<u8> {
    blank::track().into_bytes()
}

pub fn track_file(base: &str, at: usize) -> String {
    format!("{}{:02}.{}", base, at, ANIM_EXT)
}

pub fn renamed_track(wanted: &str) -> String {
    format!("{}.{}", sanitize(wanted), ANIM_EXT)
}

pub fn seats(set: &Set, target: &Aim) -> Vec<String> {
    let (Some(stem), true) = (target.stem(), set.model.is_some()) else {
        return Vec::new();
    };

    aim::plan(set, &stem).seats.into_iter().map(|(_, seat)| seat).collect()
}

pub fn shipment(set: &Set, target: &Aim, read: impl Fn(&Path) -> Option<Vec<u8>>) -> Option<Shipment> {
    let (stem, unit) = (target.stem()?, target.unit()?);

    set.model.as_ref()?;

    let plan = aim::plan(set, &stem);
    let files = plan
        .seats
        .iter()
        .map(|(source, seat)| Some((seat.clone(), fitted(seat, read(source)?, &stem, unit))))
        .collect::<Option<Vec<_>>>()?;

    Some(Shipment { files, stray: plan.stray })
}

fn fitted(seat: &str, body: Vec<u8>, stem: &str, unit: i32) -> Vec<u8> {
    let body = match seat.ends_with(MODEL_EXT) {
        true => aim::restamped(&body, unit).unwrap_or(body),
        false => body,
    };

    match seat.ends_with(CUTS_EXT) {
        true => aim::repointed(&body, stem),
        false => body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_loses_path_separators_but_keeps_the_rest() {
        assert_eq!(sanitize("my/set"), "myset");
        assert_eq!(sanitize("  spaced  "), "spaced");
        assert_eq!(sanitize("   "), DEFAULT_NAME);
    }

    #[test]
    fn a_set_lists_every_anim_by_file_name_and_claims_no_roles() {
        // Studio is an editor, not an entity browser. A file called 044_f02.maanim is not
        // promised to be an attack, so nothing here guesses one.
        let set = Set {
            name: "044_f".to_owned(),
            sheet: Some(PathBuf::from("studio/a/044_f.png")),
            cuts: Some(PathBuf::from("studio/a/044_f.imgcut")),
            model: Some(PathBuf::from("studio/a/044_f.mamodel")),
            anims: vec![
                PathBuf::from("studio/a/044_f00.maanim"),
                PathBuf::from("studio/a/044_f02.maanim"),
                PathBuf::from("studio/a/044_f_zombie00.maanim"),
            ],
        };

        let motions = set.motions(FrameCount::Automatic, &Vfs::with_priority(&[]), None).motions;
        let labeled: Vec<String> = motions.iter().map(Motion::label).collect();

        assert_eq!(labeled, vec!["044_f00", "044_f02", "044_f_zombie00", "Model"]);
        assert!(motions.iter().all(|motion| motion.role.is_none()), "no motion claims a role");

        // Slots are what pinned a motion to a fixed grid cell; without them the buttons
        // follow the file order exactly.
        assert!(motions.iter().filter(|motion| motion.file.is_some()).all(|motion| motion.slot.is_none()));
    }

    #[test]
    fn a_set_is_only_rigged_once_all_three_assets_are_there() {
        let mut set = Set { sheet: Some(PathBuf::from("a.png")), ..Set::default() };

        assert!(!set.rigged());

        set.cuts = Some(PathBuf::from("a.imgcut"));
        assert!(!set.rigged());

        set.model = Some(PathBuf::from("a.mamodel"));
        assert!(set.rigged());
    }

    #[test]
    fn every_mount_is_told_apart() {
        assert_eq!(home(Path::new("game/cats/044/f/anim/044_f.mamodel")), Home::Game);
        assert_eq!(home(Path::new("mods/MyMod/044_f.mamodel")), Home::Mod);
        assert_eq!(home(Path::new("studio/Test/044_f.mamodel")), Home::Studio);
        assert_eq!(home(Path::new("/tmp/somewhere/044_f.mamodel")), Home::Loose);
    }

    #[test]
    fn only_an_unwritable_set_has_to_be_pulled_into_studio() {
        // A mod is writable by definition, `studio/` already is, and `game` is only
        // when the mount is unlocked.
        let seat = |path: &str| Set {
            sheet: Some(PathBuf::from(path)),
            cuts: Some(PathBuf::from(path)),
            model: Some(PathBuf::from(path)),
            ..Set::default()
        };

        assert!(!pullable(&seat("studio/a/x.png"), false));
        assert!(!pullable(&seat("mods/MyMod/x.png"), false));
        assert!(pullable(&seat("game/x.png"), false));
        assert!(!pullable(&seat("game/x.png"), true));
        assert!(pullable(&seat("/tmp/x.png"), true));
    }

    #[test]
    fn a_renamed_track_reports_the_label_its_motion_will_carry() {
        // Renaming in place to a recognized slot renames the button too, so re-selecting
        // by the old file stem loses the animation the user was editing.
        let seat = |at: &str| Set {
            model: Some(PathBuf::from("game/cats/001/c/anim/001_c.mamodel")),
            anims: vec![PathBuf::from(at)],
            ..Set::default()
        };

        let held = seat("game/cats/001/c/anim/001_c02.maanim");
        assert_eq!(held.slot_label(&held.anims[0]).as_deref(), Some("Attack"));

        let held = seat("game/cats/001/c/anim/001_c07.maanim");
        assert_eq!(held.slot_label(&held.anims[0]).as_deref(), Some("001_c07"), "no slot, so the stem stands");

        let loose = Set { anims: vec![PathBuf::from("studio/mine/spin.maanim")], ..Set::default() };
        assert_eq!(loose.slot_label(&loose.anims[0]).as_deref(), Some("spin"), "off a mount nothing is named");
    }

    #[test]
    fn only_a_units_third_slot_counts_as_the_attack_animation() {
        // The engine reaches the unguarded modulo through an entity's attacking state,
        // so the slot only exists for a unit. bgEffect_057_02 ships with a zero length
        // and never attacks anything; reading it as slot two flags a vanilla file.
        assert!(attack_slot(Path::new("game/cats/000/f/anim/000_f02.maanim")));
        assert!(attack_slot(Path::new("game/enemies/044/anim/044_e02.maanim")));

        assert!(!attack_slot(Path::new("game/stages/backgrounds/effects/057/bgEffect_057_02.maanim")));
        assert!(!attack_slot(Path::new("game/cats/000/f/anim/000_f01.maanim")));
        assert!(!attack_slot(Path::new("game/raw/rain.maanim")));
    }

    #[test]
    fn a_shipment_renames_restamps_and_repoints_from_bytes_alone() {
        // The site ships a set it only holds in memory, so nothing here may read a disk.
        let set = Set {
            name: "Mine".to_owned(),
            sheet: Some(PathBuf::from("studio/Mine/Mine.png")),
            cuts: Some(PathBuf::from("studio/Mine/Mine.imgcut")),
            model: Some(PathBuf::from("studio/Mine/Mine.mamodel")),
            anims: vec![PathBuf::from("studio/Mine/Mine00.maanim"), PathBuf::from("studio/Mine/spin.maanim")],
        };
        let files = seeded("Mine");
        let read = |path: &Path| {
            let name = path.file_name()?.to_str()?;

            files.iter().find(|(held, _)| held == name).map(|(_, bytes)| bytes.clone()).or_else(|| Some(seeded_track()))
        };
        let target = Aim::Cat { id: 44, form: 0, name: String::new() };
        let shipped = shipment(&set, &target, read).expect("the set ships");
        let names: Vec<&str> = shipped.files.iter().map(|(name, _)| name.as_str()).collect();

        assert_eq!(names, vec!["044_f.png", "044_f.imgcut", "044_f.mamodel", "044_f00.maanim", "spin.maanim"]);
        assert_eq!(shipped.stray, 1);
        assert_eq!(seats(&set, &target), names);

        let cuts = &shipped.files[1].1;

        assert!(String::from_utf8_lossy(cuts).contains("044_f.png"));
        assert!(shipment(&set, &Aim::Blank, read).is_none());
    }

    #[test]
    fn a_new_set_is_four_files_named_for_it() {
        let names: Vec<String> = seeded("New").into_iter().map(|(name, _)| name).collect();

        assert_eq!(names, vec!["New.png", "New.imgcut", "New.mamodel", "New00.maanim"]);
        assert_eq!(track_file("New", 1), "New01.maanim");
        assert_eq!(renamed_track("Walk/Cycle"), "WalkCycle.maanim");
    }
}
