mod arena;
mod combos;
mod config;
mod jailbreak;
mod lineup;
mod orbs;
mod replay;
mod state;
mod warm;

use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;

use codex::chapter::Category;
use emulator::runtime::{CASTLE_PART, CatGod as EngineGod, Setup, SetupUnit, StageEntry, StageVariant, TechLevel, TutorialFlags, offers_cat_god, usable_items};
use foundry::common::game::ids::IdWidths;
use foundry::domains::cat::scanner::{self as cat_scanner, CatEntry};
use foundry::domains::enemy::scanner as enemy_scanner;
use foundry::domains::sandbox::jailbreak::Board;
use foundry::domains::sandbox::altar::Altars;
use foundry::domains::sandbox::base::Parts;
use foundry::domains::sandbox::config::{self as sandbox_config, CatGod, Gimmicks};
use foundry::domains::sandbox::purpose::{self, Reason};
use foundry::domains::sandbox::rules::Rules;
use foundry::domains::sandbox::snag;
use foundry::domains::sandbox::{TECHS, TERMS, scored};
use foundry::domains::stage::lottery::Lottery;
use foundry::domains::stage::scanner::StageBundle;
use foundry::systems::combat::Bodies;
use foundry::domains::stage::{GlobalMapId, GlobalStageId, StageRegistry, navigate};

use crate::app::Route;
use crate::domains::stage;
use crate::platform::Platform;
use crate::platform::battle::{BattleCommand, Launch, OptionsWire, ReelWire, ShelfCommand};
use crate::systems::catalog::{self, Load};
use crate::systems::context::{self, Shared};
use crate::systems::library::Library;
use crate::theme;
use crate::widget::{HALTED, Halted, LOADING, Popup, Status, popup::Summons};

pub(crate) use state::{SandboxState, apply, provide, state};

use self::arena::Battle;
use self::jailbreak::Held;
use self::state::{Device, Tab, Volume};

const ACKNOWLEDGE_WIDTH: f32 = 560.0;
const FAULT_WIDTH: f32 = 460.0;
const PURPOSE_WIDTH: f32 = 520.0;
const SNAG_WIDTH: f32 = 520.0;
const SNAG_SAVED_WIDTH: f32 = 380.0;
const WEB: &str = "web";
const SECOND_MS: u32 = 1000;
const VERSION_WIDTH: f32 = 460.0;
const OUTBREAK_TAG: &str = "Outbreak";
const INVASION_TAG: &str = "Invasion";
const REPLAY_TERMINATED: &str = "Replay Terminated!";
const DIAGNOSTICS_WIDTH: f32 = 520.0;
const TABS: [(Tab, &str); 4] = [(Tab::Lineup, "Lineup"), (Tab::Stage, "Stage"), (Tab::Config, "Config"), (Tab::Replay, "Replay")];

fn agreement() -> String {
    TERMS.agreement()
}

#[derive(Clone)]
pub(crate) struct Cats(pub(crate) Rc<Vec<CatEntry>>);

impl PartialEq for Cats {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone)]
pub(crate) struct Staged(pub(crate) Rc<StageBundle>);

