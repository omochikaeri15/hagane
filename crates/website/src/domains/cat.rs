pub(crate) mod abilities;
mod details;
mod filter;
pub(crate) mod icons;
pub(crate) mod list;
mod talents;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use dioxus::router::Navigator;

use codex::combat::orb::FIRST_FORM;
use codex::combat::{Entity, Foe, Switches, Worn};
use foundry::common::context::GlobalContext;
use foundry::domains::cat::filter::CatFilterState;
use foundry::domains::cat::game::stats::{get_final_stats, seeded_level};
use foundry::domains::cat::level;
use foundry::domains::cat::orbs::{self as orb, Shine};
use foundry::domains::cat::animation as cat_animation;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::cat::statblock::{self as cat_statblock, Subject};
use foundry::domains::cat::waiter::unitid;
use foundry::domains::sandbox::jailbreak::Grants;
use foundry::domains::settings::Settings;
use foundry::systems::combat::lens::{self, Lens};
use foundry::systems::loadout::{self, Export, Format};
use foundry::systems::treasure::Bonus;
use foundry::Vault;

use crate::app::{self, Route};
use crate::domains::studio::Unit;
use crate::platform::Platform;
use crate::platform::edit::{Aimed, Sight};
use crate::systems::catalog::{self, Load};
use crate::systems::context::{self, Shared};
use crate::systems::dials::{BlockToggle, Dials};
use crate::systems::export::{self, Shot, Statblock, Written};
use crate::systems::images::{self, Pictures};
use crate::systems::library::Library;
use crate::systems::menu::{self, Aim, Target};
use crate::systems::picture::Pic;
use crate::widget::{Drawer, HALTED, HEADER, Halted, HeaderCell, Hold, NameBox, Settled, Sideways, SplitBadge, Status};

pub(crate) use filter::FilterPopup;

const FORM_LABELS: [&str; 4] = ["Normal", "Evolved", "True", "Ultra"];
const LAST_CAT_KEY: &str = "last-cat";
const BLOCK_KEY: &str = "cat-block";
const EXPORT_ACTION_KEY: &str = "cat-export-action";
const EXPORT_FORMAT_KEY: &str = "cat-export-format";
const EMPTY_CAT_ICON: &str = "uni.png";
const LEVEL_TITLE: &str = "Level";
const MOST_LABEL: &str = "Max";
const TALENT_HISTORY_CAP: usize = 3;
const ULTRA_BUMP: i32 = 60;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum DetailTab {
    #[default]
    Abilities,
    Talents,
    Details,
    Animation,
}

const TABS: [(DetailTab, &str); 4] =
    [(DetailTab::Abilities, "Abilities"), (DetailTab::Talents, "Talents"), (DetailTab::Details, "Details"), (DetailTab::Animation, "Animation")];

#[derive(Clone, Copy)]
pub(crate) struct CatState {
    pub(crate) search: Signal<String>,
    pub(crate) filter: Signal<CatFilterState>,
    pub(crate) filter_open: Signal<bool>,
    pub(crate) form: Signal<usize>,
    pub(crate) tab: Signal<DetailTab>,
    pub(crate) level_input: Signal<String>,
    pub(crate) level: Signal<i32>,
    pub(crate) talent_levels: Signal<HashMap<u32, HashMap<u8, u8>>>,
    pub(crate) talent_inputs: Signal<HashMap<u8, String>>,
    pub(crate) talent_history: Signal<Vec<u32>>,
    pub(crate) expanded_groups: Signal<HashMap<(u32, u8), bool>>,
    pub(crate) conjure_expanded: Signal<HashMap<u32, bool>>,
    pub(crate) seeded_for: Signal<Option<u32>>,
    pub(crate) locked: bool,
    pub(crate) granted: Signal<Option<Rc<Grants>>>,
    pub(crate) treasure: Signal<Option<Bonus>>,
    pub(crate) versus: Signal<bool>,
    pub(crate) foe: Signal<Foe>,
    pub(crate) lens: Signal<Lens>,
    pub(crate) switches: Signal<Switches>,
    pub(crate) spirit: Signal<Switches>,
    pub(crate) orbs: Signal<Vec<Option<u32>>>,
    pub(crate) export_action: Signal<loadout::Action>,
    pub(crate) export_format: Signal<Export>,
    ultra_active: Signal<bool>,
    saved_level: Signal<Option<(i32, String)>>,
}

