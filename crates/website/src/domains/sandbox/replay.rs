mod shelf;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;

use codex::combat::Switch;
use codex::common::padded_id;
use foundry::common::text::frames;
use foundry::domains::cat::scanner::{self, CatEntry};
use foundry::domains::sandbox::base::Parts;
use foundry::domains::sandbox::jailbreak::Board;
use foundry::domains::sandbox::loadout::{self as sheet, Sources};
use foundry::domains::sandbox::replay::{self as tape, Save, Unit, name_of, parent_of, rebased_name};
use foundry::systems::loadout::{self, Action, Format};
use foundry::systems::treasure::{self, Bonus};

use crate::domains::cat::{self, SelectedCat, icons};
use crate::domains::settings;
use crate::platform::Platform;
use crate::platform::battle::{Filming, Pick, ShelfCommand};
use crate::systems::context::{self, Shared};
use crate::systems::export::{self, Written};
use crate::systems::images;
use crate::systems::picture::Pic;
use crate::widget::{Superscript, drawer, popup};

use super::arena::{self, Video, Work};
use super::orbs::{self, Book, Shelf};
use super::{Cats, Dialog};

const LATEST_LABEL: &str = "Latest Battle";
const FOLDER_HINT: &str = "Folder Name";
const TITLE_HINT: &str = "Replay Title";
const SAVE_LABELS: [&str; 3] = ["Save to Library", "Saving...", "Saved!"];
const REPLAYS_LABEL: &str = "Replays";
const ENTER: &str = "Enter";
const MP4_SUFFIX: &str = ".mp4";
const ITEM_SHEET: &str = "img019";
const SHARE_ACTION_KEY: &str = "replay-export-action";
const SHARE_FORMAT_KEY: &str = "replay-export-format";
const UNSAVED_HINT: &str = "Can't delete a replay that isn't saved!";
const BCV_ACCEPT: &str = ".bcv";
const BCV_SUFFIX: &str = ".bcv";
const LABEL_SIZE: f32 = 14.0;
const MEGABYTE: f64 = 1024.0 * 1024.0;
const COLUMNS: usize = 5;
const LINES: usize = 2;
const CONTENT_WIDTH: f32 = 515.0;
const CARD_PADDING: f32 = 12.0;
const CARD_BORDER: f32 = 3.0;
const SMALLEST: f32 = 0.45;
const TEXT_FLOOR: f32 = 0.8;
const CELL_WIDTH: f32 = 110.0;
const CELL_HEIGHT: f32 = 85.0;
const CELL_GAP: f32 = 6.0;
const BADGE_SIZE: f32 = 12.0;
const ORB_SIZE: f32 = 26.0;
const ORB_STEP: f32 = 0.55;
const COIN_SIZE: f32 = 18.0;
const SLOT_ORB_SIZE: f32 = 44.0;
const FIRST_TALENT_FORM: usize = 2;
const DOUBLE_CLICK_MS: f64 = 400.0;
const NP_ICON: &str = "gatyaitemD_07_f.png";
const FORM_LETTERS: [char; 4] = ['f', 'c', 's', 'u'];
const CROWN_GLYPH: &str = "\u{1F732}";
const UNIT_WIDTH: f32 = 760.0;
const EXPORT_LABELS: [&str; 3] = ["Export to BCV", "Exporting...", "Exported!"];
const UPLOAD_LABELS: [&str; 3] = ["Upload", "Uploading...", "Uploaded!"];
const FAILURE_LABEL: &str = "Failed!";
const DELETE_LABEL: &str = "Delete";
const CONFIRM_LABEL: &str = "Continue?";
const CONFIRM_MS: u32 = 2000;
const VIDEO_LABEL: &str = "Export to MP4";
const ABORT_LABEL: &str = "Abort Export";
const ABORTING_LABEL: &str = "Aborting...";
const TERMINATED_LABEL: &str = "Export Terminated!";
const NO_VIDEO_HINT: &str = "Requires a browser that can encode video";
const QUALITY_LABEL: &str = "Quality %";
const COLLISION_LABEL: &str = "Show Collision";
const COLLISION_HINT: &str = "Draws every unit's collision boxes over this replay and its exported video\nFollows the Combat options under Settings > Animation";
const ON: &str = "On";
const OFF: &str = "Off";
const COMPRESSION_LABEL: &str = "Compression %";
const QUALITY_HINT: &str = "80";
const COMPRESSION_HINT: &str = "30";
const DEFAULT_QUALITY: u32 = 80;
const DEFAULT_COMPRESSION: u32 = 30;
const PERCENT_MIN: u32 = 1;
const PERCENT_MAX: u32 = 100;
const FULL: &str = "replay-manage";
const HALF: &str = "replay-half";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Confirm {
    Folder,
    Delete,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Await {
    Folder,
    Replay,
}

#[derive(Clone, Copy, PartialEq)]
struct Browse {
    expanded: Signal<HashSet<String>>,
    search: Signal<String>,
    rename: Signal<String>,
    dirty: Signal<bool>,
    keeping: Signal<bool>,
    sent: Signal<Option<(String, String)>>,
    awaiting: Signal<Option<Await>>,
    acted: Signal<Option<String>>,
    title: Signal<Option<MountedEvent>>,
    focusing: Signal<bool>,
    open: Signal<bool>,
    confirming: Signal<Option<Confirm>>,
    confirm_round: Signal<u32>,
}

impl Browse {
    fn target(self, battle: arena::Battle) -> Option<String> {
        let folder = battle.folder.peek().clone();
        let pick = *battle.picked.peek();

        folder.or_else(|| match pick {
            Pick::Stored(id) => battle.rack.peek().held(id).map(|racked| racked.path.clone()),
            Pick::Latest => None,
        })
    }

    fn creation_parent(self, battle: arena::Battle) -> String {
        let folder = battle.folder.peek().clone();
        let pick = *battle.picked.peek();

        folder.unwrap_or_else(|| match pick {
            Pick::Stored(id) => battle.rack.peek().held(id).map_or_else(String::new, |racked| parent_of(&racked.path).to_owned()),
            Pick::Latest => String::new(),
        })
    }

    fn sync(self, platform: &Platform, battle: arena::Battle) {
        let (mut sent, mut acted) = (self.sent, self.acted);
        let Some(target) = self.target(battle) else {
            return;
        };
        let typed = self.rename.peek().clone();
        let wanted = typed.trim();

        if wanted.is_empty() || wanted == name_of(&target) {
            return;
        }

        let attempt = (target.clone(), wanted.to_owned());
        let tried = sent.peek().clone();

        if tried.as_ref() == Some(&attempt) {
            return;
        }

        sent.set(Some(attempt));
        acted.set(Some(target.clone()));
        battle.shelve(platform, ShelfCommand::Rename { path: target, name: wanted.to_owned() });
    }

    fn settle(self, battle: arena::Battle) {
        let (mut rename, mut dirty, mut sent) = (self.rename, self.dirty, self.sent);
        let name = self.target(battle).map_or_else(String::new, |path| name_of(&path).to_owned());

        if *rename.peek() != name {
            rename.set(name);
        }

        if *dirty.peek() {
            dirty.set(false);
        }

        if sent.peek().is_some() {
            sent.set(None);
        }
    }
}
const READY_LABEL: &str = "Ready";
const MISSING: &str = "Missing";
const GAME_LABELS: [&str; 4] = ["App", "Version", "Map", "Stage"];
const UNKNOWN: &str = "Unknown";

#[derive(Clone, PartialEq)]
struct Tile {
    id: u32,
    form: usize,
    level: String,
    cost: Option<String>,
    inspected: String,
    talents: Vec<(i32, i32)>,
    talented: bool,
    orbs: Vec<u32>,
    slots: Vec<Option<u32>>,
    icon: Option<String>,
}

fn clamped(level: u32, plus: u32, altar_cap: Option<i32>) -> (u32, u32) {
    match altar_cap {
        Some(cap) => (u32::try_from(cap).map_or(level, |cap| level.min(cap.saturating_add(1))), 0),
        None => (level, plus),
    }
}

fn tile(unit: &Unit, save: &Save, slot: usize, cat: Option<&CatEntry>) -> Tile {
    let (level, plus) = clamped(unit.level, unit.plus, save.altar_cap);
    let mut worn = unit.orbs.clone();

    worn.sort_unstable();

    let mut slots: Vec<Option<u32>> = Vec::new();

    for (at, orb) in &worn {
        if let (Ok(at), Ok(orb)) = (usize::try_from(*at), u32::try_from(*orb)) {
            if slots.len() <= at {
                slots.resize(at + 1, None);
            }

            slots[at] = Some(orb);
        }
    }

    Tile {
        id: u32::try_from(unit.unit).unwrap_or(0),
        form: usize::try_from(unit.form).unwrap_or(0),
        level: if plus == 0 { format!("Lv{level}") } else { format!("Lv{level}+{plus}") },
        cost: save.costs.get(slot).copied().filter(|cost| *cost >= 0).map(|cost| format!("{cost}\u{00a2}")),
        inspected: if plus == 0 { level.to_string() } else { format!("{level}+{plus}") },
        talents: unit.talents.clone(),
        talented: unit.talented(cat.and_then(|cat| cat.talent_data.as_ref())),
        orbs: worn.into_iter().filter_map(|(_, orb)| u32::try_from(orb).ok()).collect(),
        slots,
        icon: save.icons.get(slot).filter(|name| !name.is_empty()).cloned(),
    }
}

fn work_button<'a>(work: Work, labels: [&'a str; 3], width: &str) -> (&'a str, String) {
    let (label, style) = match work {
        Work::Idle => (labels[0], "btn-primary"),
        Work::Running => (labels[1], "btn-status-warning"),
        Work::Done => (labels[2], "btn-status-success"),
        Work::Failed => (FAILURE_LABEL, "btn-status-danger"),
    };

    (label, format!("btn {style} {width}"))
}

