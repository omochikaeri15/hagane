pub(crate) mod filter;
mod list;

use std::rc::Rc;

use dioxus::prelude::*;

use codex::combat::{Entity, Foe, Terms};
use foundry::domains::enemy::filter::EnemyFilterState;
use foundry::domains::enemy::animation as enemy_animation;
use foundry::domains::enemy::scanner::{self, EnemyEntry};
use foundry::domains::enemy::statblock::{self as enemy_statblock, Subject};
use foundry::domains::settings::Settings;
use foundry::domains::stage::peaks::Peaks;
use foundry::systems::combat::RenderContext;
use foundry::systems::combat::graph;
use foundry::systems::combat::lens::{self, Lens, Pace};
use foundry::systems::loadout::{Action, Export};
use foundry::systems::combat::registry::{
    Magnification, STAT_ATK_CYCLE, STAT_ATTACK, STAT_CASH_DROP, STAT_DPS, STAT_HITPOINTS, STAT_KNOCKBACKS, STAT_RANGE, STAT_SPEED, StatContext, format_stat,
};

use crate::app::{self, Route};
use crate::domains::cat::icons::{self, IMG015};
use crate::domains::cat::{abilities, header_class};
use crate::domains::studio::Unit;
use crate::platform::Platform;
use crate::platform::edit::{Aimed, Sight};
use crate::systems::catalog::{self, Catalogs, Load};
use crate::systems::context::{self, Shared};
use crate::systems::dials::{BlockToggle, Dials};
use crate::systems::export::{self, Shot, Statblock};
use crate::systems::images::{self, Pictures};
use crate::systems::library::Library;
use crate::systems::menu::{self, Aim, Target};
use crate::systems::picture::Pic;
use crate::widget::{Drawer, FitWidth, HALTED, HEADER, Halted, HeaderCell, Hold, NameBox, Settled, Sideways, SplitBadge, StatFrames, StatHeader, StatValue, Status, span};

pub(crate) use filter::FilterPopup;

const EMPTY_ICON: &str = "uni.png";
const LAST_ENEMY_KEY: &str = "last-enemy";
const BLOCK_KEY: &str = "enemy-block";
const EXPORT_ACTION_KEY: &str = "enemy-export-action";
const EXPORT_FORMAT_KEY: &str = "enemy-export-format";
const MAGNIFY_TITLE: &str = "Magnify";
const MAGNIFY_HINT: &str = "100%";
const MOST_LABEL: &str = "Max";
const UNSEEN: &str = "None";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum DetailTab {
    #[default]
    Abilities,
    Details,
    Animation,
}

const ICON_BOX_WIDTH: f32 = 110.0;
const STAT_COLUMNS: usize = 4;
const ICON_BOX_HEIGHT: f32 = 96.0;
const TABS: [(DetailTab, &str); 3] = [(DetailTab::Abilities, "Abilities"), (DetailTab::Details, "Details"), (DetailTab::Animation, "Animation")];

#[derive(Clone, Copy)]
pub(crate) struct EnemyState {
    pub(crate) search: Signal<String>,
    pub(crate) filter: Signal<EnemyFilterState>,
    pub(crate) filter_open: Signal<bool>,
    pub(crate) tab: Signal<DetailTab>,
    pub(crate) mag_input: Signal<String>,
    pub(crate) magnification: Signal<Magnification>,
    pub(crate) seeded_for: Signal<Option<u32>>,
    pub(crate) appearances: Signal<Option<u32>>,
    pub(crate) lens: Signal<Lens>,
    pub(crate) versus: Signal<bool>,
    pub(crate) export_action: Signal<Action>,
    pub(crate) export_format: Signal<Export>,
    pub(crate) peaks: Memo<Option<Rc<Peaks>>>,
}