pub(crate) fn provide() -> CatState {
    provided(false)
}

pub(crate) fn provide_locked() -> CatState {
    provided(true)
}

fn provided(locked: bool) -> CatState {
    let platform = use_context::<Platform>();

    use_context_provider(|| CatState {
        search: Signal::new(String::new()),
        filter: Signal::new(CatFilterState::default()),
        filter_open: Signal::new(false),
        form: Signal::new(0),
        tab: Signal::new(DetailTab::Abilities),
        level_input: Signal::new(String::from("1")),
        level: Signal::new(1),
        talent_levels: Signal::new(HashMap::new()),
        talent_inputs: Signal::new(HashMap::new()),
        talent_history: Signal::new(Vec::new()),
        expanded_groups: Signal::new(HashMap::new()),
        conjure_expanded: Signal::new(HashMap::new()),
        seeded_for: Signal::new(None),
        locked,
        granted: Signal::new(None),
        treasure: Signal::new(None),
        versus: Signal::new(app::versus_block(&platform, BLOCK_KEY)),
        foe: Signal::new(Foe::default()),
        lens: Signal::new(Lens::default()),
        switches: Signal::new(Switches::default()),
        spirit: Signal::new(Switches::default()),
        orbs: Signal::new(Vec::new()),
        export_action: Signal::new(platform.host().recall(EXPORT_ACTION_KEY).and_then(|held| loadout::Action::named(&held)).unwrap_or_default()),
        export_format: Signal::new(platform.host().recall(EXPORT_FORMAT_KEY).and_then(|held| Export::named(&held)).unwrap_or_default()),
        ultra_active: Signal::new(false),
        saved_level: Signal::new(None),
    })
}

pub(crate) fn state() -> CatState {
    use_context::<CatState>()
}

impl CatState {
    fn clamped(&self, cat: &CatEntry) -> (usize, DetailTab) {
        let max_form = cat.forms.iter().rposition(|&exists| exists).unwrap_or(0);
        let current = (self.form)();
        let form = if current > max_form || !cat.forms.get(current).copied().unwrap_or(false) { max_form } else { current };
        let tab = (self.tab)();
        let tab = if tab == DetailTab::Talents && (form < 2 || cat.talent_data.is_none()) { DetailTab::Abilities } else { tab };

        (form, tab)
    }

    fn select(&mut self, cat: &CatEntry, settings: &Settings) {
        if (self.seeded_for)() == Some(cat.id) {
            return;
        }

        self.seeded_for.set(Some(cat.id));
        self.talent_inputs.write().clear();

        {
            let mut history = self.talent_history.write();

            history.retain(|held| *held != cat.id);
            history.push(cat.id);

            while history.len() > TALENT_HISTORY_CAP {
                let evicted = history.remove(0);

                self.talent_levels.write().remove(&evicted);
            }
        }

        let (level, input) = seeded_level(cat, settings);

        self.level.set(level);
        self.level_input.set(input);

        let (form, tab) = self.clamped(cat);

        self.form.set(form);
        self.tab.set(tab);
        self.ultra_active.set(false);
        self.saved_level.set(None);
        self.sync_ultra(cat, settings);
    }

    pub(crate) fn treasure_or(&self, fallback: Bonus) -> Bonus {
        (self.treasure)().unwrap_or(fallback)
    }

    pub(crate) fn worn(&self, cat: &CatEntry, form: usize, vault: &Vault) -> Vec<Worn> {
        if form < FIRST_FORM || self.granted.read().is_some() || *self.seeded_for.read() != Some(cat.id) {
            return Vec::new();
        }

        let count = vault.vds.cats.orb_slots(&vault.vfs).get(&cat.id).copied().unwrap_or(0);
        let doors = orb::open_slots(count, vault.vds.cats.orb_gates(&vault.vfs).get(&cat.id), *self.level.read());

        orb::worn(&vault.vds.cats.orbs(&vault.vfs), &vault.vds.cats.orb_masks(&vault.vfs), orb::picked(&self.orbs.read(), &doors))
    }

