mod footage;
mod keepsakes;
mod rack;
mod save;
mod tape;
#[cfg(all(feature = "disk", feature = "mods"))]
mod disk;
#[cfg(all(feature = "disk", feature = "mods"))]
mod shelf;

use codex::cat::unitid;
use codex::enemy::t_unit;

use crate::common::system::architecture;
use crate::domains::cat::files as cat_files;
use crate::domains::cat::scanner::{self, CatEntry};
use crate::domains::enemy::files as enemy_files;
use crate::domains::settings::ScannerConfig;
use crate::systems::combat::Bodies;
use crate::Vault;

#[cfg(all(feature = "disk", feature = "mods"))]
pub use disk::{Bundle, Recording, delete, export, index, inspect_bundle, inspect_dir, latest, library, pack, read_faults, read_input, read_save, rename, restamp, stage, stamp};
#[cfg(all(feature = "disk", feature = "mods"))]
pub use shelf::{Shelf, ShelfRow, delete_folder, rebased, rename_folder, saved_bundle};
pub use footage::{Footage, Opened, Packer};
pub use keepsakes::kept;
pub use rack::{Rack, RackRow, Racked, name_of, parent_of, rebased as rebased_name};
pub use save::{God, Insets, Jailbreak, Level, Options, Parts, Save, Screen, Seeds, Setup, Stage, Tutorial, Unit, Variant};
pub use tape::{Cue, Key, format_frame, parse};

pub const EXTENSION: &str = "bcv";
pub const VANILLA_APP: &str = "Vanilla";

const BUNDLE_STEM: &str = "Replay";
const NEW_FOLDER: &str = "New Folder";
const SAVE: &str = "save";
const INPUT: &str = "input";
const FAULT: &str = "fault";
const MANIFEST: &str = "manifest";
const ASSETS: &str = architecture::REPLAY;
const BASE_FORMS: usize = 2;
const FORBIDDEN: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
const UNIT_FILE_PREFIX: &str = "unit";
const UNIT_FILE_SUFFIX: &str = ".csv";
const EXPLANATION_PREFIX: &str = "Unit_Explanation";
const LANGUAGE_SEPARATOR: char = '_';

pub struct Staged {
    pub summary: Summary,
    pub vault: Vault,
    pub cats: Vec<CatEntry>,
}

pub fn staged(summary: Summary, vault: Vault, config: &ScannerConfig) -> Staged {
    let mut units: Vec<u32> = summary
        .save
        .iter()
        .flat_map(|save| save.setup.lineup.iter())
        .filter_map(|unit| u32::try_from(unit.unit).ok())
        .collect();

    units.dedup();

    let lenient = ScannerConfig { show_invalid_cats: true, ..config.clone() };
    let mut cats: Vec<CatEntry> = units.into_iter().filter_map(|id| scanner::scan_single(id, &vault, &lenient)).collect();

    for unit in summary.save.iter().flat_map(|save| save.setup.lineup.iter()) {
        let fielded = cats
            .iter_mut()
            .find(|cat| i32::try_from(cat.id).is_ok_and(|id| id == unit.unit))
            .zip(usize::try_from(unit.form).ok())
            .and_then(|(cat, form)| cat.forms.get_mut(form));

        if let Some(present) = fielded {
            *present = true;
        }
    }

    for cat in &mut cats {
        for form in 0..BASE_FORMS {
            cat.forms[form] |= cat.stats[form].is_some();
        }

        for form in 0..cat.forms.len() {
            if cat.forms[form] && cat.deploy_icon_paths[form].is_none() {
                cat.deploy_icon_paths[form] = scanner::deploy_icon(&vault.vfs, cat, form);
            }
        }
    }

    Staged { summary, vault, cats }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forgiven {
    pub frame: usize,
    pub site: String,
    pub reason: String,
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n").replace('\t', "\\t")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();

    while let Some(glyph) = chars.next() {
        if glyph != '\\' {
            out.push(glyph);

            continue;
        }

        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }

    out
}

fn parse_faults(text: &str) -> Vec<Forgiven> {
    text.lines()
        .filter_map(|line| {
            let (frame, rest) = line.split_once('\t')?;
            let (site, reason) = rest.split_once('\t')?;

            Some(Forgiven { frame: frame.parse().ok()?, site: site.to_owned(), reason: unescape(reason) })
        })
        .collect()
}

fn bundled(name: &str) -> bool {
    name.strip_prefix(ASSETS).is_some_and(|rest| rest.starts_with('/'))
}

fn requests(manifest: &str) -> impl Iterator<Item = (&str, &str)> {
    manifest.lines().filter_map(|line| line.split_once('\t'))
}

pub fn stat_file(name: &str) -> bool {
    name == enemy_files::STATS || cat_files::stats_id(name).is_some()
}

pub fn bodies<B: AsRef<[u8]>>(files: impl IntoIterator<Item = (Box<str>, B)>) -> Bodies {
    let (mut cats, mut enemies) = (Vec::new(), Vec::new());

    for (name, bytes) in files {
        if name.as_ref() == enemy_files::STATS {
            enemies.extend(t_unit::parse(bytes.as_ref(), None).unwrap_or_default());
        } else if cat_files::stats_id(&name).is_some() {
            cats.extend(unitid::parse(bytes.as_ref(), None).unwrap_or_default());
        }
    }

    Bodies::over(&cats, &enemies)
}

pub fn unit_file(name: &str) -> Option<u32> {
    let number = name.strip_prefix(UNIT_FILE_PREFIX).and_then(|rest| rest.strip_suffix(UNIT_FILE_SUFFIX)).or_else(|| {
        name.strip_prefix(EXPLANATION_PREFIX)?.split_once(LANGUAGE_SEPARATOR).filter(|(_, language)| language.ends_with(UNIT_FILE_SUFFIX)).map(|(number, _)| number)
    })?;

    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    number.parse::<u32>().ok()?.checked_sub(1)
}

pub fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !FORBIDDEN.contains(c)).collect()
}