pub(crate) fn provide() -> EnemyState {
    let platform = use_context::<Platform>();
    let catalogs = catalog::catalogs();
    let peaks = use_memo(move || match catalogs.stages() {
        Load::Ready(bundle) => Some(Rc::new(Peaks::survey(&bundle.registry))),
        _ => None,
    });

    use_context_provider(|| EnemyState {
        search: Signal::new(String::new()),
        filter: Signal::new(EnemyFilterState::default()),
        filter_open: Signal::new(false),
        tab: Signal::new(DetailTab::Abilities),
        mag_input: Signal::new(Magnification::default().marked()),
        magnification: Signal::new(Magnification::default()),
        seeded_for: Signal::new(None),
        appearances: Signal::new(None),
        lens: Signal::new(Lens::default()),
        versus: Signal::new(app::versus_block(&platform, BLOCK_KEY)),
        export_action: Signal::new(platform.host().recall(EXPORT_ACTION_KEY).and_then(|held| Action::named(&held)).unwrap_or_default()),
        export_format: Signal::new(platform.host().recall(EXPORT_FORMAT_KEY).and_then(|held| Export::named(&held)).filter(|held| Export::ENEMY.contains(held)).unwrap_or_default()),
        peaks,
    })
}

pub(crate) fn state() -> EnemyState {
    use_context::<EnemyState>()
}

impl EnemyState {
    fn select(&mut self, id: u32) {
        if (self.seeded_for)() == Some(id) {
            return;
        }

        self.seeded_for.set(Some(id));
        self.mag_input.set(Magnification::default().marked());
        self.magnification.set(Magnification::default());
    }

    pub(crate) fn set_magnification(&mut self, input: String) {
        if !Magnification::typable(&input) {
            return;
        }

        self.magnification.set(Magnification::parse(&input));
        self.mag_input.set(input);
    }
}

#[derive(Clone)]
pub(crate) struct SelectedEnemy(pub(crate) Rc<EnemyEntry>);

