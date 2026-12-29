mod backups;
mod source;

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use slint::platform::WindowEvent;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use tracing::{debug, error, info, warn};

use codex::chapter::treasure::ARC_SLOTS;
use foundry::common::nav;
use foundry::common::system::architecture;
use foundry::common::files::io::APP_LANGUAGES;
use foundry::common::text::keys::sanitize;
use foundry::common::system::logs::{self, Outcome};
use foundry::common::text::ABOUT;
use foundry::domains::cat::files as cat_files;
use foundry::domains::import;
use foundry::domains::settings::{
    AnimSettings, COMBAT_HEIGHT_FLOOR, COMBAT_OPACITY_CEILING, CatDataSettings, CloudIdentity, CombatLayer, EditorMode, ExceptionList, ExceptionRule, FrameCount, HitPositions, ImportStructure, ReplaySource, SavedBcvName, RuleHandling, ScannerConfig, UpdateMode, UserKeys, Utf8Mode, lang,
};
use foundry::systems::treasure::{self, ARCS, Catalog};

use crate::pages::Context;
use crate::settings::{Exports, Orientation};
use crate::{AppWindow, ArcRow, ChapterFold, DialogKind, KeyRow, LangRow, LangToggle, RuleRow, Settings, SettingsTab, Shell, Tone, TreasureItem, TreasureSet, bridge, delivery, logging, picker, platform};

use super::sandbox;

const FEEDBACK_MS: u64 = 2000;
const RESTART_REQUIRED: &str = "!! Restart Required !!";
const LOGGING_DETAIL: &str = "The Logging change applies the next time the app starts";
const OPEN_FILES_LABEL: &str = "Open \"files\" Folder";
const CONFIRM_MS: u64 = 3000;
const ENTRY_DIGITS: usize = 4;
const GENERAL_TAB: i32 = 0;
const ANIMATION_TAB: i32 = 9;
const ABOUT_TAB: i32 = 10;
const LICENSES: &str = concat!(
    "========================================================================\nHAGANE\n========================================================================\n",
    include_str!("../../../../LICENSE"),
    "\n",
    include_str!("../../../foundry/assets/licenses.txt"),
);
const CHAPTER_TITLES: [[&str; 3]; 3] = [
    ["Empire of Cats Ch. 1", "Empire of Cats Ch. 2", "Empire of Cats Ch. 3"],
    ["Into the Future Ch. 1", "Into the Future Ch. 2", "Into the Future Ch. 3"],
    ["Cats of the Cosmos Ch. 1", "Cats of the Cosmos Ch. 2", "Cats of the Cosmos Ch. 3"],
];
const REGION_LABELS: [&str; 4] = ["Japan", "Global", "Taiwan", "Korea"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Deleting,
    Done,
}

pub struct State {
    tab: usize,
    folds: HashSet<usize>,
    keys: UserKeys,
    validation: Option<[(bool, bool); 4]>,
    keys_load: Option<bool>,
    keys_export: Option<bool>,
    keys_confirm: bool,
    cloud: CloudIdentity,
    cloud_load: Option<bool>,
    cloud_export: Option<bool>,
    cloud_validation: Option<[bool; 3]>,
    cloud_confirm: bool,
    rules: Vec<ExceptionRule>,
    rules_load: Option<bool>,
    rules_export: Option<bool>,
    rules_confirm: bool,
    languages_for: Option<usize>,
    game: Phase,
    confirm_game: bool,
    open_failed: bool,
    logs: Option<Outcome>,
    default_level: String,
    showcase: [String; 3],
    combat: [String; 4],
    timers: Vec<Timer>,
}

pub type Shared = Rc<RefCell<State>>;

fn shown(held: i32, fallback: i32) -> String {
    match held == fallback {
        true => String::new(),
        false => held.to_string(),
    }
}

fn overridden(typed: &str, fallback: i32) -> Option<i32> {
    match typed.trim() {
        "" => Some(fallback),
        typed => typed.parse::<i32>().ok(),
    }
}

fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

fn signed(text: &str) -> String {
    let trimmed = text.trim_start();
    let sign = if trimmed.starts_with('-') { "-" } else { "" };

    format!("{sign}{}", digits(trimmed))
}

fn format_size(size: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let size = size as f64;

    if size >= GB {
        format!("{:.1} GB", size / GB)
    } else if size >= MB {
        format!("{:.1} MB", size / MB)
    } else if size >= KB {
        format!("{:.1} KB", size / KB)
    } else {
        format!("{size:.1} B")
    }
}

fn typable(entry: &str) -> bool {
    entry.len() <= ENTRY_DIGITS && entry.chars().all(|glyph| glyph.is_ascii_digit() || glyph == '%')
}

fn later(state: &Shared, ui: &AppWindow, context: &Rc<Context>, ms: u64, change: impl FnOnce(&mut State) + 'static) {
    let timer = Timer::default();
    let landing = Rc::clone(state);
    let ctx = Rc::clone(context);
    let weak = ui.as_weak();

    let mut pending = Some(change);

    timer.start(TimerMode::SingleShot, Duration::from_millis(ms), move || {
        if let Some(change) = pending.take() {
            change(&mut landing.borrow_mut());
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &landing, &ctx);
        }
    });

    let mut held = state.borrow_mut();

    held.timers.retain(Timer::running);
    held.timers.push(timer);
}