fn video_button(video: Video) -> (&'static str, &'static str) {
    match video {
        Video::Idle => (VIDEO_LABEL, "btn btn-primary replay-manage"),
        Video::Running => (ABORT_LABEL, "btn btn-danger replay-manage"),
        Video::Aborting => (ABORTING_LABEL, "btn btn-danger replay-manage"),
        Video::Done => (EXPORT_LABELS[2], "btn btn-status-success replay-manage"),
        Video::Failed => (FAILURE_LABEL, "btn btn-status-danger replay-manage"),
        Video::Terminated => (TERMINATED_LABEL, "btn btn-status-danger replay-manage"),
    }
}

fn percentage(input: &str) -> Option<(Option<u32>, String)> {
    if !input.chars().all(|glyph| glyph.is_ascii_digit()) {
        return None;
    }

    if input.is_empty() {
        return Some((None, String::new()));
    }

    let clamped = input.parse::<u32>().unwrap_or(PERCENT_MAX).clamp(PERCENT_MIN, PERCENT_MAX);

    Some((Some(clamped), clamped.to_string()))
}

fn arm(platform: &Platform, mut confirming: Signal<Option<Confirm>>, mut round: Signal<u32>, which: Confirm) -> bool {
    let next = *round.peek() + 1;

    round.set(next);

    if *confirming.peek() == Some(which) {
        confirming.set(None);

        return true;
    }

    confirming.set(Some(which));

    let sleeper = platform.clone();

    spawn(async move {
        sleeper.host().sleep(CONFIRM_MS).await;

        if *round.peek() == next {
            confirming.set(None);
        }
    });

    false
}