    pub(crate) fn orb_marks(&self, cat: &CatEntry, form: usize, globals: &Shared) -> Vec<(bool, Shine)> {
        let vault = globals.0.vault();
        let count = vault.vds.cats.orb_slots(&vault.vfs).get(&cat.id).copied().unwrap_or(0);
        let level = *self.level.read();
        let doors = orb::open_slots(count, vault.vds.cats.orb_gates(&vault.vfs).get(&cat.id), level);
        let worn = self.worn(cat, form, vault);
        let (lens, foe) = self.sight(cat, form);
        let levels = self.levels_for(cat.id);
        let talent_data = cat.talent_data.as_ref().filter(|_| self.talented(form));
        let treasure = self.treasure_or(globals.0.treasure);
        let bare = cat.stats.get(form).and_then(Option::as_ref).map(|base| get_final_stats(base, cat.curve.as_ref(), level, talent_data, Some(&levels), &treasure));

        (0..self.orbs.read().len())
            .map(|slot| {
                let shine = worn.iter().find(|held| held.slot == slot).zip(bare.as_ref()).map(|(held, stats)| orb::shine(stats, lens, foe, held)).unwrap_or_default();

                (!doors.get(slot).copied().unwrap_or(false), shine)
            })
            .collect()
    }

    pub(crate) fn sight(&self, cat: &CatEntry, form: usize) -> (Lens, Option<Foe>) {
        let on = *self.versus.read();

        (sighted(cat, form, Lens { switches: *self.switches.read(), spirit: *self.spirit.read(), versus: on, ..*self.lens.read() }), on.then(|| *self.foe.read()))
    }

    pub(crate) fn talented(&self, form: usize) -> bool {
        self.granted.read().is_some() || form >= 2
    }

    fn tabbed(&self, form: usize) -> bool {
        self.granted.read().is_none() && form >= 2
    }

    pub(crate) fn seed(&mut self, cat: &CatEntry, form: usize, level: &str, talents: &HashMap<u8, u8>, orbs: &[Option<u32>]) {
        self.seeded_for.set(Some(cat.id));
        self.orbs.set(orbs.to_vec());
        self.talent_inputs.write().clear();
        self.talent_levels.write().insert(cat.id, talents.clone());
        let caps = cat.unitbuy.level_caps().filter(|_| !self.locked);
        let input = level::capped(level, caps);

        self.level.set(level::total(&input, caps));
        self.level_input.set(input);
        self.form.set(form.min(cat.forms.len().saturating_sub(1)));
        self.tab.set(DetailTab::Abilities);
        self.ultra_active.set(false);
        self.saved_level.set(None);
    }

    pub(crate) fn set_form(&mut self, cat: &CatEntry, form: usize, settings: &Settings) {
        if self.locked {
            return;
        }

        self.form.set(form);

        if (self.tab)() == DetailTab::Talents && form < 2 {
            self.tab.set(DetailTab::Abilities);
        }

        self.sync_ultra(cat, settings);
    }

    pub(crate) fn set_level_input(&mut self, input: String, caps: Option<(u32, u32)>) {
        if self.locked || !level::typable(&input) {
            return;
        }

        let input = level::capped(&input, caps);

        self.level.set(level::total(&input, caps));
        self.level_input.set(input);
    }

    pub(crate) fn reclamp(&mut self, caps: Option<(u32, u32)>) {
        if self.locked {
            return;
        }

        let input = level::capped(&self.level_input.peek(), caps);
        let total = level::total(&input, caps);

        if *self.level_input.peek() != input {
            self.level_input.set(input);
        }

        if *self.level.peek() != total {
            self.level.set(total);
        }
    }

    pub(crate) fn levels_for(&self, id: u32) -> HashMap<u8, u8> {
        self.talent_levels.read().get(&id).cloned().unwrap_or_default()
    }

    pub(crate) fn set_talent_level(&mut self, cat: &CatEntry, index: u8, level: u8, settings: &Settings) {
        if self.locked {
            return;
        }

        self.talent_levels.write().entry(cat.id).or_default().insert(index, level);
        self.talent_inputs.write().remove(&index);
        self.sync_ultra(cat, settings);
    }