impl State {
    fn new(context: &Rc<Context>) -> Self {
        let settings = context.state.settings();

        Self {
            tab: usize::from(context.memory.get().settings_tab).min(10),
            folds: HashSet::new(),
            keys: UserKeys::load(),
            validation: None,
            keys_load: None,
            keys_export: None,
            keys_confirm: false,
            cloud: CloudIdentity::default(),
            cloud_load: None,
            cloud_export: None,
            cloud_validation: None,
            cloud_confirm: false,
            rules: ExceptionList::load_or_default().rules,
            rules_load: None,
            rules_export: None,
            rules_confirm: false,
            languages_for: None,
            game: Phase::Idle,
            confirm_game: false,
            open_failed: false,
            logs: None,
            default_level: shown(settings.cat_data.default_level, CatDataSettings::default().default_level),
            showcase: [
                shown(settings.animation.default_showcase_walk, AnimSettings::default().default_showcase_walk),
                shown(settings.animation.default_showcase_idle, AnimSettings::default().default_showcase_idle),
                shown(settings.animation.default_showcase_kb, AnimSettings::default().default_showcase_kb),
            ],
            combat: [
                shown(settings.animation.combat_hit_fade, AnimSettings::default().combat_hit_fade),
                shown(settings.animation.combat_height, AnimSettings::default().combat_height),
                shown(settings.animation.combat_offset, AnimSettings::default().combat_offset),
                shown(settings.animation.combat_opacity, AnimSettings::default().combat_opacity),
            ],
            timers: Vec::new(),
        }
    }

    fn region_mut(&mut self, slot: usize) -> &mut foundry::domains::settings::RegionKey {
        match slot {
            0 => &mut self.keys.ja,
            1 => &mut self.keys.en,
            2 => &mut self.keys.tw,
            _ => &mut self.keys.ko,
        }
    }

    fn save_rules(&mut self) {
        let mut list = ExceptionList { rules: self.rules.clone(), ..Default::default() };

        list.save();
    }
}