fn matches(name: &str, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }

    let (name, query) = (name.as_bytes(), query.as_bytes());

    name.len() >= query.len() && name.windows(query.len()).any(|window| window.eq_ignore_ascii_case(query))
}

fn copy_name(name: &str, copy: usize) -> String {
    if copy == 1 { name.to_owned() } else { format!("{name}{copy}") }
}

fn location_title(save: &Save) -> Option<String> {
    let entry = &save.setup.stage;
    let map = if entry.map_name.is_empty() { format!("Map {}", entry.map_id) } else { entry.map_name.clone() };
    let stage = if entry.stage_name.is_empty() { format!("Stage {}", entry.stage + 1) } else { entry.stage_name.clone() };
    let name: String = clean_name(&format!("{map} - {stage}")).chars().filter(|part| !part.is_control()).collect();
    let name = name.trim();

    (!name.is_empty()).then(|| name.to_owned())
}

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub save: Option<Save>,
    pub frames: Option<usize>,
    pub assets: usize,
    pub bytes: u64,
}

fn frames_in(text: &str) -> Option<usize> {
    parse(text).ok().map(|frames| frames.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    // A replay's narrowest body comes from the stat files it plays with, whatever else sits beside them.
    #[test]
    fn a_replays_bodies_are_read_from_its_own_stat_files() {
        let row = |position: i32, width: i32| format!("100,1,10,50,20,300,75,60,{position},{width}");
        let cat_file = |id: u32| Box::<str>::from(cat_files::stats_file(id));
        let table = format!("{}\n{}\n{}\n{}", row(1, 1), row(1, 1), row(0, 320), row(0, 64));
        let files = vec![
            (cat_file(0), format!("{}\n{}", row(0, 320), row(8, 320))),
            (cat_file(1), row(0, 100)),
            (Box::from(enemy_files::STATS), table.clone()),
            (Box::from("unitbuy.csv"), row(900, 1)),
            (Box::from("stage00.csv"), row(900, 1)),
        ];
        let narrow = |files: Vec<(Box<str>, String)>| bodies(files);
        let cats = unitid::parse(format!("{}\n{}\n{}", row(0, 320), row(8, 320), row(0, 100)), None).unwrap();
        let enemies = t_unit::parse(&table, None).unwrap();

        assert_eq!(narrow(files), Bodies::over(&cats, &enemies));
        assert!(!enemies.is_empty());
        assert_eq!(Bodies::over(&cats, &enemies).cat.width, cats.iter().map(|cat| cat.hitbox_width).min().unwrap());
        assert_eq!(narrow(Vec::new()), Bodies::default());
        assert!(stat_file("t_unit.csv") && stat_file(&cat_files::stats_file(7)) && !stat_file("unitbuy.csv") && !stat_file("Unit_Explanation8_en.csv"));
    }

    // A forgiven fault's reason can hold newlines and tabs; the fault file keeps one record per line.
    #[test]
    fn fault_records_survive_a_round_trip() {
        let reason = "main_draw:imgcut_get_sprite_cut:9\treached 16\npast its limit of 1 \\ end";
        let text = format!("12\t{}\t{}\n", escape("main_draw.rs:9"), escape(reason));

        assert_eq!(parse_faults(&text), vec![Forgiven { frame: 12, site: "main_draw.rs:9".to_owned(), reason: reason.to_owned() }]);
        assert!(parse_faults("garbage without tabs\n").is_empty());
    }

    // A tape written before the tutorial flags, the Legend Quest redirect and the saved trust fund balances existed must still open.
    #[test]
    fn an_older_save_still_parses() {
        let text = r#"{"setup":{"stage":{"map_id":24052,"stage":9,"layout":null,"crown":0,"map_name":"","stage_name":""},"lineup":[],"tech":[],"treasures":[],"cannon":0,"style":0,"foundation":0,"parts":{},"items":[],"speed_engaged":false,"altar":null,"cat_god":"Present"}}"#;
        let save: Save = serde_json::from_str(text).expect("older save");

        assert!(save.setup.tutorial.battle_cleared && save.setup.tutorial.shop_seen);
        assert_eq!(save.setup.stage.dungeon_stage, None);
        assert_eq!(save.setup.war_funds, 0, "nothing was seeded back then, so a replay has to play with none");
        assert_eq!(save.setup.expenses, 0);
    }

    // Only a unit's own stats and description count as unit files; a hybrid replay falls back to nothing else.
    #[test]
    fn unit_files_are_numbered_from_one() {
        assert_eq!(unit_file("unit001.csv"), Some(0));
        assert_eq!(unit_file("Unit_Explanation45_en.csv"), Some(44));
        assert_eq!(unit_file("unit000.csv"), None);
        assert_eq!(unit_file("unitbuy.csv"), None);
        assert_eq!(unit_file("stage00.csv"), None);
    }
}