    pub(crate) fn set_talent_input(&mut self, cat: &CatEntry, index: u8, input: String, settings: &Settings) {
        if self.locked || !input.chars().all(|glyph| glyph.is_ascii_digit()) {
            return;
        }

        let max_level = cat.talent_data.as_ref().and_then(|data| data.groups.get(usize::from(index))).map_or(u8::MAX, |group| group.max_level.max(1));
        let trimmed = input.trim();
        let parsed = trimmed.parse::<u8>().ok();

        {
            let mut all = self.talent_levels.write();
            let levels = all.entry(cat.id).or_default();

            if let Some(parsed) = parsed {
                levels.insert(index, parsed.min(max_level));
            } else if trimmed.is_empty() {
                levels.insert(index, 0);
            }
        }

        let clamped = match parsed {
            Some(parsed) if parsed > max_level => max_level.to_string(),
            _ => input,
        };

        self.talent_inputs.write().insert(index, clamped);
        self.sync_ultra(cat, settings);
    }

    pub(crate) fn toggle_talents(&mut self, cat: &CatEntry, ultra: bool, settings: &Settings) {
        let Some(talent_data) = cat.talent_data.as_ref().filter(|_| !self.locked) else {
            return;
        };
        let levels = self.levels_for(cat.id);
        let availability = talents::toggle_availability(talent_data, Some(&levels));
        let has_enabled = if ultra { availability.has_ultra_enabled } else { availability.has_normal_enabled };

        {
            let mut all = self.talent_levels.write();
            let levels = all.entry(cat.id).or_default();
            let mut inputs = self.talent_inputs.write();

            for (index, group) in talent_data.groups.iter().enumerate() {
                let targeted = if ultra { group.limit == 1 } else { group.limit != 1 };

                if targeted {
                    let index = index as u8;

                    levels.insert(index, if has_enabled { 0 } else { group.max_level.max(1) });
                    inputs.remove(&index);
                }
            }
        }

        self.sync_ultra(cat, settings);
    }

    fn sync_ultra(&mut self, cat: &CatEntry, settings: &Settings) {
        let form = (self.form)();
        let levels = self.levels_for(cat.id);
        let mut ultra = form == 3;

        if form >= 2 && !ultra {
            ultra = match &cat.talent_data {
                Some(data) => data.groups.iter().enumerate().any(|(index, group)| group.limit == 1 && levels.get(&(index as u8)).is_some_and(|held| *held > 0)),
                None => levels.iter().any(|(index, held)| *index >= 5 && *held > 0),
            };
        }

        if !settings.cat_data.bump_ultra_60 {
            self.ultra_active.set(ultra);
            self.saved_level.set(None);
            return;
        }

        let active = (self.ultra_active)();

        if !active && ultra {
            self.saved_level.set(Some(((self.level)(), (self.level_input)())));

            if (self.level)() < ULTRA_BUMP {
                self.level.set(ULTRA_BUMP);
                self.level_input.set(ULTRA_BUMP.to_string());
            }
        } else if active
            && !ultra
            && let Some((saved_level, saved_input)) = self.saved_level.take()
        {
            let expected = if saved_level < ULTRA_BUMP { ULTRA_BUMP } else { saved_level };

            if (self.level)() == expected {
                self.level.set(saved_level);
                self.level_input.set(saved_input);
            }
        }

        self.ultra_active.set(ultra);
    }
}

pub(crate) struct Selected {
    pub(crate) cat: CatEntry,
    pub(crate) stats: Option<Arc<Vec<Entity>>>,
}

#[component]
pub(crate) fn Cats(segments: Vec<String>) -> Element {
    app::use_last_visited(LAST_CAT_KEY, &segments, |segments| Route::Cats { segments });

    rsx! {
        Browser { selected: Route::picked(&segments), form: Route::form_of(&segments) }
    }
}