fn bundle_name(file: &str) -> String {
    let stem = file.len().checked_sub(BCV_SUFFIX.len()).filter(|&cut| file.get(cut..).is_some_and(|tail| tail.eq_ignore_ascii_case(BCV_SUFFIX))).and_then(|cut| file.get(..cut));

    stem.unwrap_or(file).to_owned()
}

fn scale(room: f32) -> f32 {
    let grid = CELL_WIDTH * COLUMNS as f32 + CELL_GAP * (COLUMNS as f32 - 1.0);

    let inner = if room >= CONTENT_WIDTH { CONTENT_WIDTH - CARD_PADDING * 2.0 } else { room - (CARD_PADDING + CARD_BORDER) * 2.0 };

    (inner / grid).clamp(SMALLEST, 1.0)
}

fn talent_levels(cat: &CatEntry, talents: &[(i32, i32)]) -> HashMap<u8, u8> {
    let Some(groups) = cat.talent_data.as_ref() else {
        return HashMap::new();
    };

    talents
        .iter()
        .filter_map(|(ability, level)| {
            let index = groups.groups.iter().position(|group| i32::from(group.ability_id) == *ability)?;

            Some((u8::try_from(index).ok()?, u8::try_from(*level).ok()?))
        })
        .collect()
}

#[component]
fn Card(title: String, children: Element) -> Element {
    rsx! {
        div { class: "card-outlined replay-card",
            div { class: "section",
                div { class: "section-title", "{title}" }
                div { class: "rule" }
                {children}
            }
        }
    }
}

#[component]
fn Field(label: String, children: Element) -> Element {
    rsx! {
        div { class: "replay-field",
            span { class: "replay-label", "{label}" }
            {children}
        }
    }
}