pub fn treasure_models(treasures: &treasure::Config, catalog: &Catalog, folds: &HashSet<usize>) -> (Vec<ArcRow>, Vec<ChapterFold>, Vec<SharedString>) {
    let arcs: Vec<ArcRow> = ARCS.iter().enumerate().map(|(arc, name)| ArcRow { name: (*name).into(), value: treasures.arcs[arc].as_str().into(), tuned: treasures.is_tuned(arc) }).collect();
    let mut chapters = Vec::new();

    for (arc, slots) in ARC_SLOTS.iter().enumerate() {
        for (chapter, slot) in slots.iter().copied().enumerate() {
            let open = folds.contains(&slot);
            let groups = catalog.groups(slot);
            let sets: Vec<TreasureSet> = if open {
                groups
                    .iter()
                    .enumerate()
                    .filter(|(_, set)| set.members().next().is_some())
                    .map(|(group, set)| {
                        let items: Vec<TreasureItem> = set
                            .members()
                            .filter_map(|stage| {
                                let index = usize::try_from(stage).ok()?;
                                let label = catalog.item(slot, stage).map_or_else(|| format!("Treasure {}", stage + 1), str::to_owned);

                                Some(TreasureItem { label: label.into(), level: treasures.level(slot, index), stage: index as i32 })
                            })
                            .collect();

                        TreasureSet {
                            name: catalog.set(slot, group).map_or_else(|| format!("Set {}", group + 1), str::to_owned).into(),
                            effect: catalog.effect(slot, group).unwrap_or_default().into(),
                            items: ModelRc::new(VecModel::from(items)),
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            };

            chapters.push(ChapterFold { title: CHAPTER_TITLES[arc][chapter].into(), slot: slot as i32, open, sets: ModelRc::new(VecModel::from(sets)), empty: groups.is_empty() });
        }
    }

    let grades = catalog.grades.iter().map(|grade| SharedString::from(grade.as_str())).collect();

    (arcs, chapters, grades)
}

fn slot(spot: nav::Page) -> Option<i32> {
    match spot {
        nav::Page::Sandbox => Some(1),
        nav::Page::Cats => Some(2),
        nav::Page::Enemies => Some(3),
        nav::Page::Stages => Some(4),
        nav::Page::Mods => Some(5),
        nav::Page::Files => Some(6),
        nav::Page::Import => Some(7),
        nav::Page::Utilities => Some(8),
        nav::Page::Home | nav::Page::Seedtrack | nav::Page::Studio | nav::Page::Prototype | nav::Page::Mining | nav::Page::Manual | nav::Page::Settings => None,
    }
}

fn tabs() -> Vec<SettingsTab> {
    [("General", GENERAL_TAB)]
        .into_iter()
        .chain(nav::pages(slot).into_iter().map(|entry| (entry.title, entry.page)))
        .chain([("Animation", ANIMATION_TAB), ("About", ABOUT_TAB)])
        .map(|(title, slot)| SettingsTab { title: title.into(), slot })
        .collect()
}

pub fn wire(window: &AppWindow, context: &Rc<Context>) -> Shared {
    let state: Shared = Rc::new(RefCell::new(State::new(context)));
    let settings = window.global::<Settings>();

    settings.set_fullscreen(context.state.fullscreen());

    settings.set_licenses(LICENSES.into());
    settings.set_about(ABOUT.into());
    settings.set_tabs(ModelRc::new(VecModel::from(tabs())));
    settings.set_can_open_files(platform::OPEN_FOLDER);
    settings.set_forms(ModelRc::new(VecModel::from((0..cat_files::FORM_COUNT).map(|form| SharedString::from(cat_files::form_name(form))).collect::<Vec<_>>())));

    let on = |state: &Shared, context: &Rc<Context>, window: &AppWindow| (Rc::clone(state), Rc::clone(context), window.as_weak());

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_tab_set(move |index| {
        held.borrow_mut().tab = index.max(0) as usize;
        ctx.memory.update(|memory| memory.settings_tab = index.clamp(0, 10) as u8);

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_source_mode_set(move |index| {
        ctx.state.apply(|settings| settings.files.source_mode = if index == 0 { UpdateMode::Prompt } else { UpdateMode::Ignore });

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_toggle_fullscreen(move |value| {
        ctx.state.set_fullscreen(value);

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_toggle_logging(move |value| {
        ctx.state.apply(|settings| settings.general.enable_logging = value);

        if let Some(ui) = weak.upgrade() {
            if value != logging::running() {
                ctx.toast_detail(&ui, RESTART_REQUIRED, LOGGING_DETAIL, true);
            }

            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_download_logs(move || {
        if let Some(ui) = weak.upgrade() {
            download_logs(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_lang_move(move |from, to| {
        let (held, ctx, weak) = (held.clone(), ctx.clone(), weak.clone());

        Timer::single_shot(Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Settings>().set_lang_drag(-1);
                ui.window().dispatch_event(WindowEvent::PointerExited);
                reorder(&ui, &held, &ctx, from.max(0) as usize, to.max(0) as usize);
            }
        });
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_lang_default(move || {
        let restored = lang::default_priority();
        let changed = ctx.state.settings().general.language_priority != restored;

        if changed {
            ctx.state.apply(|settings| settings.general.language_priority = restored);

            if let Some(ui) = weak.upgrade() {
                relanguage(&ui, &ctx);
                refresh(&ui, &held, &ctx);
            }
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_arc_edited(move |arc, value| {
        let Some(ui) = weak.upgrade() else {
            return;
        };

        if typable(&value) {
            ctx.state.apply(|settings| settings.general.treasures.set_arc(arc.max(0) as usize, value.to_string()));
            ctx.retreasure(&ui);
        }

        refresh(&ui, &held, &ctx);
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_fold(move |slot| {
        {
            let mut state = held.borrow_mut();
            let slot = slot.max(0) as usize;

            if !state.folds.remove(&slot) {
                state.folds.insert(slot);
            }
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_grade(move |slot, stage, level| {
        ctx.state.apply(|settings| settings.general.treasures.set_level(slot.max(0) as usize, stage.max(0) as usize, level));

        if let Some(ui) = weak.upgrade() {
            ctx.retreasure(&ui);
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_toggle_enforce(move |value| {
        ctx.state.apply(|settings| settings.game_data.enforce_key_validation = value);

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_open_keys(move || {
        {
            let mut state = held.borrow_mut();

            state.keys = UserKeys::load();
            state.validation = None;
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
            ui.global::<Settings>().set_keys_open(true);
            ui.global::<Shell>().invoke_summon(DialogKind::Keys);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_key_changed(move |slot, value| {
        {
            let mut state = held.borrow_mut();

            state.region_mut(slot.max(0) as usize).key = sanitize(&value);
            state.validation = None;
            state.keys.save();
        }

        if let Some(ui) = weak.upgrade() {
            ctx.rekey(&ui);
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_iv_changed(move |slot, value| {
        {
            let mut state = held.borrow_mut();

            state.region_mut(slot.max(0) as usize).iv = sanitize(&value);
            state.validation = None;
            state.keys.save();
        }

        if let Some(ui) = weak.upgrade() {
            ctx.rekey(&ui);
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_keys_load(move || {
        if let Some(ui) = weak.upgrade() {
            let landing = Rc::clone(&held);

            ui.global::<Settings>().set_keys_open(false);
            picker::open(
                &ui,
                &ctx,
                "Select a Keys File",
                &["json"],
                Box::new(move |ui, ctx, path| {
                    let success = std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|data| serde_json::from_str::<UserKeys>(&data).ok())
                        .map(|mut parsed| {
                            for region in [&mut parsed.ja, &mut parsed.en, &mut parsed.tw, &mut parsed.ko] {
                                region.key = sanitize(&region.key);
                                region.iv = sanitize(&region.iv);
                            }

                            let mut state = landing.borrow_mut();

                            state.keys = parsed;
                            state.validation = None;
                            state.keys.save();
                        })
                        .is_some();

                    ctx.rekey(ui);
                    landing.borrow_mut().keys_load = Some(success);
                    later(&landing, ui, ctx, FEEDBACK_MS, |state| state.keys_load = None);
                    ui.global::<Settings>().set_keys_open(true);
                    refresh(ui, &landing, ctx);
                }),
            );
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_keys_export(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let export_dir = Path::new("exports");
        let _ = std::fs::create_dir_all(export_dir);
        let success = serde_json::to_string_pretty(&held.borrow().keys).ok().is_some_and(|json| std::fs::write(export_dir.join("keys.json"), json).is_ok());

        if success {
            delivery::announce(&ui, &ctx);
        }

        held.borrow_mut().keys_export = Some(success);
        later(&held, &ui, &ctx, FEEDBACK_MS, |state| state.keys_export = None);
        refresh(&ui, &held, &ctx);
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_keys_validate(move || {
        {
            let mut state = held.borrow_mut();

            state.validation = Some(state.keys.validate());
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_keys_delete(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let armed = held.borrow().keys_confirm;

        if armed {
            let mut state = held.borrow_mut();

            state.keys = UserKeys::default();
            state.validation = None;
            state.keys.save();
            state.keys_confirm = false;
        } else {
            held.borrow_mut().keys_confirm = true;
            later(&held, &ui, &ctx, CONFIRM_MS, |state| state.keys_confirm = false);
        }

        ctx.rekey(&ui);
        refresh(&ui, &held, &ctx);
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_open_cloud(move || {
        {
            let mut state = held.borrow_mut();

            state.cloud = CloudIdentity::load();
            state.cloud_validation = None;
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
            ui.global::<Settings>().set_cloud_open(true);
            ui.global::<Shell>().invoke_summon(DialogKind::Cloud);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_cloud_key_pair_changed(move |value| {
        {
            let mut state = held.borrow_mut();

            state.cloud.key_pair_id = value.into();
            state.cloud_validation = None;
            state.cloud.save();
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_cloud_server_changed(move |value| {
        {
            let mut state = held.borrow_mut();

            state.cloud.server_url = value.into();
            state.cloud_validation = None;
            state.cloud.save();
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_cloud_key_changed(move |value| {
        {
            let mut state = held.borrow_mut();

            state.cloud.private_key = value.into();
            state.cloud_validation = None;
            state.cloud.save();
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_cloud_load(move || {
        if let Some(ui) = weak.upgrade() {
            let landing = Rc::clone(&held);

            ui.global::<Settings>().set_cloud_open(false);
            picker::open(
                &ui,
                &ctx,
                "Select a Cloud File",
                &["json"],
                Box::new(move |ui, ctx, path| {
                    let loaded = std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|data| serde_json::from_str::<CloudIdentity>(&data).ok())
                        .filter(|parsed| *parsed != CloudIdentity::default());
                    let success = loaded.is_some();

                    if let Some(parsed) = loaded {
                        let mut state = landing.borrow_mut();

                        state.cloud = parsed;
                        state.cloud_validation = None;
                        state.cloud.save();
                    }

                    landing.borrow_mut().cloud_load = Some(success);
                    later(&landing, ui, ctx, FEEDBACK_MS, |state| state.cloud_load = None);
                    ui.global::<Settings>().set_cloud_open(true);
                    refresh(ui, &landing, ctx);
                }),
            );
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_cloud_export(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let export_dir = Path::new("exports");
        let _ = std::fs::create_dir_all(export_dir);
        let success = serde_json::to_string_pretty(&held.borrow().cloud).ok().is_some_and(|json| std::fs::write(export_dir.join("cloud.json"), json).is_ok());

        if success {
            delivery::announce(&ui, &ctx);
        }

        held.borrow_mut().cloud_export = Some(success);
        later(&held, &ui, &ctx, FEEDBACK_MS, |state| state.cloud_export = None);
        refresh(&ui, &held, &ctx);
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_cloud_validate(move || {
        {
            let mut state = held.borrow_mut();

            state.cloud_validation = Some(state.cloud.validate());
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_cloud_delete(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let armed = held.borrow().cloud_confirm;

        if armed {
            let mut state = held.borrow_mut();

            state.cloud = CloudIdentity::default();
            state.cloud_validation = None;
            state.cloud.save();
            state.cloud_confirm = false;
        } else {
            held.borrow_mut().cloud_confirm = true;
            later(&held, &ui, &ctx, CONFIRM_MS, |state| state.cloud_confirm = false);
        }

        refresh(&ui, &held, &ctx);
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_banner_form_set(move |index| {
        let scanned = scanned_with(&ctx);

        ctx.state.apply(|settings| settings.cat_data.preferred_banner_form = index.max(0) as usize);

        if let Some(ui) = weak.upgrade() {
            rescan_if_moved(&ui, &ctx, &scanned);
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_toggle_unlock_game(move |value| {
        let reason = ctx.barred().filter(|_| value);

        ctx.state.apply(|settings| settings.files.unlock_game_mount = value && reason.is_none());

        if let Some(ui) = weak.upgrade() {
            if reason.is_some() {
                ctx.refuse(&ui);
            }

            refresh(&ui, &held, &ctx);
        }
    });

    macro_rules! toggle {
        ($callback:ident, $field:expr) => {{
            let (held, ctx, weak) = on(&state, context, window);

            settings.$callback(move |value| {
                let scanned = scanned_with(&ctx);

                ctx.state.apply(|settings| $field(settings, value));

                if let Some(ui) = weak.upgrade() {
                    rescan_if_moved(&ui, &ctx, &scanned);
                    refresh(&ui, &held, &ctx);
                }
            });
        }};
    }

    toggle!(on_toggle_invalid_cats, |settings: &mut foundry::domains::settings::Settings, value| settings.cat_data.show_invalid_cats = value);
    toggle!(on_toggle_expand_spirit, |settings: &mut foundry::domains::settings::Settings, value| settings.cat_data.expand_spirit_details = value);
    toggle!(on_toggle_auto_level, |settings: &mut foundry::domains::settings::Settings, value| settings.cat_data.auto_level_calculations = value);
    toggle!(on_toggle_bump_ultra, |settings: &mut foundry::domains::settings::Settings, value| settings.cat_data.bump_ultra_60 = value);
    toggle!(on_toggle_invalid_enemies, |settings: &mut foundry::domains::settings::Settings, value| settings.enemy_data.show_invalid_enemies = value);
    toggle!(on_toggle_invalid_stages, |settings: &mut foundry::domains::settings::Settings, value| settings.stages.show_invalid_stages = value);
    toggle!(on_toggle_force_names, |settings: &mut foundry::domains::settings::Settings, value| settings.mods.force_name_fallbacks = value);
    toggle!(on_toggle_ignore_modified, |settings: &mut foundry::domains::settings::Settings, value| settings.game_data.ignore_modified_app = value);
    toggle!(on_toggle_auto_camera, |settings: &mut foundry::domains::settings::Settings, value| settings.animation.auto_set_camera_region = value);

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_default_level_edited(move |value| {
        held.borrow_mut().default_level = value.to_string();

        if let Some(parsed) = overridden(&value, CatDataSettings::default().default_level) {
            ctx.state.apply(|settings| settings.cat_data.default_level = parsed);
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_editor_mode_set(move |index| {
        ctx.state.apply(|settings| settings.files.editor_mode = if index == 1 { EditorMode::Raw } else { EditorMode::Resolved });

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_utf8_mode_set(move |index| {
        ctx.state.apply(|settings| settings.files.utf8_mode = if index == 1 { Utf8Mode::Virtual } else { Utf8Mode::Fill });

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_structure_set(move |index| {
        ctx.state.apply(|settings| settings.game_data.import_structure = if index == 1 { ImportStructure::Flat } else { ImportStructure::Bcc });

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_frame_count_set(move |index| {
        ctx.state.apply(|settings| settings.utilities.frame_count = if index == 1 { FrameCount::Continuous } else { FrameCount::Automatic });

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_showcase_edited(move |which, value| {
        if let Some(slot) = held.borrow_mut().showcase.get_mut(which.clamp(0, 2) as usize) {
            *slot = value.to_string();
        }

        let fallback = AnimSettings::default();
        let default = match which {
            0 => fallback.default_showcase_walk,
            1 => fallback.default_showcase_idle,
            _ => fallback.default_showcase_kb,
        };

        if let Some(parsed) = overridden(&value, default) {
            ctx.state.apply(|settings| match which {
                0 => settings.animation.default_showcase_walk = parsed,
                1 => settings.animation.default_showcase_idle = parsed,
                _ => settings.animation.default_showcase_kb = parsed,
            });
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_combat_edited(move |which, value| {
        let typed = if which == 2 { signed(&value) } else { digits(&value) };
        let fallback = AnimSettings::default();
        let default = match which {
            0 => fallback.combat_hit_fade,
            1 => fallback.combat_height,
            2 => fallback.combat_offset,
            _ => fallback.combat_opacity,
        };

        if let Some(parsed) = overridden(&typed, default) {
            ctx.state.apply(|settings| match which {
                0 => settings.animation.combat_hit_fade = parsed,
                1 => settings.animation.combat_height = parsed.max(COMBAT_HEIGHT_FLOOR),
                2 => settings.animation.combat_offset = parsed,
                _ => settings.animation.combat_opacity = parsed.min(COMBAT_OPACITY_CEILING),
            });
        }

        if let Some(slot) = held.borrow_mut().combat.get_mut(which.clamp(0, 3) as usize) {
            *slot = typed;
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_combat_positions_set(move |index| {
        let picked = HitPositions::ALL.get(index.max(0) as usize).copied().unwrap_or_default();

        ctx.state.apply(|settings| settings.animation.combat_hit_positions = picked);

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_combat_layer_set(move |index, shown| {
        if let Some(layer) = CombatLayer::ALL.get(index.max(0) as usize).copied() {
            ctx.state.apply(|settings| settings.animation.set_combat_layer(layer, shown));
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_open_exceptions(move || {
        held.borrow_mut().rules = ExceptionList::load_or_default().rules;

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
            ui.global::<Settings>().set_exceptions_open(true);
            ui.global::<Shell>().invoke_summon(DialogKind::Exceptions);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_rule_add(move || {
        {
            let mut state = held.borrow_mut();

            state.rules.push(ExceptionRule::default());
            state.save_rules();
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_rule_remove(move |index| {
        {
            let mut state = held.borrow_mut();
            let index = index.max(0) as usize;

            if index < state.rules.len() {
                state.rules.remove(index);
                state.save_rules();
            }
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, _, _) = on(&state, context, window);
    settings.on_rule_pattern(move |index, value| {
        let mut state = held.borrow_mut();

        if let Some(rule) = state.rules.get_mut(index.max(0) as usize) {
            rule.pattern = value.to_string();
        }

        state.save_rules();
    });

    let (held, _, _) = on(&state, context, window);
    settings.on_rule_extension(move |index, value| {
        let mut state = held.borrow_mut();

        if let Some(rule) = state.rules.get_mut(index.max(0) as usize) {
            rule.extension = value.to_string();
        }

        state.save_rules();
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_rule_handling(move |index, handling| {
        {
            let mut state = held.borrow_mut();

            if let Some(rule) = state.rules.get_mut(index.max(0) as usize) {
                rule.handling = match handling {
                    1 => RuleHandling::Only,
                    2 => RuleHandling::Ignore,
                    _ => RuleHandling::Include,
                };
            }

            state.save_rules();
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_open_rule_languages(move |index| {
        held.borrow_mut().languages_for = Some(index.max(0) as usize);

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
            ui.global::<Settings>().set_languages_open(true);
            ui.global::<Shell>().invoke_summon(DialogKind::Languages);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_rule_language_toggled(move |index, enabled| {
        {
            let mut state = held.borrow_mut();
            let Some(rule_index) = state.languages_for else {
                return;
            };
            let Some((code, _)) = APP_LANGUAGES.get(index.max(0) as usize) else {
                return;
            };

            if let Some(rule) = state.rules.get_mut(rule_index) {
                rule.languages.insert((*code).to_owned(), enabled);
            }

            state.save_rules();
        }

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_rules_load(move || {
        if let Some(ui) = weak.upgrade() {
            let landing = Rc::clone(&held);

            ui.global::<Settings>().set_exceptions_open(false);
            picker::open(
                &ui,
                &ctx,
                "Select an Exceptions File",
                &["json"],
                Box::new(move |ui, ctx, path| {
                    let success = ExceptionList::load_from_file(&path)
                        .map(|list| {
                            let mut state = landing.borrow_mut();

                            state.rules = list.rules;
                            state.save_rules();
                        })
                        .is_ok();

                    landing.borrow_mut().rules_load = Some(success);
                    later(&landing, ui, ctx, FEEDBACK_MS, |state| state.rules_load = None);
                    ui.global::<Settings>().set_exceptions_open(true);
                    refresh(ui, &landing, ctx);
                }),
            );
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_rules_export(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let export_dir = Path::new("exports");
        let _ = std::fs::create_dir_all(export_dir);
        let mut list = ExceptionList { rules: held.borrow().rules.clone(), ..Default::default() };
        let success = list.save_to_file(&export_dir.join("exceptions.json")).is_ok();

        if success {
            delivery::announce(&ui, &ctx);
        }

        held.borrow_mut().rules_export = Some(success);
        later(&held, &ui, &ctx, FEEDBACK_MS, |state| state.rules_export = None);
        refresh(&ui, &held, &ctx);
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_rules_reset(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let armed = held.borrow().rules_confirm;

        if armed {
            let mut state = held.borrow_mut();

            state.rules = ExceptionList::default().rules;
            state.save_rules();
            state.rules_confirm = false;
        } else {
            held.borrow_mut().rules_confirm = true;
            later(&held, &ui, &ctx, CONFIRM_MS, |state| state.rules_confirm = false);
        }

        refresh(&ui, &held, &ctx);
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_delete_game(move || {
        if let Some(ui) = weak.upgrade() {
            delete_game(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_open_files(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let opened = std::env::current_dir().map_err(|err| err.to_string()).and_then(|root| platform::open_folder(&root));

        if let Err(reason) = opened {
            warn!("The files folder could not be opened: {reason}");
            held.borrow_mut().open_failed = true;
            later(&held, &ui, &ctx, FEEDBACK_MS, |state| state.open_failed = false);
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_replay_source_set(move |index| {
        ctx.state.apply(|settings| settings.sandbox.replay_source = ReplaySource::ALL.get(index.max(0) as usize).copied().unwrap_or_default());

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_saved_bcv_name_set(move |index| {
        ctx.state.apply(|settings| settings.sandbox.saved_bcv_name = SavedBcvName::ALL.get(index.max(0) as usize).copied().unwrap_or_default());

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_toggle_auto_save_bcv(move |value| {
        ctx.state.apply(|settings| settings.sandbox.auto_save_bcv = value);

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_sandbox_banner_form_set(move |index| {
        ctx.state.apply(|settings| settings.sandbox.banner_form = index.clamp(0, 3) as usize);

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (_, ctx, weak) = on(&state, context, window);
    settings.on_reset_agreement(move || {
        if let Some(pages) = ctx.pages() {
            sandbox::reset_agreement(&pages.sandbox);
        }

        if let Some(ui) = weak.upgrade() {
            notices(&ui, &ctx);
        }
    });

    let (_, ctx, weak) = on(&state, context, window);
    settings.on_reset_purpose(move || {
        if let Some(pages) = ctx.pages() {
            sandbox::reset_purpose(&pages.sandbox);
        }

        if let Some(ui) = weak.upgrade() {
            notices(&ui, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_toggle_disable_replays(move |value| {
        ctx.state.apply(|settings| settings.sandbox.disable_replays = value);

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_exports_set(move |index| {
        ctx.state.set_exports(if index == 1 { Exports::Ask } else { Exports::AppFolder });

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_orientation_set(move |index| {
        let orientation = match index {
            1 => Orientation::Portrait,
            2 => Orientation::Landscape,
            _ => Orientation::Automatic,
        };

        ctx.state.set_orientation(orientation);
        platform::set_orientation(orientation);

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    refresh(window, &state, context);

    source::wire(window, context);
    backups::wire(window, context);

    state
}

fn reorder(ui: &AppWindow, state: &Shared, context: &Rc<Context>, from: usize, to: usize) {
    let mut changed = false;

    context.state.apply(|settings| {
        let priority = &mut settings.general.language_priority;

        if from != to && from < priority.len() && to < priority.len() {
            let code = priority.remove(from);
            priority.insert(to, code);
            changed = true;
        }
    });

    if changed {
        relanguage(ui, context);
    }

    refresh(ui, state, context);
}

fn relanguage(ui: &AppWindow, context: &Rc<Context>) {
    let config = context.state.settings().scanner_config(context.engine.mounted());

    info!("Language priority changed, the file index is rebuilt");
    context.engine.rebuild(ui, config);
}

fn delete_game(ui: &AppWindow, state: &Shared, context: &Rc<Context>) {
    if !state.borrow().confirm_game {
        state.borrow_mut().confirm_game = true;
        later(state, ui, context, CONFIRM_MS, |held| held.confirm_game = false);
        refresh(ui, state, context);
        return;
    }

    let path = PathBuf::from(architecture::GAME);

    {
        let mut held = state.borrow_mut();

        held.confirm_game = false;
        held.game = Phase::Deleting;
    }

    refresh(ui, state, context);
    debug!(path = %path.display(), "Deleting a folder");

    let landing = Rc::clone(state);
    let ctx = Rc::clone(context);

    bridge::offload(
        ui,
        "disk_delete",
        move || {
            if let Err(err) = std::fs::remove_dir_all(&path) {
                error!(path = %path.display(), "Failed to delete folder: {err}");
                return false;
            }

            import::forget_imports();

            true
        },
        move |ui, _| {
            landing.borrow_mut().game = Phase::Done;
            ctx.state.apply(|settings| settings.files.source_stamp = None);
            ctx.images.forget_all();

            let config = ctx.state.settings().scanner_config(ctx.engine.mounted());

            ctx.engine.rebuild(ui, config);
            later(&landing, ui, &ctx, FEEDBACK_MS, |held| held.game = Phase::Idle);
            refresh(ui, &landing, &ctx);
        },
    );
}

fn download_logs(ui: &AppWindow, state: &Shared, context: &Rc<Context>) {
    let (held, ctx) = (Rc::clone(state), Rc::clone(context));

    bridge::offload(
        ui,
        "logs",
        || logs::gather(std::env::consts::OS, &[logging::file()]).map(|text| delivery::stage(logs::FILE, &text)),
        move |ui, staged| match staged {
            Some(Ok(path)) => {
                let landing = Rc::clone(&ctx);

                delivery::hand(ui, &ctx, path, move |ui| logs_ended(ui, &held, &landing, Outcome::Saved));
            }
            Some(Err(reason)) => {
                error!("The logs could not be written: {reason}");
                logs_ended(ui, &held, &ctx, Outcome::Failed);
            }
            None => logs_ended(ui, &held, &ctx, if logging::running() { Outcome::Failed } else { Outcome::Off }),
        },
    );
}

fn logs_ended(ui: &AppWindow, state: &Shared, context: &Rc<Context>, outcome: Outcome) {
    state.borrow_mut().logs = Some(outcome);
    later(state, ui, context, FEEDBACK_MS, |state| state.logs = None);
    refresh(ui, state, context);
}

fn feedback(face: Option<bool>, idle: &str, done: &str) -> (SharedString, Tone) {
    match face {
        Some(true) => (done.into(), Tone::StatusSuccess),
        Some(false) => ("Failed!".into(), Tone::StatusDanger),
        None => (idle.into(), Tone::Primary),
    }
}

pub fn invalidate(ui: &AppWindow, state: &Shared, context: &Rc<Context>) {
    refresh(ui, state, context);
}

fn scanned_with(context: &Rc<Context>) -> ScannerConfig {
    context.state.settings().scanner_config(context.engine.mounted())
}

fn rescan_if_moved(ui: &AppWindow, context: &Rc<Context>, scanned: &ScannerConfig) {
    if scanned_with(context) == *scanned {
        return;
    }

    info!("A scanner setting changed, every list scans again");
    context.catalogs.reset(ui);
}

pub fn notices(ui: &AppWindow, context: &Rc<Context>) {
    let Some(pages) = context.pages() else {
        return;
    };
    let (agreement, purpose) = sandbox::notices(&pages.sandbox);
    let settings = ui.global::<Settings>();

    settings.set_agreement_dismissed(agreement);
    settings.set_purpose_dismissed(purpose);
}

fn refresh(ui: &AppWindow, state: &Shared, context: &Rc<Context>) {
    notices(ui, context);

    let settings = ui.global::<Settings>();
    let held = state.borrow();
    let core = context.state.settings();

    settings.set_tab(held.tab as i32);
    settings.set_logging(core.general.enable_logging);
    settings.set_logs_label(logs::label(held.logs).into());
    settings.set_logs_tone(match held.logs {
        None => Tone::Primary,
        Some(Outcome::Saved) => Tone::StatusSuccess,
        Some(Outcome::Off | Outcome::Failed) => Tone::StatusDanger,
    });
    settings.set_fullscreen(context.state.fullscreen());

    let none_index = core.general.language_priority.iter().position(|code| code == "--");
    let languages: Vec<LangRow> = core
        .general
        .language_priority
        .iter()
        .enumerate()
        .map(|(index, code)| LangRow { label: lang::get_label_for_code(code).into(), weak: none_index.is_some_and(|none| index > none), none: Some(index) == none_index })
        .collect();

    settings.set_languages(ModelRc::new(VecModel::from(languages)));

    if let Some(globals) = context.globals() {
        let (arcs, chapters, grades) = treasure_models(&core.general.treasures, &globals.catalog, &held.folds);

        settings.set_arcs(ModelRc::new(VecModel::from(arcs)));
        settings.set_chapters(ModelRc::new(VecModel::from(chapters)));
        settings.set_grades(ModelRc::new(VecModel::from(grades)));
    }

    settings.set_enforce_keys(core.game_data.enforce_key_validation);

    let validation = held.validation.unwrap_or([(true, true); 4]);
    let regions = [&held.keys.ja, &held.keys.en, &held.keys.tw, &held.keys.ko];
    let keys: Vec<KeyRow> = regions
        .iter()
        .enumerate()
        .map(|(index, region)| KeyRow { region: REGION_LABELS[index].into(), key: region.key.as_str().into(), iv: region.iv.as_str().into(), key_valid: validation[index].0, iv_valid: validation[index].1 })
        .collect();
    let (load_label, load_tone) = feedback(held.keys_load, "Load Keys", "Loaded!");
    let (export_label, export_tone) = feedback(held.keys_export, "Export Keys", "Exported!");

    settings.set_keys(ModelRc::new(VecModel::from(keys)));
    settings.set_keys_validated(held.validation.is_some());
    settings.set_keys_load_label(load_label);
    settings.set_keys_load_tone(load_tone);
    settings.set_keys_export_label(export_label);
    settings.set_keys_export_tone(export_tone);
    settings.set_keys_delete_label(if held.keys_confirm { "Continue?".into() } else { "Delete Keys".into() });

    let (cloud_label, cloud_tone) = feedback(held.cloud_load, "Load Cloud", "Loaded!");
    let (cloud_export_label, cloud_export_tone) = feedback(held.cloud_export, "Export Cloud", "Exported!");
    let [key_pair_valid, key_valid, server_valid] = held.cloud_validation.unwrap_or([true; 3]);

    settings.set_cloud_validated(held.cloud_validation.is_some());
    settings.set_cloud_key_pair_valid(key_pair_valid);
    settings.set_cloud_key_valid(key_valid);
    settings.set_cloud_server_valid(server_valid);
    settings.set_cloud_export_label(cloud_export_label);
    settings.set_cloud_export_tone(cloud_export_tone);

    settings.set_cloud_key_pair(held.cloud.key_pair_id.as_str().into());
    settings.set_cloud_server(held.cloud.server_url.as_str().into());
    settings.set_cloud_key(held.cloud.private_key.as_str().into());
    settings.set_cloud_load_label(cloud_label);
    settings.set_cloud_load_tone(cloud_tone);
    settings.set_cloud_delete_label(if held.cloud_confirm { "Continue?".into() } else { "Delete Cloud".into() });

    settings.set_banner_form(core.cat_data.preferred_banner_form as i32);
    settings.set_invalid_cats(core.cat_data.show_invalid_cats);
    settings.set_expand_spirit(core.cat_data.expand_spirit_details);
    settings.set_default_level(held.default_level.as_str().into());
    settings.set_auto_level(core.cat_data.auto_level_calculations);
    settings.set_bump_ultra(core.cat_data.bump_ultra_60);
    settings.set_invalid_enemies(core.enemy_data.show_invalid_enemies);
    settings.set_invalid_stages(core.stages.show_invalid_stages);
    settings.set_force_names(core.mods.force_name_fallbacks);
    settings.set_unlock_game(core.files.unlock_game_mount);
    settings.set_utf8_mode(if core.files.utf8_mode == Utf8Mode::Virtual { 1 } else { 0 });
    settings.set_editor_mode(if core.files.editor_mode == EditorMode::Raw { 1 } else { 0 });
    settings.set_source_mode(if core.files.source_mode == UpdateMode::Prompt { 0 } else { 1 });
    settings.set_import_structure(if core.game_data.import_structure == ImportStructure::Flat { 1 } else { 0 });
    settings.set_ignore_modified(core.game_data.ignore_modified_app);
    settings.set_frame_count(if core.utilities.frame_count == FrameCount::Continuous { 1 } else { 0 });
    settings.set_auto_camera(core.animation.auto_set_camera_region);
    settings.set_showcase_walk(held.showcase[0].as_str().into());
    settings.set_showcase_idle(held.showcase[1].as_str().into());
    settings.set_showcase_kb(held.showcase[2].as_str().into());

    let fallback = AnimSettings::default();
    let hints = |values: &[i32]| ModelRc::new(VecModel::from(values.iter().map(|value| SharedString::from(value.to_string())).collect::<Vec<_>>()));

    settings.set_default_level_hint(CatDataSettings::default().default_level.to_string().into());
    settings.set_showcase_hints(hints(&[fallback.default_showcase_walk, fallback.default_showcase_idle, fallback.default_showcase_kb]));
    settings.set_combat_hints(hints(&[fallback.combat_hit_fade, fallback.combat_height, fallback.combat_offset, fallback.combat_opacity]));
    settings.set_combat_fade(held.combat[0].as_str().into());
    settings.set_combat_height(held.combat[1].as_str().into());
    settings.set_combat_offset(held.combat[2].as_str().into());
    settings.set_combat_opacity(held.combat[3].as_str().into());
    settings.set_combat_positions(HitPositions::ALL.iter().position(|held| *held == core.animation.combat_hit_positions).unwrap_or(0) as i32);
    settings.set_combat_layers(ModelRc::new(VecModel::from(
        CombatLayer::ALL.iter().map(|layer| LangToggle { code: layer.label().into(), enabled: core.animation.combat_layer(*layer) }).collect::<Vec<_>>(),
    )));

    let rules: Vec<RuleRow> = held
        .rules
        .iter()
        .map(|rule| RuleRow {
            pattern: rule.pattern.as_str().into(),
            extension: rule.extension.as_str().into(),
            handling: match rule.handling {
                RuleHandling::Include => 0,
                RuleHandling::Only => 1,
                RuleHandling::Ignore => 2,
            },
            languages: format!("Languages ({})", rule.languages.values().filter(|enabled| **enabled).count()).into(),
        })
        .collect();
    let (rules_load_label, rules_load_tone) = feedback(held.rules_load, "Load List", "Imported!");
    let (rules_export_label, rules_export_tone) = feedback(held.rules_export, "Export List", "Exported!");
    let toggles: Vec<LangToggle> = held
        .languages_for
        .and_then(|index| held.rules.get(index))
        .map(|rule| APP_LANGUAGES.iter().map(|(code, _)| LangToggle { code: code.to_uppercase().into(), enabled: rule.languages.get(*code).copied().unwrap_or(false) }).collect())
        .unwrap_or_default();

    settings.set_rules(ModelRc::new(VecModel::from(rules)));
    settings.set_rules_load_label(rules_load_label);
    settings.set_rules_load_tone(rules_load_tone);
    settings.set_rules_export_label(rules_export_label);
    settings.set_rules_export_tone(rules_export_tone);
    settings.set_rules_reset_label(if held.rules_confirm { "Continue?".into() } else { "Set to Default".into() });
    settings.set_rule_languages(ModelRc::new(VecModel::from(toggles)));

    let game_exists = architecture::game_present();
    let (game_label, game_tone, game_enabled) = match held.game {
        Phase::Deleting => ("Deleting \"game\"...".to_owned(), Tone::StatusWarning, false),
        Phase::Done => ("Deleted \"game\"!".to_owned(), Tone::StatusSuccess, false),
        Phase::Idle if game_exists => (if held.confirm_game { "Continue?".to_owned() } else { "Delete \"game\"".to_owned() }, Tone::Danger, true),
        Phase::Idle => ("No \"game\"".to_owned(), Tone::Neutral, false),
    };
    let (open_files_label, open_files_tone) = feedback(held.open_failed.then_some(false), OPEN_FILES_LABEL, OPEN_FILES_LABEL);

    settings.set_game_label(game_label.into());
    settings.set_game_tone(game_tone);
    settings.set_game_enabled(game_enabled);
    settings.set_open_files_label(open_files_label);
    settings.set_open_files_tone(open_files_tone);
    settings.set_orientation(match context.state.orientation() {
        Orientation::Automatic => 0,
        Orientation::Portrait => 1,
        Orientation::Landscape => 2,
    });
    settings.set_exports(if context.state.exports() == Exports::Ask { 1 } else { 0 });
    settings.set_replay_source(ReplaySource::ALL.iter().position(|source| *source == core.sandbox.replay_source).map_or(0, |index| index as i32));
    settings.set_sandbox_banner_form(core.sandbox.banner_form.min(3) as i32);
    settings.set_disable_replays(core.sandbox.disable_replays);
    settings.set_auto_save_bcv(core.sandbox.auto_save_bcv);
    settings.set_saved_bcv_name(SavedBcvName::ALL.iter().position(|naming| *naming == core.sandbox.saved_bcv_name).unwrap_or(0) as i32);
}