#[component]
fn Browser(selected: Option<u32>, form: Option<usize>) -> Element {
    let platform = use_context::<Platform>();
    let library = use_context::<Library>();
    let catalogs = catalog::catalogs();
    let settings = context::settings();
    let mut state = state();
    let navigator = use_navigator();
    let mut seen: Signal<Option<(u32, Option<usize>)>> = use_signal(|| None);
    let rememberer = platform.clone();
    let mut roster_open = use_signal(|| selected.is_none() && app::last_visited(&rememberer, LAST_CAT_KEY).is_none());
    let visitor = platform.clone();

    use_effect(use_reactive!(|selected| roster_open.set(selected.is_none() && app::last_visited(&rememberer, LAST_CAT_KEY).is_none())));

    use_effect(use_reactive!(|(selected, form)| {
        let current = (state.form)();
        let applied = seen().map(|(id, _)| id);
        let (Some(id), Load::Ready(cats)) = (selected, catalogs.cats()) else {
            return;
        };

        if !cats.iter().any(|cat| cat.id == id) {
            app::forget_visit(&visitor, navigator, LAST_CAT_KEY, Route::Cats { segments: Vec::new() });

            return;
        }

        if applied != Some(id) {
            return;
        }

        let canonical = Route::cat_form(id, current);

        if form != Some(current) {
            navigator.replace(canonical.clone());
        }

        app::remember_visit(&visitor, LAST_CAT_KEY, &canonical);
    }));

    use_hook(move || {
        let config = settings.read().scanner_config(None);

        catalogs.load_cats(&platform, config.clone());
        catalogs.load_enemies(&platform, config);
    });

    let globals = context::globals();
    let load = catalogs.cats();
    let wide_class = if selected.is_some() { "browser showing-detail" } else { "browser" };

    if let Some(fault) = library.fault() {
        return rsx! { Halted { title: HALTED, detail: fault.to_string() } };
    }

    let (cats, scanning) = match &load {
        Load::Ready(cats) => (Some(Rc::clone(cats)), None),
        Load::Loading(progress) => (None, Some(*progress)),
        Load::Idle => (None, Some(crate::platform::Progress::default())),
        Load::Failed(fault) => {
            return rsx! { Halted { title: "Cats could not be loaded", detail: fault.to_string() } };
        }
    };
    let Some(globals) = globals else {
        let phase = library.phase();

        return rsx! { Status { title: phase.label.to_string(), detail: Library::described(&phase) } };
    };
    let Some(cats) = cats else {
        let detail = scanning.and_then(|progress| Library::detail(progress.done, progress.total));
        let title = if scanning.is_some_and(|progress| progress.scanning) { "Scanning Cats..." } else { "Loading Cats..." };

        return rsx! { Status { title, detail } };
    };
    let cat = selected.and_then(|id| cats.iter().find(|cat| cat.id == id).cloned());

    if let Some(cat) = &cat {
        state.select(cat, &settings.read());

        if *seen.peek() != Some((cat.id, form)) {
            seen.set(Some((cat.id, form)));

            if let Some(form) = form.filter(|&form| form != *state.form.peek() && cat.forms.get(form).copied().unwrap_or(false)) {
                state.set_form(cat, form, &settings.read());
            }
        }
    }

    rsx! {
        Settled { title: "Loading Cat Files...",
            div { class: "{wide_class}",
                Drawer { open: roster_open,
                    list::Roster { cats: list::Entries(Rc::clone(&cats)), selected }
                }
                div { class: "browser-main",
                    match cat {
                        Some(cat) => rsx! { Detail { cat: SelectedCat(Rc::new(cat)), globals: globals.clone() } },
                        None => rsx! { div { class: "pick-prompt", "Select a Unit" } },
                    }
                }
            }
        }
        FilterPopup { cats: list::Entries(cats), globals }
    }
}