impl PartialEq for Staged {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct Ruled(pub(crate) Rc<Rules>);

#[derive(Clone, PartialEq)]
struct Staging {
    entry: Option<StageEntry>,
    usable: [bool; 6],
    rules: Rc<Rules>,
    altar: Option<u32>,
    gimmicks: Gimmicks,
    jail: Option<(i32, i32)>,
    stage: i32,
}

pub(crate) struct Picked {
    pub(crate) stage: GlobalStageId,
    pub(crate) crown: u8,
}

fn invaded_slot(registry: &StageRegistry, picked: &GlobalStageId, state: &SandboxState) -> Option<u32> {
    let invasions = &state.config.invasions;

    navigate::is_invasion(registry, picked).then_some(if picked.category == Category::ZombieOutbreaks { invasions.filibuster_outbreak } else { invasions.filibuster })
}

fn label(registry: &StageRegistry, picked: &Picked, state: &SandboxState) -> (String, String) {
    let map_key = GlobalMapId { category: picked.stage.category.clone(), map: picked.stage.map };
    let map = registry.maps.get(&map_key).map_or_else(String::new, |map| match map.category {
        Category::ZombieOutbreaks => format!("{} ({OUTBREAK_TAG})", map.name),
        _ => map.name.clone(),
    });
    let name = registry.stages.get(&picked.stage).map(|stage| stage.name.as_str()).unwrap_or_default();
    let invaded = invaded_slot(registry, &picked.stage, state)
        .and_then(|slot| registry.stages.get(&GlobalStageId { category: picked.stage.category.clone(), map: picked.stage.map, stage: slot }));
    let stage = match invaded {
        Some(invaded) => format!("{} ({INVASION_TAG})", invaded.name),
        None if navigate::is_invader(registry, &map_key) => format!("{name} ({INVASION_TAG})"),
        None => name.to_owned(),
    };

    (map, stage)
}

fn staged_entry(globals: &Shared, registry: &StageRegistry, picked: &Picked, state: &SandboxState) -> Option<StageEntry> {
    let map = GlobalMapId { category: picked.stage.category.clone(), map: picked.stage.map };
    let global = registry.addresses.get(&map)?.global?;

    if let Some(target) = navigate::invaded_stage(registry, &picked.stage) {
        return Some(StageEntry {
            map_id: i32::try_from(target.map_id).ok()?,
            stage: i32::try_from(target.stage).ok()?,
            layout: None,
            crown: i32::from(target.crown),
            dungeon_stage: None,
            variant: StageVariant::ExInvasion,
        });
    }

    let map_id = i32::try_from(global).ok()?;
    let outbreak = picked.stage.category == Category::ZombieOutbreaks;
    let invaded = invaded_slot(registry, &picked.stage, state);
    let variant = match (outbreak, invaded.is_some()) {
        (false, false) => StageVariant::Plain,
        (true, false) => StageVariant::Outbreak,
        (false, true) => StageVariant::Invasion,
        (true, true) => StageVariant::ZombieInvasion,
    };
    let stage = invaded.unwrap_or(picked.stage.stage);
    let layout = navigate::map_screen_slot(map_id, i32::try_from(stage).ok()?);
    let slot = Lottery::load(&globals.0.vault().vfs).slot_for(map_id, layout);

    Some(StageEntry { map_id, stage: slot.unwrap_or(layout), layout: slot.map(|_| layout), crown: i32::from(picked.crown), dungeon_stage: None, variant })
}

pub(crate) struct Ruling {
    pub(crate) rules: Rules,
    pub(crate) usable: [bool; 6],
    pub(crate) castle: Option<i32>,
    pub(crate) war_funds: bool,
    pub(crate) expenses: bool,
    pub(crate) challenge: Option<(i32, i32)>,
}

fn ruling(globals: &Shared, registry: &StageRegistry, picked: Option<&Picked>, roamed: Option<(&GlobalMapId, u8)>) -> Ruling {
    let stage = picked.and_then(|picked| registry.stages.get(&picked.stage));
    let map_key = picked.map(|picked| GlobalMapId { category: picked.stage.category.clone(), map: picked.stage.map });
    let rules = stage.zip(picked).map(|(stage, picked)| Rules::of(stage, map_key.as_ref().and_then(|key| registry.maps.get(key)), picked.crown as i8)).unwrap_or_default();
    let global = map_key.as_ref().and_then(|key| registry.addresses.get(key)?.global).and_then(|global| i32::try_from(global).ok());
    let usable = global.map_or([true; 6], |map_id| {
        let scored = scored::score_stage_maps(&globals.0.vault().vfs);

        usable_items(map_id, scored.contains(&map_id))
    });
    let castle = stage.and_then(|stage| i32::try_from(stage.anim_base_id).ok());
    let special_rules = map_key.as_ref().and_then(|key| registry.maps.get(key)).and_then(|map| map.special_rules.as_ref());
    let war_funds = special_rules.is_some_and(|rules| rules.draws_war_funds());
    let expenses = special_rules.is_some_and(|rules| rules.draws_expenses());
    let wandered = roamed.and_then(|(map, crown)| Some((i32::try_from(registry.addresses.get(map)?.global?).ok()?, crown)));
    let challenge = global
        .zip(picked.map(|picked| picked.crown))
        .or(wandered)
        .filter(|(map_id, _)| foundry::domains::sandbox::jailbreak::is_challenge_map(&globals.0.vault().vfs, *map_id))
        .map(|(map_id, crown)| (map_id, i32::from(crown)));

    Ruling { rules, usable, castle, war_funds, expenses, challenge }
}

fn build_setup(state: &SandboxState, cats: &[CatEntry], globals: &Shared, entry: StageEntry, board: Option<&Board>) -> Setup {
    let vault = globals.0.vault();
    let vfs = &vault.vfs;
    let parts = Parts::load(vfs);
    let orbs = vault.vds.cats.orbs(vfs);
    let orb_slots = vault.vds.cats.orb_slots(vfs);
    let orb_gates = vault.vds.cats.orb_gates(vfs);
    let tutorial = &state.config.tutorial;
    let mut setup = Setup {
        stage: entry,
        tutorial: TutorialFlags {
            battle_cleared: tutorial.battle_cleared,
            deck_seen: tutorial.deck_seen,
            two_rows_seen: tutorial.two_rows_seen,
            cat_god_seen: tutorial.cat_god_seen,
            shop_seen: tutorial.shop_seen,
        },
        ..Setup::default()
    };

    setup.lineup = state
        .roster
        .current()
        .into_iter()
        .flat_map(|lineup| lineup.slots.iter())
        .map(|member| {
            let cat = cats.iter().find(|cat| cat.id == member.id);
            let caps = cat.and_then(|cat| cat.unitbuy.level_caps());
            let (level, plus) = member.levels(caps);
            let groups = cat.and_then(|cat| cat.talent_data.as_ref());
            let slots = orb_slots.get(&member.id).copied().unwrap_or(0);
            let open = member.open(slots, orb_gates.get(&member.id), caps);

            SetupUnit {
                unit: member.id as i32,
                form: member.form as i32,
                level,
                plus,
                talents: member
                    .talents
                    .iter()
                    .filter_map(|(index, level)| {
                        let group = groups?.groups.get(*index as usize)?;

                        Some((i32::from(group.ability_id), i32::from(*level)))
                    })
                    .collect(),
                orbs: member.worn(&open, &orbs).map(|(slot, orb)| (slot as i32, orb as i32)).collect(),
            }
        })
        .collect();

    setup.tech[0] = TechLevel { level: 1, plus: 0 };

    for (index, tech) in TECHS.iter().enumerate() {
        let (level, plus) = state.config.tech(index, &parts.techs);

        if let Some(held) = setup.tech.get_mut(tech.slot) {
            *held = TechLevel { level, plus };
        }
    }

    setup.treasures = state.config.treasure.levels();
    setup.altar = state.config.altar();
    setup.war_funds = state.config.war_funds();
    setup.expenses = state.config.expenses();
    setup.cat_god = match state.config.cat_god {
        CatGod::Absent => EngineGod::Absent,
        CatGod::Present => EngineGod::Present,
        CatGod::Discounted => EngineGod::Discounted,
    };

    for (item, off) in state.config.items_off.iter().enumerate() {
        if let Some(stocked) = setup.items.get_mut(item) {
            *stocked = !off;
        }
    }

    setup.speed_engaged = state.config.start_speed.engaged();
    setup.cannon = state.config.cannon.unwrap_or(0);
    setup.style = state.config.style.unwrap_or(0);
    setup.foundation = state.config.foundation.unwrap_or(0);

    let highest = |parts: &std::collections::BTreeMap<i32, i32>, id: i32| parts.get(&id).copied().unwrap_or(1);

    setup.parts.entry(setup.cannon).or_default().cannon = sandbox_config::level(&state.config.cannon_level, highest(&parts.cannons, setup.cannon));
    setup.parts.entry(setup.style).or_default().style = sandbox_config::level(&state.config.style_level, highest(&parts.styles, setup.style));
    setup.parts.entry(setup.foundation).or_default().foundation = sandbox_config::level(&state.config.foundation_level, highest(&parts.foundations, setup.foundation));
    setup.parts.entry(CASTLE_PART).or_default().cannon = state.config.castle(parts.castle);

    for levels in setup.parts.values_mut() {
        levels.cannon = levels.cannon.max(1);
    }

    if let Some(board) = board {
        let (picks, fielded) = jailbreak::picks(state, board);

        setup.roguelike = picks;
        setup.lineup = fielded;
    }

    setup
}

#[component]
pub(crate) fn Sandbox() -> Element {
    let platform = use_context::<Platform>();
    let library = use_context::<Library>();
    let catalogs = catalog::catalogs();
    let settings = context::settings();
    let sandbox = state::state();
    let mut battle = arena::provide(&platform);
    let stage_state = stage::state();
    let navigator = use_navigator();
    let mut size = use_signal(|| (0f32, 0f32));
    let starter = platform.clone();

    use_hook(move || {
        let config = settings.read().scanner_config(None);

        catalogs.load_cats(&starter, config.clone());
        catalogs.load_enemies(&starter, config.clone());
        catalogs.load_stages(&starter, config);
        starter.host().battle(BattleCommand::Prepare { fonts: theme::GAME_FONTS.iter().map(|font| Box::from(font.to_string())).collect() });
        starter.host().battle(BattleCommand::Latest);
        starter.host().battle(BattleCommand::Shelf(ShelfCommand::List));
    });

    let stopper = platform.clone();

    use_drop(move || {
        stopper.host().battle(BattleCommand::Stop);
        stopper.host().battle(BattleCommand::Forget);
    });

    let globals = context::globals();
    let cats = catalogs.cats();
    let stages = catalogs.stages();

    if let Some(fault) = library.fault() {
        return rsx! { Halted { title: HALTED, detail: fault.to_string() } };
    }

    let Some(globals) = globals else {
        let phase = library.phase();

        return rsx! { Status { title: phase.label.to_string(), detail: Library::described(&phase) } };
    };

    let cats_progress = match &cats {
        Load::Loading(progress) => Some(*progress),
        _ => None,
    };
    let cats_title = if cats_progress.is_some_and(|progress| progress.scanning) { "Scanning Cats..." } else { "Loading Cats..." };
    let cats_detail = cats_progress.and_then(|progress| Library::detail(progress.done, progress.total));
    let cats = match &cats {
        Load::Ready(cats) => Some(Cats(Rc::clone(cats))),
        _ => None,
    };
    let bundle = match &stages {
        Load::Ready(bundle) => Some(Staged(Rc::clone(bundle))),
        _ => None,
    };
    let held = sandbox.read();
    let agreed = held.agreement == agreement();
    let tab = held.tab;
    let fielded = held.roster.current().is_some_and(|lineup| !lineup.slots.is_empty());

    drop(held);

    let shared = globals.clone();
    let staged = bundle.clone();
    let staging = use_memo(use_reactive!(|(staged, shared)| {
        let bundle = staged;
        let picked = (stage_state.stage)().map(|stage| Picked { stage, crown: (stage_state.crown)() });
        let held = sandbox.read();
        let registry = bundle.as_ref().map(|bundle| &bundle.0.registry);
        let entry = registry.zip(picked.as_ref()).and_then(|(registry, picked)| staged_entry(&shared, registry, picked, &held));
        let roamed = (stage_state.map)().map(|map| (map, (stage_state.crown)()));
        let ruled = registry.map(|registry| ruling(&shared, registry, picked.as_ref(), roamed.as_ref().map(|(map, crown)| (map, *crown))));
        let altar_level = held.config.altar();
        let altars = Altars::load(&shared.0.vault().vfs);
        let castle = ruled.as_ref().and_then(|ruled| ruled.castle);
        let altar = castle.and_then(|castle| altars.level_cap(castle, altar_level));
        let gimmicks = Gimmicks {
            cat_god: entry.is_some_and(offers_cat_god),
            altar: castle.is_some_and(|castle| altars.seals(castle)),
            war_funds: ruled.as_ref().is_some_and(|ruled| ruled.war_funds),
            expenses: ruled.as_ref().is_some_and(|ruled| ruled.expenses),
            jailbreak: ruled.as_ref().is_some_and(|ruled| ruled.challenge.is_some()),
        };
        let jail = ruled.as_ref().and_then(|ruled| ruled.challenge);
        let stage = picked.as_ref().and_then(|picked| i32::try_from(picked.stage.stage).ok()).unwrap_or(0);

        Staging {
            entry,
            usable: ruled.as_ref().map_or([true; 6], |ruled| ruled.usable),
            rules: Rc::new(ruled.map(|ruled| ruled.rules).unwrap_or_default()),
            altar,
            gimmicks,
            jail,
            stage,
        }
    }));
    let staging = staging();
    let jailed = staging.jail;
    let jail_cats = cats.clone();
    let jail_shared = globals.clone();
    let board = use_memo(use_reactive!(|(jailed, jail_cats, jail_shared)| {
        let (map_id, crown) = jailed?;
        let cats = jail_cats?;

        Board::load(jail_shared.0.context(), &cats.0, map_id, crown).map(|board| Held(Rc::new(board)))
    }));
    let board = board();
    let jail = state::jail();

    if *jail.0.peek() != board {
        let mut jail = jail;

        jail.0.set(board.clone());
    }

    let parts_shared = globals.clone();
    let parts = use_memo(use_reactive!(|parts_shared| Parts::load(&parts_shared.0.vault().vfs)));
    let tabled = !parts.read().cannons.is_empty();
    let budgeted = board.as_ref().is_none_or(|board| jailbreak::within_budget(sandbox, &board.0, staging.stage));
    let playable = staging.entry.is_some() && (fielded || board.is_some()) && budgeted && cats.is_some() && tabled;
    let usable = state::usable();

    if *usable.0.peek() != staging.usable {
        let mut usable = usable;

        usable.0.set(staging.usable);
    }

    let gimmicks = state::gimmicks();

    if *gimmicks.0.peek() != staging.gimmicks {
        let mut gimmicks = gimmicks;

        gimmicks.0.set(staging.gimmicks);
    }

    let altar_cap = staging.altar;
    let rules = Rc::clone(&staging.rules);
    let play_platform = platform.clone();
    let modding = crate::domains::mods::state();
    let play_globals = globals.clone();
    let play_cats = cats.clone();
    let play_bundle = bundle.clone();
    let play_board = board.clone();
    let play = move |_| {
        let (Some(cats), Some(bundle)) = (&play_cats, &play_bundle) else {
            return;
        };
        let held = sandbox.read();
        let Some(picked) = (stage_state.stage)().map(|stage| Picked { stage, crown: (stage_state.crown)() }) else {
            return;
        };
        let Some(entry) = staged_entry(&play_globals, &bundle.0.registry, &picked, &held) else {
            return;
        };
        let setup = build_setup(&held, &cats.0, &play_globals, entry, play_board.as_ref().map(|board| &*board.0));
        let warmth = warm::collect(&setup, &bundle.0.registry, &picked, &cats.0);
        let ratio = play_platform.host().pixel_ratio();
        let (width, height) = size();
        let (width, height) = ((width * ratio).round(), (height * ratio).round());
        let options = OptionsWire {
            music: Volume::nearest(held.music_volume).percent(),
            effects: Volume::nearest(held.effects_volume).percent(),
            two_rows: held.two_rows,
            vibrate: held.vibrate,
        };

        let (map, stage) = label(&bundle.0.registry, &picked, &held);
        let held_settings = settings.read();

        battle.failure.set(None);
        battle.refused.set(None);
        play_platform.host().battle(BattleCommand::Start(Box::new(Launch {
            setup: (&setup).into(),
            options,
            phone: held.device == Device::Phone,
            width,
            height,
            prefixes: warmth.prefixes,
            pools: warmth.pools,
            priority: held_settings.general.language_priority.clone(),
            record: !held_settings.sandbox.disable_replays,
            app: modding.app(),
            map,
            stage,
            collision: held.show_collision.then(|| held_settings.animation.combat_look(catalogs.bodies())),
            guarded: held.purpose != purpose::agreement(),
            auto_save: (!held_settings.sandbox.disable_replays && held_settings.sandbox.auto_save_bcv).then_some(held_settings.sandbox.saved_bcv_name),
        })));
        battle.launch();
    };
    let watch_size = size;
    let watch_platform = platform.clone();
    let watchable = battle.viewed().is_some();
    let reel = (battle.picked)().reel();
    let launching = (battle.launching)();
    let agree_platform = platform.clone();
    let tab_platform = platform.clone();

    rsx! {
        div {
            class: "sandbox-page",
            onresize: move |event| {
                if let Ok(box_size) = event.data().get_content_box_size() {
                    size.set((box_size.width as f32, box_size.height as f32));
                }
            },
            div { class: "sandbox-tabs",
                for (which, label) in TABS {
                    {
                        let class = crate::domains::cat::header_class(tab == which, true, false);
                        let platform = tab_platform.clone();

                        rsx! {
                            button { key: "{label}", class: "{class} sandbox-tab", onclick: move |_| state::apply(&platform, sandbox, |next| next.tab = which), "{label}" }
                        }
                    }
                }
            }
            div { class: "rule" }
            div { class: "sandbox-body",
                match tab {
                    Tab::Lineup => match cats.clone() {
                        Some(cats) => match board.clone() {
                            Some(board) => rsx! { jailbreak::Editor { board, cats, globals: globals.clone(), ruled: Ruled(Rc::clone(&rules)), stage: staging.stage } },
                            None => rsx! { lineup::Editor { cats, globals: globals.clone(), rules: Ruled(Rc::clone(&rules)), altar: altar_cap } },
                        },
                        None => rsx! { Status { title: cats_title, detail: cats_detail.clone() } },
                    },
                    Tab::Stage => rsx! { stage::Browser {} },
                    Tab::Config => rsx! { config::Config { globals: globals.clone(), staged: bundle.clone() } },
                    Tab::Replay => rsx! { replay::Replays { globals: globals.clone(), cats: cats.clone() } },
                }
            }
            div { class: "sandbox-play",
                if tab == Tab::Replay {
                    button {
                        class: "btn btn-primary sandbox-play-btn",
                        disabled: !watchable || launching,
                        onclick: move |_| watch(&watch_platform, battle, sandbox, settings, watch_size(), (reel.clone(), false), catalogs.bodies()),
                        if launching { "{LOADING}" } else { "Watch" }
                    }
                } else {
                    button { class: "btn btn-primary sandbox-play-btn", disabled: !playable || launching, onclick: play,
                        if launching { "{LOADING}" } else { "Play" }
                    }
                }
            }
        }
        if !agreed {
            Dialog { title: "Acknowledgment", width: ACKNOWLEDGE_WIDTH, modal: true, onclose: move |()| { navigator.push(Route::Home {}); },
                div { class: "sandbox-terms scroll",
                    for line in TERMS.intro {
                        p { "{line}" }
                    }
                    ul {
                        for fact in TERMS.facts {
                            li { "{fact}" }
                        }
                    }
                    for line in TERMS.closing {
                        p { "{line}" }
                    }
                }
                div { class: "sandbox-choices",
                    button { class: "btn btn-success btn-popup-action", onclick: move |_| state::apply(&agree_platform, sandbox, |next| next.agreement = agreement()), "Agree" }
                    button { class: "btn btn-danger btn-popup-action", onclick: move |_| { navigator.push(Route::Home {}); }, "Disagree" }
                }
            }
        }
        arena::Arena {}
        VersionDialog { battle, size: watch_size }
        FaultDialog { battle }
        PurposeDialog { battle }
        SnagDialog { battle }
        DiagnosticsDialog { battle, widths: IdWidths { cats: cats.as_ref().map_or(0, |cats| cat_scanner::roster_width(&cats.0)), enemies: enemy_scanner::vault_width(globals.0.vault()) } }
        QualityToast { battle }
        CutToast { battle }
    }
}

#[component]
pub(super) fn Dialog(title: String, width: f32, #[props(default)] modal: bool, #[props(default)] over_battle: bool, #[props(default)] upright: bool, #[props(default)] class: String, #[props(default)] summons: Option<Summons>, onclose: EventHandler<()>, children: Element) -> Element {
    let open = use_signal(|| true);

    use_effect(move || {
        if !open() {
            onclose.call(());
        }
    });

    rsx! {
        Popup { title, open, over_battle, upright, width, modal, class, summons,
            div { class: "dialog-body", {children} }
        }
    }
}

fn watch(platform: &Platform, battle: Battle, sandbox: Signal<SandboxState>, settings: Signal<foundry::domains::settings::Settings>, size: (f32, f32), (reel, checked): (ReelWire, bool), targets: Bodies) {
    let phone = sandbox.peek().device == Device::Phone;
    let held = settings.peek();
    let priority = held.general.language_priority.clone();
    let source = held.sandbox.replay_source;
    let collision = sandbox.peek().replay_collision.then(|| held.animation.combat_look(targets));
    let ratio = platform.host().pixel_ratio();

    platform.host().battle(BattleCommand::Watch { reel, checked, source, phone, width: (size.0 * ratio).round(), height: (size.1 * ratio).round(), priority, collision });
    battle.launch();
}

#[component]
fn VersionDialog(battle: Battle, size: Signal<(f32, f32)>) -> Element {
    let catalogs = catalog::catalogs();
    let platform = use_context::<Platform>();
    let sandbox = state::state();
    let settings = context::settings();
    let Some(recorded) = (battle.foreign)() else {
        return rsx! {};
    };
    let current = emulator::runtime::VERSION;
    let mut foreign = battle.foreign;

    rsx! {
        Dialog { title: "Version Mismatch", width: VERSION_WIDTH, onclose: move |()| foreign.set(None),
            div { class: "sandbox-notice",
                p { "This replay was recorded in game version {recorded}, but Sandbox currently replicates game version {current}." }
                p { "Replays recorded in a different game version may play out differently, desync, or crash partway through. If the replay crashes due to missing files, try setting Replay Source to VFS under Settings > Sandbox." }
            }
            div { class: "sandbox-choices",
                button { class: "btn btn-danger btn-popup-action", onclick: move |_| foreign.set(None), "Close" }
                button { class: "btn btn-success btn-popup-action",
                    onclick: move |_| {
                        foreign.set(None);
                        watch(&platform, battle, sandbox, settings, size(), (ReelWire::Held, true), catalogs.bodies());
                    },
                    "Continue"
                }
            }
        }
    }
}

#[component]
fn CutToast(battle: Battle) -> Element {
    let class = if (battle.cut)() { "toast notice-banner headline" } else { "toast notice-banner headline hidden" };

    rsx! {
        div { class: "toast-slot sandbox-toast",
            div { class: "{class}", "{REPLAY_TERMINATED}" }
        }
    }
}

#[component]
fn FaultDialog(battle: Battle) -> Element {
    let platform = use_context::<Platform>();
    let standing = (battle.standing)();

    if standing.phase != crate::systems::host::Phase::Faulted {
        return rsx! {};
    }

    let reason = (battle.failure)().unwrap_or_default();
    let terminator = platform.clone();

    rsx! {
        Dialog { title: "FAULT", width: FAULT_WIDTH, over_battle: true, onclose: move |()| terminator.host().battle(BattleCommand::Stop),
            div { class: "sandbox-fault",
                div { "The game attempted to crash due to a fault" }
                div { class: "sandbox-fault-reason scroll", "{reason}" }
            }
            div { class: "sandbox-choices",
                {
                    let resumer = platform.clone();
                    let stopper = platform.clone();

                    rsx! {
                        button { class: "btn btn-success btn-popup-action", onclick: move |_| resumer.host().battle(BattleCommand::Resume), "Continue" }
                        button { class: "btn btn-danger btn-popup-action", onclick: move |_| stopper.host().battle(BattleCommand::Stop), "Terminate" }
                    }
                }
            }
        }
    }
}

#[component]
fn PurposeDialog(battle: Battle) -> Element {
    let Some(reason) = (battle.standing)().purpose else {
        return rsx! {};
    };

    rsx! { PurposeNotice { reason } }
}

#[component]
fn PurposeNotice(reason: Reason) -> Element {
    let platform = use_context::<Platform>();
    let navigator = use_navigator();
    let sandbox = state::state();
    let mut left = use_signal(|| purpose::WAIT_SECONDS);
    let sleeper = platform.clone();

    use_hook(move || {
        spawn(async move {
            while *left.peek() > 0 {
                sleeper.host().sleep(SECOND_MS).await;

                let next = left.peek().saturating_sub(1);

                left.set(next);
            }
        });
    });

    let abandoner = platform.clone();
    let halter = platform.clone();
    let proceeder = platform.clone();
    let remaining = left();

    rsx! {
        Dialog { title: purpose::TITLE, width: PURPOSE_WIDTH, over_battle: true, upright: true, onclose: move |()| abandoner.host().battle(BattleCommand::Abandon),
            div { class: "sandbox-terms scroll",
                for paragraph in reason.paragraphs() {
                    p {
                        if let Some(lead) = paragraph.lead {
                            strong { "{lead}" }
                        }
                        "{paragraph.body}"
                    }
                }
            }
            div { class: "sandbox-choices",
                button {
                    class: "btn btn-success btn-popup-action",
                    onclick: move |_| {
                        halter.host().battle(BattleCommand::Halt);
                        navigator.push(Route::Mods {});
                    },
                    "{purpose::OKAY}"
                }
                button {
                    class: "btn btn-danger btn-popup-action",
                    disabled: remaining > 0,
                    onclick: move |_| {
                        state::apply(&proceeder, sandbox, |next| next.purpose = purpose::agreement());
                        proceeder.host().battle(BattleCommand::Proceed);
                    },
                    if remaining > 0 { "{remaining}s" } else { "{purpose::IGNORE}" }
                }
            }
        }
    }
}

#[component]
fn SnagDialog(battle: Battle) -> Element {
    let platform = use_context::<Platform>();
    let mut saved = use_signal(|| None::<&'static str>);
    let snagged = (battle.standing)().snagged;

    use_effect(move || {
        if !(battle.standing)().snagged && (battle.refused)().is_none() {
            saved.set(None);
        }
    });

    let refused = (battle.refused)();
    let paged = refused.is_some();
    let Some(held) = refused.or_else(|| (battle.snag)().filter(|_| snagged)) else {
        return rsx! {};
    };
    let leave = {
        let platform = platform.clone();

        move || {
            if battle.refused.peek().is_some() {
                battle.refused.set(None);
            } else {
                platform.host().battle(BattleCommand::Abandon);
            }
        }
    };
    let mut close = leave.clone();
    let mut exit = leave;
    let proceeder = platform.clone();
    let reporter = platform.clone();
    let reported = held.clone();
    let fatal = held.fatal();

    rsx! {
        Dialog { title: held.title(), width: SNAG_WIDTH, over_battle: !paged, upright: !paged, onclose: move |()| close(),
            div { class: "sandbox-fault",
                div { "{held.lead()}" }
                div { class: "sandbox-fault-reason scroll", "{held.error}" }
                if let Some(closing) = held.closing() {
                    div { "{closing}" }
                }
            }
            div { class: "sandbox-choices",
                button { class: "btn btn-success btn-popup-action", onclick: move |_| exit(), "{snag::EXIT}" }
                if !fatal {
                    button { class: "btn btn-danger btn-popup-action", onclick: move |_| proceeder.host().battle(BattleCommand::Proceed), "{snag::CONTINUE}" }
                }
                button {
                    class: "btn btn-neutral btn-popup-action",
                    onclick: move |_| {
                        if !reporter.host().logged() {
                            return saved.set(Some(snag::LOGLESS));
                        }

                        let modded = crate::domains::mods::state().enabled();
                        let report = snag::Report { platform: WEB, replicated: emulator::runtime::VERSION, files: None, modded: modded.as_deref(), snag: &reported }.text();

                        reporter.host().download(snag::FILE, snag::MIME, Arc::from(report.into_bytes()));
                        saved.set(Some(snag::SAVED));
                    },
                    "{snag::REPORT}"
                }
            }
        }
        if let Some(notice) = saved() {
            Dialog { title: snag::REPORT, width: SNAG_SAVED_WIDTH, over_battle: !paged, upright: !paged, onclose: move |()| saved.set(None),
                div { class: "sandbox-notice center", "{notice}" }
                div { class: "sandbox-choices",
                    button { class: "btn btn-success btn-popup-action", onclick: move |_| saved.set(None), "{snag::OKAY}" }
                }
            }
        }
    }
}

#[component]
fn DiagnosticsDialog(battle: Battle, widths: IdWidths) -> Element {
    let platform = use_context::<Platform>();
    let shown = (battle.diagnosing)();
    let probe = (battle.diagnostics)();

    let (Some(probe), true) = (probe, shown) else {
        return rsx! {};
    };
    let rows = |side: &[crate::systems::host::Vitals], base: &str, fallback: &str, width: usize| -> Vec<(String, String)> {
        side.iter()
            .map(|vitals| {
                let label = match &vitals.occupant {
                    crate::systems::host::Occupant::Base => base.to_owned(),
                    crate::systems::host::Occupant::Unit { id, name } if name.is_empty() => format!("{fallback} {id:0width$}"),
                    crate::systems::host::Occupant::Unit { name, .. } => name.clone(),
                };

                (label, vitals.hp.to_string())
            })
            .collect()
    };
    let enemies = rows(&probe.enemies, "Enemy Base", "Enemy", widths.enemies);
    let cats = rows(&probe.cats, "Cat Base", "Cat", widths.cats);
    let seed = probe.rng.to_string();

    rsx! {
        Dialog { title: "Live Diagnostics", width: DIAGNOSTICS_WIDTH, over_battle: true, onclose: move |()| {
                battle.diagnosing.set(false);
                platform.host().battle(BattleCommand::Diagnose(false));
            },
            div { class: "sandbox-diagnostics",
                div { class: "zebra-table readout-seed",
                    div { class: "zebra-cells zebra-header", div { class: "zebra-cell bold", "Seed" } }
                    div { class: "zebra-cells zebra-row-even", div { class: "zebra-cell", "{seed}" } }
                }
                div { class: "readout-sides",
                    {readout_side("Enemies", &enemies)}
                    {readout_side("Cats", &cats)}
                }
            }
        }
    }
}

fn readout_side(title: &str, rows: &[(String, String)]) -> Element {
    rsx! {
        div { class: "readout-side",
            div { class: "zebra-cells zebra-header readout-row",
                span { class: "bold readout-name", "{title} ({rows.len()})" }
                span { class: "bold readout-value", "HP" }
            }
            div { class: "readout-list scroll",
                for (index, (name, hp)) in rows.iter().enumerate() {
                    div { class: if index % 2 == 0 { "zebra-cells zebra-row-even readout-row" } else { "zebra-cells zebra-row-odd readout-row" },
                        span { class: "readout-name", "{name}" }
                        span { class: "readout-value", "{hp}" }
                    }
                }
            }
        }
    }
}

#[component]
fn QualityToast(battle: Battle) -> Element {
    let notice = (battle.notice)();
    let class = if notice.is_some() { "toast info-banner" } else { "toast info-banner hidden" };
    let text = notice.unwrap_or_default();

    rsx! {
        div { class: "toast-slot sandbox-toast",
            div { class: "{class}", "{text}" }
        }
    }
}