#[component]
pub(crate) fn Replays(globals: Shared, cats: Option<Cats>) -> Element {
    let platform = use_context::<Platform>();
    let battle = arena::battle();
    let mut cat_state = cat::provide_locked();
    let pictures = images::pictures();
    let shared = globals.clone();
    let shelf = use_memo(use_reactive!(|shared| Shelf(Rc::new(Book::load(&shared)))));
    let shelf = shelf();
    let mut open: Signal<Option<usize>> = use_signal(|| None);
    let summons = popup::summons();
    let mut shown: Signal<Option<Rc<CatEntry>>> = use_signal(|| None);
    let mut clicked: Signal<Option<(usize, f64)>> = use_signal(|| None);
    let latest = battle.viewed();
    let picked = (battle.picked)();
    let folder = (battle.folder)();
    let rack = (battle.rack)();
    let saving = (battle.saving)();
    let exporting = (battle.exporting)();
    let uploading = (battle.uploading)();
    let job = (battle.job)();
    let video = (battle.video)();
    let settings = context::settings();
    let mut sandbox = super::state::state();
    let collision = sandbox.read().replay_collision;
    let confirming: Signal<Option<Confirm>> = use_signal(|| None);
    let confirm_round = use_signal(|| 0u32);
    let browse = Browse {
        expanded: use_signal(HashSet::new),
        search: use_signal(String::new),
        rename: use_signal(String::new),
        dirty: use_signal(|| false),
        keeping: use_signal(|| false),
        sent: use_signal(|| None),
        awaiting: use_signal(|| None),
        acted: use_signal(|| None),
        title: use_signal(|| None),
        focusing: use_signal(|| false),
        open: use_signal(|| false),
        confirming,
        confirm_round,
    };
    let follower = platform.clone();

    use_effect(move || {
        let rack = (battle.rack)();
        let landed = battle.landed.peek().clone().map(|(_, path)| path);
        let exists = |path: &str| rack.find(path).is_some() || (!path.is_empty() && rack.holds_folder(path));
        let (mut expanded, mut acted, mut awaiting, mut keeping, mut folder) = (browse.expanded, browse.acted, browse.awaiting, browse.keeping, battle.folder);
        let moved = acted.peek().clone();

        if let (Some(old), Some(new)) = (moved, landed.as_ref())
            && !exists(&old)
        {
            let carried: HashSet<String> = expanded.peek().iter().map(|path| rebased_name(path, &old, new).unwrap_or_else(|| path.clone())).collect();
            let followed = folder.peek().as_deref().and_then(|path| rebased_name(path, &old, new));

            expanded.set(carried);
            acted.set(None);

            if let Some(path) = followed {
                keeping.set(true);
                folder.set(Some(path));
            }
        }

        let wanted = *awaiting.peek();

        match (wanted, landed) {
            (Some(Await::Folder), Some(path)) if rack.holds_folder(&path) => {
                let (mut focusing, shown) = (browse.focusing, browse.title.peek().clone());

                expanded.with_mut(|held| {
                    held.insert(parent_of(&path).to_owned());
                });
                awaiting.set(None);
                folder.set(Some(path));
                focusing.set(true);

                if let Some(mounted) = shown {
                    spawn(async move {
                        let _ = mounted.set_focus(true).await;
                    });
                }
            }
            (Some(Await::Replay), Some(path)) => {
                if let Some(found) = rack.find(&path) {
                    expanded.with_mut(|held| {
                        held.insert(parent_of(&path).to_owned());
                    });
                    awaiting.set(None);
                    folder.set(None);
                    battle.pick(&follower, Pick::Stored(found.id));
                }
            }
            _ => {}
        }

        let lost = folder.peek().as_deref().is_some_and(|path| !rack.holds_folder(path));

        if lost {
            folder.set(None);
        }

        if *browse.dirty.peek() {
            browse.sync(&follower, battle);
        }
    });
    use_effect(move || {
        let (pick, folder) = ((battle.picked)(), (battle.folder)());
        let (mut rename, mut dirty, mut sent, mut keeping) = (browse.rename, browse.dirty, browse.sent, browse.keeping);

        if keeping.replace(false) {
            return;
        }

        let name = folder.as_deref().map(|path| name_of(path).to_owned()).or_else(|| match pick {
            Pick::Stored(id) => battle.rack.peek().held(id).map(|racked| name_of(&racked.path).to_owned()),
            Pick::Latest => None,
        });

        rename.set(name.unwrap_or_default());
        dirty.set(false);
        sent.set(None);
    });
    let mut quality_text = use_signal(|| settings.peek().sandbox.video_quality.map(|value| value.to_string()).unwrap_or_default());
    let mut compression_text = use_signal(|| settings.peek().sandbox.video_compression.map(|value| value.to_string()).unwrap_or_default());
    let vault = globals.0.vault();
    let vfs = &vault.vfs;
    let save = latest.as_ref().map(|recorded| &recorded.save);
    let roster = cats.as_ref().map(|cats| Rc::clone(&cats.0));
    let id_width = roster.as_deref().map_or(0, |roster| scanner::roster_width(roster));
    let cat_of = |id: u32| roster.as_ref().and_then(|roster| roster.iter().find(|cat| cat.id == id));
    let tiles: Vec<Tile> = save.map_or_else(Vec::new, |save| {
        save.setup.lineup.iter().enumerate().map(|(slot, unit)| tile(unit, save, slot, u32::try_from(unit.unit).ok().and_then(cat_of))).collect()
    });
    let icon_of = |tile: &Tile| -> Option<Rc<str>> {
        let drawn = tile.icon.as_deref().and_then(|name| vfs.find(name));
        let scanned = cat_of(tile.id).and_then(|cat| scanner::deploy_icon(vfs, cat, tile.form));
        let path = drawn.or(scanned).or_else(|| FORM_LETTERS.get(tile.form).and_then(|letter| vfs.find(format!("uni{}_{letter}00.png", padded_id(tile.id)).as_str())));

        path.and_then(|path| pictures.trimmed(&path)).map(|sized| sized.url)
    };
    let coin = vfs.find(NP_ICON).and_then(|path| pictures.trimmed(&path)).map(|sized| sized.url);
    let mut room = use_signal(|| CONTENT_WIDTH);
    let scale = scale(room());
    let (cell_width, cell_height, gap) = (CELL_WIDTH * scale, CELL_HEIGHT * scale, CELL_GAP * scale);
    let badge = BADGE_SIZE * scale.max(TEXT_FLOOR);
    let orb_size = ORB_SIZE * scale;
    let time = latest.as_ref().map_or_else(|| MISSING.to_owned(), |recorded| frames::label(i32::try_from(recorded.frames).unwrap_or(i32::MAX)));
    let screen = save.map_or_else(|| MISSING.to_owned(), |save| format!("{} \u{00d7} {}", save.screen.width.round(), save.screen.height.round()));
    let assets = latest.as_ref().map_or_else(|| MISSING.to_owned(), |recorded| format!("{} files", recorded.assets));
    let size = latest.as_ref().map_or_else(|| MISSING.to_owned(), |recorded| format!("{:.1} MB", recorded.bytes as f64 / MEGABYTE));
    let ready = latest.is_some();
    let filming = matches!(video, Video::Running | Video::Aborting);
    let busy = exporting == Work::Running || uploading == Work::Running || saving == Work::Running || filming;
    let stored = match picked {
        Pick::Stored(id) => rack.held(id).cloned(),
        Pick::Latest => None,
    };
    let (save_label, save_class) = work_button(saving, SAVE_LABELS, FULL);
    let renamed = (browse.rename)();
    let (title_platform, saver) = (platform.clone(), platform.clone());
    let compact = (drawer::drawers().compact)();
    let titled = folder.is_some() || stored.is_some();
    let (mut title, mut focusing) = (browse.title, browse.focusing);
    let latest_picked = picked == Pick::Latest;
    let (saves, exports) = (compact || latest_picked, compact || !latest_picked);
    let deletes = compact || !latest_picked;
    let delete_hint = (!deletes).then_some(UNSAVED_HINT);
    let video_name = stored.as_ref().map_or_else(String::new, |racked| format!("{}{MP4_SUFFIX}", name_of(&racked.path)));
    let share_action = use_signal(|| platform.host().recall(SHARE_ACTION_KEY).and_then(|held| Action::named(&held)).unwrap_or_default());
    let share_format = use_signal(|| platform.host().recall(SHARE_FORMAT_KEY).and_then(|held| Format::named(&held)).unwrap_or_default());
    let shared_name = stored.as_ref().map_or_else(|| LATEST_LABEL.to_owned(), |racked| name_of(&racked.path).to_owned());
    let scanned = roster.is_some();
    let (text_cats, text_globals, text_seen, text_name) = (roster.clone(), globals.clone(), latest.clone(), shared_name.clone());
    let share_text = use_callback(move |format: Format| {
        let (cats, recorded) = (text_cats.as_ref()?, text_seen.as_ref()?);
        let vault = text_globals.0.vault();
        let (lineup, config) = sheet::recorded(&recorded.save.setup, cats, &text_name, emulator::runtime::CASTLE_PART);
        let parts = Parts::load(&vault.vfs);
        let treasures = vault.vds.treasures.catalog(&vault.vfs);
        let version = if recorded.save.version.is_empty() { emulator::runtime::VERSION } else { recorded.save.version.as_str() };
        let sources = Sources { cats, config: &config, parts: &parts, treasures: &treasures, global: text_globals.0.context(), version };
        let written = sheet::lineup(&lineup, &sources, format);

        Some(Written { body: loadout::lineup_text(&written, format)?, file: loadout::lineup_file_name(&written, format)? })
    });
    let (shot_cats, shot_globals, shot_seen, shot_pictures) = (roster.clone(), globals.clone(), latest.clone(), pictures.clone());
    let share_shot = use_callback(move |()| {
        let (cats, recorded) = (shot_cats.as_ref()?, shot_seen.as_ref()?);
        let vault = shot_globals.0.vault();
        let (lineup, config) = sheet::recorded(&recorded.save.setup, cats, &shared_name, emulator::runtime::CASTLE_PART);
        let parts = Parts::load(&vault.vfs);
        let treasures = vault.vds.treasures.catalog(&vault.vfs);
        let version = if recorded.save.version.is_empty() { emulator::runtime::VERSION } else { recorded.save.version.as_str() };
        let sources = Sources { cats, config: &config, parts: &parts, treasures: &treasures, global: shot_globals.0.context(), version };

        Some(Rc::new(export::LineupShot {
            data: sheet::picture(&lineup, &sources),
            sheets: icons::sheets(&shot_pictures, &shot_globals, icons::IMG015),
            items: icons::sheets(&shot_pictures, &shot_globals, ITEM_SHEET),
            priority: settings.peek().general.language_priority.clone(),
        }))
    });

    use_effect(use_reactive!(|titled| {
        if !titled && title.peek().is_some() {
            title.set(None);
        }
    }));
    let mut rename = browse.rename;
    let mut dirty = browse.dirty;
    let mut awaiting = browse.awaiting;
    let can_film = platform.host().can_film();
    let confirm = confirming();
    let (export_label, export_class) = work_button(exporting, EXPORT_LABELS, FULL);
    let (upload_label, upload_class) = work_button(uploading, UPLOAD_LABELS, HALF);
    let delete_label = if confirm == Some(Confirm::Delete) { CONFIRM_LABEL } else { DELETE_LABEL };
    let (video_label, video_class) = video_button(video);
    let video_enabled = match video {
        Video::Running => true,
        Video::Aborting => false,
        _ => ready && !busy && can_film,
    };
    let video_hint = (!can_film).then_some(NO_VIDEO_HINT);
    let (status, ratio) = job.map_or_else(|| (READY_LABEL.to_owned(), 100.0), |job| (job.label, job.ratio * 100.0));
    let export_name = stored.as_ref().map_or_else(String::new, |racked| format!("{}{BCV_SUFFIX}", name_of(&racked.path)));
    let delete_path = stored.as_ref().map(|racked| racked.path.clone());
    let count = folder.as_deref().map(|path| rack.count(path));
    let exporter = platform.clone();
    let filmer = platform.clone();
    let quality_platform = platform.clone();
    let compression_platform = platform.clone();
    let uploader = platform.clone();
    let deleter = platform.clone();
    let opened = open().and_then(|slot| tiles.get(slot).cloned()).and_then(|tile| {
        let granted = shown().filter(|cat| cat.id == tile.id);

        granted.or_else(|| cat_of(tile.id).cloned().map(Rc::new)).map(|cat| (tile, cat))
    });
    let recorded = Rc::new(save.map(|save| (save.setup.stage.map_id, save.setup.stage.crown, save.setup.jailbreak.clone(), treasure::recorded_levels(&save.setup.treasures))));

    rsx! {
        div { class: "replay-layout",
        shelf::List { browse }
        div {
            class: "replay-page scroll",
            onresize: move |event| {
                if let Ok(size) = event.data().get_content_box_size()
                    && *room.peek() != size.width as f32
                {
                    room.set(size.width as f32);
                }
            },
            if folder.is_some() || stored.is_some() {
                input {
                    class: "input replay-title",
                    r#type: "text",
                    placeholder: if folder.is_some() { FOLDER_HINT } else { TITLE_HINT },
                    value: "{renamed}",
                    oninput: move |event| {
                        rename.set(tape::clean_name(&event.value()));
                        dirty.set(true);
                        browse.sync(&title_platform, battle);
                    },
                    onblur: move |_| {
                        focusing.set(false);
                        browse.settle(battle);
                    },
                    onmounted: move |event: MountedEvent| {
                        let focus = *focusing.peek();

                        title.set(Some(event.clone()));

                        if focus {
                            spawn(async move {
                                let _ = event.set_focus(true).await;
                            });
                        }
                    },
                    onkeydown: move |event| {
                        if event.data().key().to_string() == ENTER {
                            browse.settle(battle);
                        }
                    },
                }
            } else {
                div { class: "input field replay-title", "{LATEST_LABEL}" }
            }
            div { class: "rule replay-rule" }
            if let Some(count) = count {
                Card { title: "Folder",
                    Field { label: REPLAYS_LABEL, span { "{count}" } }
                }
            }
            if folder.is_none() {
            Card { title: "Meta",
                Field { label: "Time",
                    if latest.is_some() {
                        Superscript { text: time.clone(), size: LABEL_SIZE }
                    } else {
                        span { "{time}" }
                    }
                }
                Field { label: "Screen", span { "{screen}" } }
                Field { label: "Assets", span { "{assets}" } }
                Field { label: "Size", span { "{size}" } }
            }
            Card { title: "Game",
                match save {
                    Some(save) => {
                        let entry = &save.setup.stage;
                        let map = if entry.map_name.is_empty() { format!("Map {}", entry.map_id) } else { entry.map_name.clone() };
                        let named = if entry.stage_name.is_empty() { format!("Stage {}", entry.stage + 1) } else { entry.stage_name.clone() };
                        let app = if save.app.is_empty() { UNKNOWN.to_owned() } else { save.app.clone() };
                        let version = if save.version.is_empty() { UNKNOWN.to_owned() } else { save.version.clone() };
                        let crowns = entry.crown + 1;

                        rsx! {
                            Field { label: "App", span { "{app}" } }
                            Field { label: "Version", span { "{version}" } }
                            Field { label: "Map", span { "{map}" } }
                            Field { label: "Stage",
                                span { "{named} [{crowns}" }
                                span { class: "symbols", "{CROWN_GLYPH}" }
                                span { "]" }
                            }
                        }
                    }
                    None => rsx! {
                        for label in GAME_LABELS {
                            Field { key: "{label}", label: label.to_owned(), span { "{MISSING}" } }
                        }
                    },
                }
            }
            Card { title: "Lineup",
                div { class: "replay-share",
                    div { class: "replay-share-row",
                        export::ExportChoices { action: share_action, format: share_format, action_key: SHARE_ACTION_KEY, format_key: SHARE_FORMAT_KEY }
                    }
                    export::LineupGenerate { request: share_shot, text: share_text, action: share_action, format: share_format, idle: !ready || !scanned }
                }
                div { class: "deck-grid", style: "gap: {gap}px;",
                    for line in 0..LINES {
                        div { key: "{line}", class: "deck-row", style: "gap: {gap}px;",
                            for column in 0..COLUMNS {
                                {
                                    let slot = line * COLUMNS + column;
                                    let size_style = format!("width: {cell_width}px; height: {cell_height}px;");

                                    match tiles.get(slot) {
                                        None => rsx! { div { key: "{slot}", class: "deck-cell", style: "{size_style}" } },
                                        Some(held) => {
                                            let icon = icon_of(held);
                                            let fallback = format!("{:0width$}-{}", held.id, held.form + 1, width = id_width);
                                            let coin = coin.clone().filter(|_| held.talented);
                                            let presser = platform.clone();
                                            let seeded = held.clone();
                                            let roster = roster.clone();
                                            let recorded = Rc::clone(&recorded);
                                            let tables = globals.clone();

                                            rsx! {
                                                div {
                                                    key: "{slot}",
                                                    class: "deck-cell filled clickable",
                                                    style: "{size_style}",
                                                    onclick: move |_| {
                                                        let now = presser.host().now();
                                                        let doubled = clicked.take().is_some_and(|(held, at)| held == slot && now - at <= DOUBLE_CLICK_MS);

                                                        if doubled {
                                                            if let Some((roster, cat)) = roster.as_ref().and_then(|roster| Some((roster, roster.iter().find(|cat| cat.id == seeded.id)?))) {
                                                                let (grants, treasure) = recorded.as_ref().as_ref().and_then(|(map_id, crown, picks, levels)| {
                                                                    let board = Board::load(tables.0.context(), roster, *map_id, *crown)?;
                                                                    let run = board.run_from(&picks.roster, &picks.bonuses, picks.cannon, &picks.registered);

                                                                    Some((board.grants(&run, seeded.id), board.treasure(&tables.0.catalog, levels)))
                                                                }).unzip();
                                                                let treasure = treasure.or_else(|| recorded.as_ref().as_ref().map(|(.., levels)| Bonus::from_levels(&tables.0.catalog, levels)));
                                                                let mut cat = cat.clone();

                                                                if let Some(grants) = grants.as_ref() {
                                                                    cat.talent_data = (!grants.talent.groups.is_empty()).then(|| grants.talent.clone());
                                                                }

                                                                let levels = grants.as_ref().map_or_else(|| talent_levels(&cat, &seeded.talents), |grants| grants.levels.clone());

                                                                cat_state.seed(&cat, seeded.form, &seeded.inspected, &levels, &seeded.slots);
                                                                cat_state.granted.set(grants.map(Rc::new));
                                                                cat_state.treasure.set(treasure);
                                                                shown.set(Some(Rc::new(cat)));
                                                            }

                                                            open.set(Some(slot));
                                                            summons.call();
                                                        } else {
                                                            clicked.set(Some((slot, now)));
                                                        }
                                                    },
                                                    match icon {
                                                        Some(url) => rsx! { Pic { url, class: "deck-face" } },
                                                        None => rsx! { div { class: "deck-fallback", style: "font-size: {badge}px;", "{fallback}" } },
                                                    }
                                                    div { class: "deck-orbs", style: "height: {orb_size}px;",
                                                        for (place, orb) in held.orbs.iter().enumerate() {
                                                            div { key: "{place}", class: "deck-orb", style: "left: {place as f32 * orb_size * ORB_STEP}px;",
                                                                {orbs::picture(&pictures, &shelf.0.orbs, *orb, orb_size)}
                                                            }
                                                        }
                                                    }
                                                    if let Some(coin) = coin {
                                                        Pic { url: coin, class: "deck-coin", style: format!("height: {}px;", COIN_SIZE * scale) }
                                                    }
                                                    div { class: "deck-badge deck-level", style: "font-size: {badge}px;", "{held.level}" }
                                                    if let Some(cost) = held.cost.as_ref() {
                                                        div { class: "deck-badge deck-cost", style: "font-size: {badge}px;", "{cost}" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Card { title: "Manage",
                div { class: "replay-manage-column",
                    div { class: "replay-manage-buttons",
                        label { class: "replay-knob", title: COLLISION_HINT,
                            span { "{COLLISION_LABEL}" }
                            select { class: "combo replay-knob-select", value: if collision { ON } else { OFF },
                                onchange: move |event| {
                                    let shown = event.value() == ON;

                                    sandbox.write().replay_collision = shown;
                                },
                                option { value: ON, selected: collision, "{ON}" }
                                option { value: OFF, selected: !collision, "{OFF}" }
                            }
                        }
                        if saves {
                            button {
                                class: "{save_class}",
                                disabled: !ready || busy || !latest_picked,
                                onclick: move |_| {
                                    let naming = settings.peek().sandbox.saved_bcv_name;

                                    battle.save(&saver, naming, String::new());
                                },
                                "{save_label}"
                            }
                        }
                        if exports {
                            button { class: "{export_class}", disabled: !ready || busy, onclick: move |_| battle.export(&exporter, picked, export_name.clone()), "{export_label}" }
                        }
                        div { class: "replay-hint", title: video_hint,
                            button {
                                class: "{video_class}",
                                disabled: !video_enabled,
                                onclick: move |_| match video {
                                    Video::Running => battle.abort_film(&filmer),
                                    Video::Aborting => {}
                                    _ => {
                                        let held = settings.peek();
                                        let filming = Filming {
                                            pick: picked,
                                            name: video_name.clone(),
                                            source: held.sandbox.replay_source,
                                            priority: held.general.language_priority.clone(),
                                            quality: held.sandbox.video_quality.unwrap_or(DEFAULT_QUALITY),
                                            compression: held.sandbox.video_compression.unwrap_or(DEFAULT_COMPRESSION),
                                            collision: sandbox.peek().replay_collision.then(|| held.animation.combat_look()),
                                        };

                                        drop(held);
                                        battle.film(&filmer, filming);
                                    }
                                },
                                "{video_label}"
                            }
                        }
                        label { class: "replay-knob",
                            span { "{QUALITY_LABEL}" }
                            input {
                                class: "input replay-knob-input",
                                r#type: "text",
                                inputmode: "numeric",
                                placeholder: QUALITY_HINT,
                                value: "{quality_text}",
                                oninput: move |event| {
                                    if let Some((value, text)) = percentage(&event.value()) {
                                        settings::apply(&quality_platform, settings, |next| next.sandbox.video_quality = value);
                                        quality_text.set(text);
                                    }
                                },
                            }
                        }
                        label { class: "replay-knob",
                            span { "{COMPRESSION_LABEL}" }
                            input {
                                class: "input replay-knob-input",
                                r#type: "text",
                                inputmode: "numeric",
                                placeholder: COMPRESSION_HINT,
                                value: "{compression_text}",
                                oninput: move |event| {
                                    if let Some((value, text)) = percentage(&event.value()) {
                                        settings::apply(&compression_platform, settings, |next| next.sandbox.video_compression = value);
                                        compression_text.set(text);
                                    }
                                },
                            }
                        }
                        div { class: "replay-pair",
                            button {
                                class: "{upload_class}",
                                disabled: busy,
                                onclick: move |_| {
                                    let platform = uploader.clone();
                                    let parent = browse.creation_parent(battle);
                                    let picking = platform.host().pick_file(BCV_ACCEPT, u64::MAX);

                                    awaiting.set(Some(Await::Replay));

                                    spawn_forever(async move {
                                        match picking.await {
                                            Ok(Some(picked)) => match picked.bytes {
                                                Some(bytes) => battle.upload(&platform, bundle_name(&picked.name), parent, bytes.to_vec()),
                                                None => battle.unreadable(&platform, format!("the file is {} bytes, too large to read", picked.size)),
                                            },
                                            Ok(None) => {}
                                            Err(fault) => battle.unreadable(&platform, format!("the file could not be read: {fault}")),
                                        }
                                    });
                                },
                                "{upload_label}"
                            }
                            div { class: "replay-hint", title: delete_hint,
                                button {
                                    class: "btn btn-danger {HALF}",
                                    disabled: !ready || busy || !deletes,
                                    onclick: move |_| {
                                        if arm(&deleter, confirming, confirm_round, Confirm::Delete) {
                                            match delete_path.clone() {
                                                Some(path) => battle.shelve(&deleter, ShelfCommand::Remove(path)),
                                                None => battle.delete(&deleter),
                                            }
                                        }
                                    },
                                    "{delete_label}"
                                }
                            }
                        }
                    }
                    div { class: "replay-status", "{status}" }
                    div { class: "progress", div { style: "width: {ratio}%;" } }
                }
            }
            }
        }
        }
        if let Some((held, cat)) = opened {
            {
                let marks = cat_state.orb_marks(&cat, held.form, &globals);
                let flip = EventHandler::new(move |switch: Switch| {
                    let mut switches = cat_state.switches;
                    let mode = cat_state.lens.peek().mode;
                    let flipped = switches.peek().flipped(switch, mode);

                    switches.set(flipped);
                });
                let header = (held.form >= FIRST_TALENT_FORM && !held.slots.is_empty()).then(|| orbs::header(&pictures, &shelf.0.orbs, &held.slots, &marks, SLOT_ORB_SIZE, None, Some(flip)));
                let title = cat.display_name(held.form);

                rsx! {
                    Dialog { title, width: UNIT_WIDTH, class: "unit-popup", summons, onclose: move |()| open.set(None),
                        cat::Detail { cat: SelectedCat(Rc::clone(&cat)), globals: globals.clone(), extra: header }
                    }
                }
            }
        }
    }
}