fn subjected<R>(cat: &CatEntry, globals: &Shared, settings: Signal<Settings>, state: CatState, form: usize, act: impl FnOnce(Subject<'_>) -> R) -> R {
    let level_input = state.level_input.peek().clone();
    let granted = state.granted.peek().clone();
    let treasure = state.treasure.peek().unwrap_or(globals.0.treasure);
    let talent_levels = (granted.is_some() || form >= 2).then(|| state.levels_for(cat.id));
    let is_conjure_expanded = state.conjure_expanded.peek().get(&cat.id).copied().unwrap_or(settings.peek().cat_data.expand_spirit_details);
    let worn = state.worn(cat, form, globals.0.vault());

    act(Subject {
        cat,
        form,
        current_level: *state.level.peek(),
        level_input: &level_input,
        talent_levels: talent_levels.as_ref(),
        is_conjure_expanded,
        global: GlobalContext { treasure: &treasure, ..globals.0.context() },
        grants: granted.as_deref(),
        lens: sighted(cat, form, Lens { switches: *state.switches.peek(), spirit: *state.spirit.peek(), versus: *state.versus.peek(), ..*state.lens.peek() }),
        orbs: &worn,
    })
}

fn shot_request(cat: Rc<CatEntry>, globals: Shared, settings: Signal<Settings>, pictures: Pictures, state: CatState) -> Callback<(), Option<Shot>> {
    Callback::new(move |()| {
        let form = *state.form.peek();
        let tab = *state.tab.peek();
        let priority = settings.peek().general.language_priority.clone();

        if tab == DetailTab::Details {
            return Some(Shot::Details { data: cat_statblock::details(&cat, form, globals.0.context()), priority });
        }

        let sheets = icons::sheets(&pictures, &globals, icons::IMG015);
        let foe = state.versus.peek().then(|| *state.foe.peek()).unwrap_or_default();

        let graphed = tab == DetailTab::Abilities && *state.export_format.peek() == Export::Graph;

        subjected(&cat, &globals, settings, state, form, |subject| match tab {
            DetailTab::Talents => Some(Shot::Talents { data: cat_statblock::talents(subject)?, sheets, coins: icons::sheets(&pictures, &globals, icons::IMG022), priority }),
            _ if graphed => Some(Shot::Graph { data: cat_statblock::graph(subject, |_| foe)?, sheets, priority }),
            _ => Some(Shot::Stats(Box::new(Statblock { data: cat_statblock::build_against(subject, |_| foe)?, sheets, priority }))),
        })
    })
}

fn text_request(cat: Rc<CatEntry>, globals: Shared, settings: Signal<Settings>, state: CatState) -> Callback<Format, Option<Written>> {
    Callback::new(move |format: Format| {
        let form = *state.form.peek();
        let vault = globals.0.vault();
        let catalog = vault.vds.cats.orbs(&vault.vfs);
        let spoken = vault.vds.names.book(&vault.vfs, globals.0.context().localizable);
        let unit = subjected(&cat, &globals, settings, state, form, |subject| cat_statblock::loadout(&subject, &catalog, format, &spoken));

        Some(Written { body: loadout::text(&unit, format)?, file: loadout::file_name(&unit, format)? })
    })
}

fn sighted(cat: &CatEntry, form: usize, held: Lens) -> Lens {
    cat.stats.get(form).and_then(Option::as_ref).map_or_else(|| held.shown(), |stats| lens::fitted(stats, held))
}

#[derive(Clone)]
pub(crate) struct SelectedCat(pub(crate) Rc<CatEntry>);

impl PartialEq for SelectedCat {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
pub(crate) fn Detail(cat: SelectedCat, globals: Shared, #[props(default)] extra: Option<Element>) -> Element {
    let settings = context::settings();
    let mut state = state();
    let pictures = images::pictures();
    let cat = cat.0;
    let id = cat.id;
    let shared = globals.clone();
    let stats = use_memo(use_reactive!(|(id, shared)| unitid(&shared.0.vault().vfs, id as i32).map(Arc::new)));
    let form = (state.form)();
    let tab = (state.tab)();
    let sight = Sight { cat: Some(id), form: form as u32, ..Sight::default() };
    let aimed = move |aimed: Aimed| Target::Edit(aimed, sight.clone());
    let reached = match (state.locked, tab) {
        (true, _) => Vec::new(),
        (false, DetailTab::Abilities) => vec![aimed(Aimed::CatIcon), aimed(Aimed::CatBanners), aimed(Aimed::CatLevels), aimed(Aimed::CatForms), aimed(Aimed::CatAttributes)],
        (false, DetailTab::Talents) => vec![aimed(Aimed::CatIcon), aimed(Aimed::CatBanners), aimed(Aimed::CatLevels), aimed(Aimed::CatForms), aimed(Aimed::CatTalents)],
        (false, DetailTab::Details) => vec![aimed(Aimed::CatIcon), aimed(Aimed::CatBanners), aimed(Aimed::CatLevels), aimed(Aimed::CatForms), aimed(Aimed::CatExplanation), aimed(Aimed::CatCombos)],
        (false, DetailTab::Animation) => vec![Target::Animation(Unit::Cat(id, form), cat_animation::set_id(&cat, form)), aimed(Aimed::CatIcon), aimed(Aimed::CatBanners), aimed(Aimed::CatLevels), aimed(Aimed::CatForms)],
    };

    menu::reach(reached);

    let paged = menu::page();
    let warmer = use_context::<Platform>();
    let warm_for = Rc::clone(&cat);
    let warm_with = globals.clone();

    use_effect(use_reactive!(|(id, form)| {
        let _ = id;

        if let Some(files) = cat_animation::rig_files(&warm_for, form, &warm_with.0.vault().vfs) {
            spawn(warmer.host().warm(files.names().into_iter().map(Box::from).collect()));
        }
    }));

    let form_buttons = FORM_LABELS.iter().enumerate().map(|(index, label)| {
        let exists = cat.forms.get(index).copied().unwrap_or(false);
        let class = header_class(form == index, exists, true);
        let cat = Rc::clone(&cat);

        rsx! {
            button {
                key: "{index}",
                class: "{class}",
                disabled: !exists,
                onclick: move |_| state.set_form(&cat, index, &settings.read()),
                "{label}"
            }
        }
    });
    let tab_buttons = TABS.iter().map(|(which, label)| {
        let which = *which;
        let available = which != DetailTab::Talents || (state.tabbed(form) && cat.talent_data.is_some());
        let class = header_class(tab == which, available, false);

        rsx! {
            button {
                key: "{label}",
                class: "{class}",
                disabled: !available,
                onclick: move |_| state.tab.set(which),
                "{label}"
            }
        }
    });
    let icon = icon_url(&pictures, &globals, &cat, form);
    let name = cat.display_name(form);
    let id_text = cat.id_str(form);
    let name_size = HEADER;
    let shot = shot_request(Rc::clone(&cat), globals.clone(), settings, pictures.clone(), state);
    let text = text_request(Rc::clone(&cat), globals.clone(), settings, state);
    let picker = rsx! {
        div { class: "export-buttons",
            export::PageChoices { action: state.export_action, format: state.export_format, offered: &Export::CAT, action_key: EXPORT_ACTION_KEY, format_key: EXPORT_FORMAT_KEY }
            export::Generate { request: shot, text, action: state.export_action, format: state.export_format }
        }
    };
    let level_input = (state.level_input)();
    let caps = cat.unitbuy.level_caps();
    let dial_stats = cat.stats.get(form).cloned().flatten().unwrap_or_default();
    let versus_on = (state.versus)();

    use_effect(use_reactive!(|caps| {
        let mut state = state;

        state.reclamp(caps);
    }));
    let selected = Rc::new(Selected { cat: (*cat).clone(), stats: stats() });
    let most = caps.filter(|_| state.granted.read().is_none()).map(level::limit);
    let level_cell = rsx! {
        Aim { target: aimed(Aimed::CatLevels),
            HeaderCell { title: LEVEL_TITLE, paired: most.is_some(),
                input {
                    class: "input cell-input",
                    r#type: "text",
                    inputmode: "numeric",
                    value: "{level_input}",
                    readonly: state.locked,
                    oninput: move |event| state.set_level_input(event.value(), caps),
                }
                if let Some(most) = most {
                    SplitBadge { label: MOST_LABEL, value: most }
                }
            }
        }
    };

    rsx! {
        Hold { stamp: format!("{id}:{form}:{tab:?}"),
        div { class: if state.locked { "detail locked" } else { "detail" }, oncontextmenu: move |event| paged.call(event),
            div { class: "detail-header",
                div { class: "header-buttons",
                    div { class: "form-row", {form_buttons} }
                    div { class: "vrule" }
                    div { class: "tab-row", {tab_buttons} }
                }
                div { class: "rule" }
                div { class: "detail-row",
                    Aim { target: aimed(Aimed::CatIcon),
                        div { class: "icon-box",
                            if let Some(url) = icon {
                                Pic { url, alt: name.clone() }
                            }
                        }
                    }
                    div { class: "info-box",
                        Aim { target: aimed(Aimed::CatExplanation),
                            NameBox { name: name.clone(), width: name_size.0, height: name_size.1, wrap_width: name_size.2 }
                        }
                        div { class: "id-text", "{id_text}" }
                    }
                    if tab != DetailTab::Talents || cat.talent_data.is_some() {
                        div { class: "vrule tall" }
                        Sideways { class: "header-scroll scroll", stamp: format!("{id}:{form}:{tab:?}"),
                            match tab {
                                DetailTab::Animation => rsx! { crate::systems::animation::DebugToggles {} },
                                DetailTab::Abilities => rsx! {
                                    {level_cell}
                                    if let Some(extra) = extra {
                                        div { class: "vrule tall snug" }
                                        {extra}
                                    }
                                    div { class: "vrule tall snug" }
                                    div { class: "dials",
                                        Dials { stats: dial_stats, lens: state.lens, versus: versus_on, on_mode: move |()| { let (mut switches, mut spirit) = (state.switches, state.spirit); switches.set(Switches::default()); spirit.set(Switches::default()); } }
                                        BlockToggle { versus: state.versus, store: BLOCK_KEY }
                                    }
                                    div { class: "vrule tall snug" }
                                    {picker}
                                },
                                DetailTab::Details => rsx! { export::ExportButtons { request: shot } },
                                DetailTab::Talents => rsx! {
                                    {level_cell}
                                    div { class: "vrule tall snug" }
                                    talents::Header { cat: SelectedCat(Rc::clone(&cat)), globals: globals.clone() }
                                    div { class: "vrule tall snug" }
                                    export::ExportButtons { request: shot }
                                },
                            }
                        }
                    }
                }
                div { class: "rule" }
            }
            div { class: if tab == DetailTab::Animation { "detail-body viewing" } else { "detail-body" },
                    match tab {
                        DetailTab::Abilities => rsx! { Aim { target: aimed(Aimed::CatAttributes), abilities::Abilities { selected: Picked(Rc::clone(&selected)), globals: globals.clone() } } },
                        DetailTab::Talents => rsx! { Aim { target: aimed(Aimed::CatTalents), talents::Talents { selected: Picked(Rc::clone(&selected)), globals: globals.clone() } } },
                        DetailTab::Details => rsx! { Aim { target: aimed(Aimed::CatExplanation), details::Details { cat: SelectedCat(Rc::clone(&cat)), globals: globals.clone() } } },
                        DetailTab::Animation => rsx! {
                            Aim { target: Target::Animation(Unit::Cat(id, form), cat_animation::set_id(&cat, form)),
                                crate::systems::animation::CatViewer { cat: SelectedCat(Rc::clone(&cat)), globals: globals.clone() }
                            }
                        },
                    }
            }
        }
        }
    }
}

#[derive(Clone)]
pub(crate) struct Picked(pub(crate) Rc<Selected>);

impl PartialEq for Picked {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

pub(crate) fn header_class(selected: bool, available: bool, square: bool) -> String {
    let mut class = String::from("btn btn-toggle btn-header header-btn");

    if square {
        class.push_str(" square");
    }

    if !available {
        class.push_str(" unavailable");
    } else if selected {
        class.push_str(" active");
    }

    class
}

fn icon_url(pictures: &Pictures, globals: &Shared, cat: &CatEntry, form: usize) -> Option<Rc<str>> {
    let vfs = &globals.0.vault().vfs;
    let path = cat.deploy_icon_paths.get(form).and_then(Option::as_ref);

    path.and_then(|path| pictures.trimmed(path))
        .or_else(|| vfs.find(EMPTY_CAT_ICON).and_then(|fallback| pictures.trimmed(&fallback)))
        .map(|sized| sized.url)
}

pub(crate) fn jump(navigator: &Navigator, id: u32, form: usize, mut state: CatState) {
    state.seeded_for.set(None);
    state.form.set(form);
    navigator.push(Route::cat(id));
}