impl PartialEq for SelectedEnemy {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
pub(crate) fn Enemies(segments: Vec<String>) -> Element {
    app::use_last_visited(LAST_ENEMY_KEY, &segments, |segments| Route::Enemies { segments });

    rsx! {
        Browser { selected: Route::picked(&segments) }
    }
}

#[component]
fn Browser(selected: Option<u32>) -> Element {
    let platform = use_context::<Platform>();
    let library = use_context::<Library>();
    let catalogs = catalog::catalogs();
    let settings = context::settings();
    let mut state = state();
    let navigator = use_navigator();
    let visitor = platform.clone();
    let rememberer = platform.clone();
    let mut roster_open = use_signal(|| selected.is_none() && app::last_visited(&rememberer, LAST_ENEMY_KEY).is_none());

    use_effect(use_reactive!(|selected| roster_open.set(selected.is_none() && app::last_visited(&rememberer, LAST_ENEMY_KEY).is_none())));
    use_effect(use_reactive!(|selected| {
        let (Some(id), Load::Ready(enemies)) = (selected, catalogs.enemies()) else {
            return;
        };

        if enemies.iter().any(|enemy| enemy.id == id) {
            app::remember_visit(&visitor, LAST_ENEMY_KEY, &Route::enemy(id));
        } else {
            app::forget_visit(&visitor, navigator, LAST_ENEMY_KEY, Route::Enemies { segments: Vec::new() });
        }
    }));

    use_hook(move || {
        let config = settings.read().scanner_config(None);

        catalogs.load_enemies(&platform, config.clone());
        catalogs.load_stages(&platform, config);
    });

    let globals = context::globals();
    let load = catalogs.enemies();
    let class = if selected.is_some() { "browser showing-detail" } else { "browser" };

    if let Some(fault) = library.fault() {
        return rsx! { Halted { title: HALTED, detail: fault.to_string() } };
    }

    let (enemies, scanning) = match &load {
        Load::Ready(enemies) => (Some(Rc::clone(enemies)), None),
        Load::Loading(progress) => (None, Some(*progress)),
        Load::Idle => (None, Some(crate::platform::Progress::default())),
        Load::Failed(fault) => {
            return rsx! { Halted { title: "Enemies could not be loaded", detail: fault.to_string() } };
        }
    };
    let Some(globals) = globals else {
        let phase = library.phase();

        return rsx! { Status { title: phase.label.to_string(), detail: Library::described(&phase) } };
    };
    let Some(enemies) = enemies else {
        let detail = scanning.and_then(|progress| Library::detail(progress.done, progress.total));
        let title = if scanning.is_some_and(|progress| progress.scanning) { "Scanning Enemies..." } else { "Loading Enemies..." };

        return rsx! { Status { title, detail } };
    };
    let enemy = selected.and_then(|id| enemies.iter().find(|enemy| enemy.id == id).cloned());

    if let Some(enemy) = &enemy {
        state.select(enemy.id);
    }

    rsx! {
        Settled { title: "Loading Enemy Files...",
            div { class: "{class}",
                Drawer { open: roster_open,
                    list::Roster { enemies: list::Entries(Rc::clone(&enemies)), selected }
                }
                div { class: "browser-main",
                    match enemy {
                        Some(enemy) => rsx! { Detail { enemy: SelectedEnemy(Rc::new(enemy)), globals: globals.clone() } },
                        None => rsx! { div { class: "pick-prompt", "Select a Unit" } },
                    }
                }
            }
        }
        FilterPopup { enemies: list::Entries(enemies), globals }
    }
}

#[component]
fn Detail(enemy: SelectedEnemy, globals: Shared) -> Element {
    let settings = context::settings();
    let mut state = state();
    let pictures = images::pictures();
    let navigator = use_navigator();
    let enemy = enemy.0;
    let id = enemy.id;
    let aimed = move |aimed: Aimed| Target::Edit(aimed, Sight { enemy: Some(id), ..Sight::default() });
    let show_invalid = settings.read().show_invalid_enemies();
    let shared = globals.clone();
    let stats = use_memo(use_reactive!(|(id, shared, show_invalid)| scanner::scan_single(id, shared.0.vault(), show_invalid).map(|entry| entry.stats)));
    let warmer = use_context::<Platform>();
    let name_size = HEADER;
    let warm_for = Rc::clone(&enemy);
    let warm_with = globals.clone();

    use_effect(use_reactive!(|id| {
        let _ = id;

        if let Some(files) = enemy_animation::rig_files(&warm_for, &warm_with.0.vault().vfs) {
            spawn(warmer.host().warm(files.names().into_iter().map(Box::from).collect()));
        }
    }));
    let tab = (state.tab)();
    let reached = match tab {
        DetailTab::Abilities => vec![aimed(Aimed::EnemyIcon), aimed(Aimed::EnemyName), aimed(Aimed::EnemyAttributes)],
        DetailTab::Details => vec![aimed(Aimed::EnemyIcon), aimed(Aimed::EnemyName), aimed(Aimed::EnemyDescription)],
        DetailTab::Animation => vec![Target::Animation(Unit::Enemy(id), enemy_animation::set_id(&enemy)), aimed(Aimed::EnemyIcon), aimed(Aimed::EnemyName)],
    };

    menu::reach(reached);

    let paged = menu::page();
    let tab_buttons = TABS.iter().map(|(which, label)| {
        let which = *which;
        let class = header_class(tab == which, true, false);

        rsx! {
            button { key: "{label}", class: "{class}", onclick: move |_| state.tab.set(which), "{label}" }
        }
    });
    let icon = icon_url(&pictures, &globals, &enemy);
    let name = enemy.display_name();
    let id_text = enemy.id_str();
    let mag_input = (state.mag_input)();
    let peak = (state.peaks)().map(|peaks| peaks.of(id).map_or_else(|| UNSEEN.to_owned(), |peak| peak.folded(&enemy.stats).marked()));
    let shot = shot_request(Rc::clone(&enemy), globals.clone(), settings, pictures.clone(), state, catalog::catalogs());

    rsx! {
        Hold { stamp: format!("{id}:{tab:?}"),
        div { class: "detail", oncontextmenu: move |event| paged.call(event),
            div { class: "detail-header",
                div { class: "header-buttons",
                    div { class: "tab-row", {tab_buttons} }
                }
                div { class: "rule" }
                div { class: "detail-row",
                    Aim { target: aimed(Aimed::EnemyIcon),
                        div { class: "icon-box bottom",
                            if let Some((url, width, height)) = icon {
                                Pic { url, alt: name.clone(), style: format!("width: {width}px; height: {height}px;") }
                            }
                        }
                    }
                    div { class: "info-box",
                        Aim { target: aimed(Aimed::EnemyName),
                            NameBox { name: name.clone(), width: name_size.0, height: name_size.1, wrap_width: name_size.2 }
                        }
                        div { class: "id-text", "{id_text}" }
                    }
                    div { class: "vrule tall" }
                    Sideways { class: "header-scroll scroll", stamp: format!("{id}:{tab:?}"),
                        match tab {
                            DetailTab::Abilities => rsx! {
                                HeaderCell { title: MAGNIFY_TITLE, paired: peak.is_some(),
                                    input {
                                        class: "input cell-input",
                                        r#type: "text",
                                        placeholder: MAGNIFY_HINT,
                                        value: "{mag_input}",
                                        oninput: move |event| state.set_magnification(event.value()),
                                    }
                                    if let Some(peak) = peak {
                                        SplitBadge { label: MOST_LABEL, value: peak }
                                    }
                                }
                                div { class: "vrule tall snug" }
                                div { class: "dials",
                                    Dials { stats: enemy.stats.clone(), lens: state.lens, versus: (state.versus)() }
                                    BlockToggle { versus: state.versus, store: BLOCK_KEY }
                                }
                                div { class: "vrule tall snug" }
                                div { class: "export-buttons",
                                    export::PageChoices { action: state.export_action, format: state.export_format, offered: &Export::ENEMY, action_key: EXPORT_ACTION_KEY, format_key: EXPORT_FORMAT_KEY }
                                    export::Generate { request: shot, action: state.export_action, format: state.export_format }
                                }
                            },
                            DetailTab::Animation => rsx! { crate::systems::animation::DebugToggles {} },
                            DetailTab::Details => rsx! {
                                button {
                                    class: "btn btn-primary appearances-btn",
                                    onclick: move |_| {
                                        state.appearances.set(Some(id));
                                        navigator.push(Route::Stages { segments: Vec::new() });
                                    },
                                    "Appearances"
                                }
                                div { class: "vrule tall snug" }
                                export::ExportButtons { request: shot }
                            },
                        }
                    }
                }
                div { class: "rule" }
            }
            div { class: if tab == DetailTab::Animation { "detail-body viewing" } else { "detail-body" },
                match tab {
                    DetailTab::Abilities => {
                        let held = stats();
                        let current = held.as_ref().unwrap_or(&enemy.stats);

                        let shown = abilities_tab(&enemy, current, &globals, &pictures, (state.magnification)(), Lens { versus: (state.versus)(), ..(state.lens)() });

                        rsx! { Aim { target: aimed(Aimed::EnemyAttributes), {shown} } }
                    }
                    DetailTab::Details => rsx! { Aim { target: aimed(Aimed::EnemyDescription), {details_tab(&enemy)} } },
                    DetailTab::Animation => rsx! {
                        Aim { target: Target::Animation(Unit::Enemy(id), enemy_animation::set_id(&enemy)),
                            crate::systems::animation::EnemyViewer { enemy: SelectedEnemy(Rc::clone(&enemy)), globals: globals.clone() }
                        }
                    },
                }
            }
        }
        }
    }
}

fn shot_request(enemy: Rc<EnemyEntry>, globals: Shared, settings: Signal<Settings>, pictures: Pictures, state: EnemyState, catalogs: Catalogs) -> Callback<(), Option<Shot>> {
    Callback::new(move |()| {
        let priority = settings.peek().general.language_priority.clone();

        if *state.tab.peek() == DetailTab::Details {
            return Some(Shot::Details { data: enemy_statblock::details(&enemy, globals.0.context()), priority });
        }

        let subject = Subject {
            enemy: &enemy,
            magnification: *state.magnification.peek(),
            show_invalid: settings.peek().show_invalid_enemies(),
            global: globals.0.context(),
            vault: globals.0.vault(),
            lens: lens::fitted(&enemy.stats, Lens { versus: *state.versus.peek(), ..*state.lens.peek() }),
        };
        let sheets = icons::sheets(&pictures, &globals, IMG015);

        match *state.export_format.peek() {
            Export::Graph => {
                let Load::Ready(cats) = catalogs.cats() else {
                    return None;
                };
                let target = graph::typical(cats.iter().flat_map(|cat| cat.stats.iter().flatten()));

                Some(Shot::Graph { data: enemy_statblock::graph(subject, target), sheets, priority })
            }
            Export::Image | Export::Yaml | Export::WikiText => Some(Shot::Stats(Box::new(Statblock { data: enemy_statblock::build(subject), sheets, priority }))),
        }
    })
}

fn icon_url(pictures: &Pictures, globals: &Shared, enemy: &EnemyEntry) -> Option<(Rc<str>, f32, f32)> {
    let vfs = &globals.0.vault().vfs;
    let sized = enemy
        .icon_path
        .as_ref()
        .and_then(|path| pictures.trimmed(path))
        .or_else(|| vfs.find(EMPTY_ICON).and_then(|fallback| pictures.trimmed(&fallback)))?;
    let scale = (ICON_BOX_WIDTH / sized.width as f32).min(ICON_BOX_HEIGHT / sized.height as f32);

    Some((sized.url, sized.width as f32 * scale, sized.height as f32 * scale))
}

fn abilities_tab(enemy: &EnemyEntry, stats: &Entity, globals: &Shared, pictures: &Pictures, magnification: Magnification, held: Lens) -> Element {
    let ctx = RenderContext::enemy(globals.0.context(), stats, magnification);
    let stat_ctx = StatContext::enemy(stats, enemy.atk_anim_frames, magnification, &globals.0.treasure);
    let cycle = (STAT_ATK_CYCLE.get_value)(&stat_ctx);
    let lens = lens::fitted(stats, held);
    let (traits, headline_1, headline_2, body_1, body_2, footer) = lens::plain(&ctx, Pace::of(&stat_ctx), lens);
    let measured = lens::measure(&stat_ctx, &lens::rules(&ctx.global), Foe::default(), Terms::default(), lens);

    rsx! {
        FitWidth { natural: span(STAT_COLUMNS),
        div { class: "abilities",
            div { class: "stat-grid",
                div { class: "stat-row",
                    StatHeader { label: STAT_ATTACK.display_name }
                    StatHeader { label: STAT_DPS.display_name }
                    StatHeader { label: STAT_RANGE.display_name }
                    StatHeader { label: STAT_ATK_CYCLE.display_name }
                }
                div { class: "stat-row",
                    StatValue { header: STAT_ATTACK.display_name, value: lens::rate(measured.attack) }
                    StatValue { header: STAT_DPS.display_name, value: lens::rate(measured.dps) }
                    StatValue { header: STAT_RANGE.display_name, value: format_stat(&STAT_RANGE, &stat_ctx) }
                    StatFrames { header: STAT_ATK_CYCLE.display_name, frames: cycle }
                }
                div { class: "stat-row",
                    StatHeader { label: STAT_HITPOINTS.display_name }
                    StatHeader { label: STAT_KNOCKBACKS.display_name }
                    StatHeader { label: STAT_SPEED.display_name }
                    StatHeader { label: STAT_CASH_DROP.display_name }
                }
                div { class: "stat-row",
                    StatValue { header: STAT_HITPOINTS.display_name, value: format_stat(&STAT_HITPOINTS, &stat_ctx) }
                    StatValue { header: STAT_KNOCKBACKS.display_name, value: format_stat(&STAT_KNOCKBACKS, &stat_ctx) }
                    StatValue { header: STAT_SPEED.display_name, value: format_stat(&STAT_SPEED, &stat_ctx) }
                    StatValue { header: STAT_CASH_DROP.display_name, value: format_stat(&STAT_CASH_DROP, &stat_ctx) }
                }
            }
            div { class: "ability-groups",
                if !traits.is_empty() {
                    {abilities::icon_row(pictures, &traits)}
                }
                if !headline_1.is_empty() {
                    {abilities::icon_row(pictures, &headline_1)}
                }
                if !headline_2.is_empty() {
                    {abilities::icon_row(pictures, &headline_2)}
                }
                for items in [&body_1, &body_2] {
                    if !items.is_empty() {
                        div { class: "ability-list",
                            for item in items.iter() {
                                {abilities::ability_row(pictures, item)}
                            }
                        }
                    }
                }
                if !footer.is_empty() {
                    {abilities::icon_row(pictures, &footer)}
                }
            }
        }
        }
    }
}

fn details_tab(enemy: &EnemyEntry) -> Element {
    let description = Some(enemy.description.join("\n")).filter(|text| !text.trim().is_empty()).unwrap_or_else(|| "No description available".to_owned());

    rsx! {
        div { class: "details",
            div { class: "details-section",
                div { class: "details-heading", "Description" }
                pre { class: "details-text", "{description}" }
            }
        }
    }
}
