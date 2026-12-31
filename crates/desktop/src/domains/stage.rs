mod battleground;
mod continuation;
pub(crate) mod category;
mod crowns;
mod filter;
mod fixedlineup;
mod info;
pub(crate) mod list;
mod materials;
mod treasure;

use std::collections::HashSet;
use std::sync::Arc;
use std::thread;

use iced::futures::channel::mpsc;
use iced::widget::{button, column, container, opaque, row, scrollable, space, stack};
use iced::{Alignment, Element, Length, Padding, Size, Task};
use tracing::{debug, info, warn};

use foundry::common::context::GlobalContext;
use foundry::systems::combat::NameBook;
use foundry::domains::cat::scanner as cat_scanner;
use foundry::domains::enemy::scanner::{self as enemy_scanner, EnemyEntry};
use foundry::domains::settings::{Settings, SidebarBehavior};
use foundry::domains::stage::filter::enemy::EnemyFilter;
use foundry::domains::stage::filter::StageFilterState;
use foundry::domains::stage::peaks::Peaks;
use foundry::domains::stage::scanner::{self, StageBundle};
use foundry::domains::stage::sheet::{self, Savings, Subject};
use foundry::domains::stage::{fixedlineup as core_fixedlineup, GlobalMapId, GlobalStageId, StageDataState};
use foundry::systems::statblock::{StageFonts, build_stage_image, save_stage_to_disk};
use foundry::systems::treasure::Bonus;
use foundry::Vault;

use crate::app::state::StageListState;
use crate::app::theme;
use crate::common::fonts;
use crate::systems::combat::enemy_filter::Art;
use crate::widget::statblock_export::{self, Work};
use crate::widget::{slide, smooth_scroll, status, Slide};

pub(crate) use crowns::CROWN_GLYPH;

const SIDEBAR_PUSH_GAP: f32 = 10.0;
const SIDEBAR_PADDING: f32 = 15.0;
const TOGGLE_BUTTON_SIZE: f32 = 30.0;
const TOGGLE_BUTTON_GAP: f32 = 5.0;
const MIN_WINDOW_WIDTH: f32 = 800.0;
const CONTENT_PADDING: f32 = 40.0;
const CONTENT_TOP_PADDING: f32 = 3.0;
const CONTENT_SPACING: f32 = 20.0;
const DROP_TABLE_GAP: f32 = 15.0;

pub(super) const CONTENT_WIDTH: f32 = MIN_WINDOW_WIDTH - CONTENT_PADDING * 2.0;

#[derive(Clone)]
pub enum Message {
    ScanProgress(u64, usize, usize),
    Loaded(u64, Box<StageBundle>, Option<u64>),
    ToggleSidebar,
    SelectCrown(u8),
    ShowEnemyAppearances(u32),
    JumpToUnit(u32, usize, u16, u16),
    JumpToEnemy(u32, String),
    JumpToStage(GlobalStageId),
    List(list::Message),
    Filter(filter::Message),
    Export(statblock_export::Message),
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ScanProgress(_, done, total) => write!(f, "ScanProgress({}/{})", done, total),
            Self::Loaded(_, bundle, _) => write!(f, "Loaded({} maps, {} stages)", bundle.registry.maps.len(), bundle.registry.stages.len()),
            Self::ToggleSidebar => write!(f, "ToggleSidebar"),
            Self::SelectCrown(crown) => write!(f, "SelectCrown({})", crown),
            Self::ShowEnemyAppearances(id) => write!(f, "ShowEnemyAppearances({})", id),
            Self::JumpToUnit(id, form, level, plus_level) => write!(f, "JumpToUnit({}, {}, {}, {})", id, form, level, plus_level),
            Self::JumpToEnemy(id, mag_input) => write!(f, "JumpToEnemy({}, {})", id, mag_input),
            Self::JumpToStage(id) => write!(f, "JumpToStage({})", id.code()),
            Self::List(msg) => write!(f, "List({:?})", msg),
            Self::Filter(msg) => write!(f, "Filter({:?})", msg),
            Self::Export(msg) => write!(f, "Export({:?})", msg),
        }
    }
}

#[derive(Default)]
struct Reloaded {
    reshaped: bool,
    moved: bool,
}

pub struct State {
    pub data: StageDataState,
    pub is_sidebar_open: bool,
    pub selected_crown: u8,
    entered: bool,
    scan_progress: Option<(usize, usize)>,
    hydrating: bool,
    cached_key: Option<u64>,
    scan_generation: u64,
    bonus: Bonus,
    savings: Savings,
    filter: filter::State,
    list: list::State,
    info: info::State,
    materials: materials::State,
    treasure: treasure::State,
    continuation: continuation::State,
    fixedlineup: fixedlineup::State,
    battleground: battleground::State,
    export: statblock_export::State,
    peaks: Peaks,
    peaks_fresh: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            data: StageDataState::default(),
            is_sidebar_open: true,
            selected_crown: 0,
            entered: true,
            scan_progress: None,
            hydrating: false,
            cached_key: None,
            scan_generation: 0,
            bonus: Bonus::default(),
            savings: Savings::default(),
            filter: filter::State::default(),
            list: list::State::default(),
            info: info::State::default(),
            materials: materials::State::default(),
            treasure: treasure::State::default(),
            continuation: continuation::State::default(),
            fixedlineup: fixedlineup::State::default(),
            battleground: battleground::State::default(),
            export: statblock_export::State::new("Stage"),
            peaks: Peaks::default(),
            peaks_fresh: false,
        }
    }
}

impl State {
    pub(crate) fn invalidate_assets(&mut self, items: &HashSet<u32>, enemies: &HashSet<u32>, coarse: bool, vault: &Vault) {
        for id in items {
            self.treasure.forget(*id);
            self.materials.forget(*id);
        }

        for id in enemies {
            self.battleground.forget(*id);
        }

        if coarse {
            self.treasure.clear_orbs();
            self.info.clear_icons();
            self.continuation.clear_icons();
            self.fixedlineup.clear_icons();
        }

        self.refilter(vault);
    }

    fn refilter(&mut self, vault: &Vault) {
        self.list.invalidate_filter();
        self.list.refresh(&self.filter.filter_state, &self.data, vault, &self.bonus);
    }

    pub(crate) fn set_treasure(&mut self, treasure: Bonus, vault: &Vault) {
        if self.bonus == treasure {
            return;
        }

        self.bonus = treasure;
        self.refilter(vault);
    }

    pub(crate) fn reload_selected(&mut self, vault: &Vault, show_invalid: bool) {
        let Some(map_id) = self.data.selected_map.clone() else { return; };

        self.reload_maps(&[map_id], vault, show_invalid);
    }

    pub(crate) fn reload_maps(&mut self, maps: &[GlobalMapId], vault: &Vault, show_invalid: bool) {
        let mut reshaped = false;
        let mut moved = false;

        for map_id in maps {
            let reloaded = self.reload_map(map_id, vault, show_invalid);

            reshaped |= reloaded.reshaped;
            moved |= reloaded.moved;
        }

        if moved {
            self.survey_peaks();
        }

        if reshaped {
            self.list.invalidate();
            self.prune_selection();
            self.refilter(vault);
        }
    }

    fn survey_peaks(&mut self) {
        self.peaks = Peaks::survey(&self.data.registry);
        self.peaks_fresh = true;
    }

    pub(crate) fn fresh_peaks(&mut self) -> Option<&Peaks> {
        std::mem::take(&mut self.peaks_fresh).then_some(&self.peaks)
    }

    fn reload_map(&mut self, map_id: &GlobalMapId, vault: &Vault, show_invalid: bool) -> Reloaded {
        let Some(rebuilt) = scanner::scan_single(vault, &map_id.category, map_id.map, show_invalid) else { return Reloaded::default(); };

        let registry = &mut self.data.registry;
        let held = |id: &GlobalStageId| id.category == map_id.category && id.map == map_id.map;
        let before: HashSet<GlobalStageId> = registry.stages.keys().filter(|id| held(id)).cloned().collect();
        let moved = Peaks::over(registry.stages.iter().filter(|(id, _)| held(id)).map(|(_, stage)| stage)) != Peaks::over(rebuilt.stages.values());

        registry.stages.retain(|id, _| !held(id));
        registry.grounds.retain(|id, _| !held(id));
        registry.maps.remove(map_id);
        registry.addresses.remove(map_id);

        let reshaped = before.len() != rebuilt.stages.len() || rebuilt.stages.keys().any(|id| !before.contains(id));

        registry.maps.extend(rebuilt.maps);
        registry.stages.extend(rebuilt.stages);
        registry.grounds.extend(rebuilt.grounds);
        registry.addresses.extend(rebuilt.addresses);

        Reloaded { reshaped, moved }
    }

    pub fn set_indexing(&mut self, hydrating: bool) {
        self.scan_progress = Some((0, 0));
        self.hydrating = hydrating;
    }

    pub(crate) fn clear_indexing(&mut self) {
        self.scan_progress = None;
    }

    pub(crate) fn reveal(&mut self) {
        self.is_sidebar_open = true;
        self.filter.filter_state = Default::default();
    }

    pub(crate) fn conceal(&mut self) {
        self.is_sidebar_open = false;
    }

    pub(crate) fn enter(&mut self) {
        self.entered = true;
    }

    pub fn start_load(&mut self, settings: &Settings, vault: &Arc<Vault>, active_mod: Option<String>, cached: bool) -> Task<Message> {
        info!(cached, "Triggering stage load");
        let config = settings.scanner_config(active_mod);
        let vault = Arc::clone(vault);
        let (tx, rx) = mpsc::unbounded();

        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;

        thread::spawn(move || {
            if cached && let Some((key, bundle)) = scanner::hydrate() {
                scanner::warm(&vault);
                let _ = tx.unbounded_send(Message::Loaded(generation, Box::new(bundle), Some(key)));
                return;
            }

            let scan = scanner::load(config, vault, |done, total| {
                let _ = tx.unbounded_send(Message::ScanProgress(generation, done, total));
            });

            let payload = scan.key.and_then(|key| scanner::payload(key, &scan.data));
            let _ = tx.unbounded_send(Message::Loaded(generation, Box::new(scan.data), scan.key));

            if let Some(bytes) = payload {
                scanner::persist(&bytes);
            }
        });

        Task::stream(rx)
    }

    pub fn rescan(&mut self, settings: &Settings, vault: &Arc<Vault>, active_mod: Option<String>) -> Task<Message> {
        info!("Rescanning stages");
        self.clear_caches();
        self.start_load(settings, vault, active_mod, false)
    }

    pub(crate) fn cached_key(&self) -> Option<u64> {
        self.cached_key
    }

    pub(crate) fn clear_caches(&mut self) {
        self.info.clear_icons();
        self.fixedlineup.clear_icons();
        self.treasure.clear_icons();
        self.materials.clear_icons();
        self.continuation.clear_icons();
        self.battleground.clear_icons();
    }

    pub(crate) fn restore_state(&mut self, state: &StageListState) {
        self.data.selected_category = state.selected_category.clone();
        self.data.selected_map = state.selected_map.clone();
        self.data.selected_stage = state.selected_stage.clone();
        self.selected_crown = state.selected_crown;
    }

    pub(crate) fn sync_state(&self, state: &mut StageListState) {
        state.selected_crown = self.selected_crown;

        if state.selected_category != self.data.selected_category {
            state.selected_category = self.data.selected_category.clone();
        }
        if state.selected_map != self.data.selected_map {
            state.selected_map = self.data.selected_map.clone();
        }
        if state.selected_stage != self.data.selected_stage {
            state.selected_stage = self.data.selected_stage.clone();
        }
    }

    pub fn sync_enemies(&mut self, enemies: &[EnemyEntry], vault: &Vault) {
        self.data.sync_enemies(enemies);
        self.battleground.clear_icons();
        self.refilter(vault);
    }

    pub fn update(&mut self, message: Message, global_ctx: GlobalContext<'_>) -> Task<Message> {
        let task = match message {
            Message::ScanProgress(generation, done, total) => {
                if generation != self.scan_generation {
                    return Task::none();
                }

                if self.scan_progress.is_none_or(|(prev, _)| done > prev) {
                    self.scan_progress = Some((done, total));
                }
                Task::none()
            }
            Message::Loaded(generation, bundle, key) => {
                if generation != self.scan_generation {
                    return Task::none();
                }

                self.cached_key = key;
                info!("Stage load finished with {} maps and {} stages", bundle.registry.maps.len(), bundle.registry.stages.len());
                self.scan_progress = None;
                self.info.clear_icons();
                self.treasure.clear_icons();
                self.materials.clear_icons();
                self.continuation.clear_icons();
                self.fixedlineup.clear_icons();
                self.list.invalidate();
                self.data.registry = bundle.registry;
                self.survey_peaks();

                let dictionaries = bundle.dictionaries;
                self.data.enemy_name_registry = dictionaries.enemy_name_registry;
                self.data.drop_chara_registry = dictionaries.drop_chara_registry;
                self.data.unit_buy_registry = dictionaries.unit_buy_registry;
                self.data.cat_name_registry = dictionaries.cat_name_registry;
                self.data.lock_skip_registry = dictionaries.lock_skip_registry;
                self.data.scat_cpu_setting = dictionaries.scat_cpu_setting;
                self.prune_selection();
                self.clamp_crown();
                Task::none()
            }
            Message::ToggleSidebar => {
                self.is_sidebar_open = !self.is_sidebar_open;
                self.entered = false;
                Task::none()
            }
            Message::SelectCrown(crown) => {
                self.selected_crown = crown;
                Task::none()
            }
            Message::Export(msg) => {
                let (data, crown) = (&self.data, self.selected_crown);

                self.export.update_work(msg, || shot(data, crown, global_ctx)).map(Message::Export)
            }
            Message::ShowEnemyAppearances(id) => {
                self.is_sidebar_open = true;
                let filter = EnemyFilter { name_or_id: format!("{:0width$}", id, width = enemy_scanner::vault_width(global_ctx.vault)), ..Default::default() };
                self.filter.filter_state = StageFilterState { enemies: vec![filter], ..Default::default() };
                Task::none()
            }
            Message::JumpToUnit(..) => Task::none(),
            Message::JumpToEnemy(..) => Task::none(),
            Message::JumpToStage(id) => {
                if self.data.registry.stages.contains_key(&id) {
                    self.data.selected_category = Some(id.category.clone());
                    self.data.selected_map = Some(GlobalMapId { category: id.category.clone(), map: id.map });
                    self.data.selected_stage = Some(id);
                    self.clamp_crown();
                }

                Task::none()
            }
            Message::List(list::Message::ToggleFilter) => {
                self.filter.update(filter::Message::Toggle);
                Task::none()
            }
            Message::List(msg) => {
                self.list.update(msg, &mut self.data);
                self.clamp_crown();
                Task::none()
            }
            Message::Filter(msg) => {
                self.filter.update(msg);
                Task::none()
            }
        };

        self.list.refresh(&self.filter.filter_state, &self.data, global_ctx.vault, &self.bonus);
        self.refresh_summary(global_ctx);
        task
    }

    pub(crate) fn set_savings(&mut self, savings: Savings, global_ctx: GlobalContext<'_>) {
        if self.savings == savings {
            return;
        }

        self.savings = savings;
        self.refresh_summary(global_ctx);
    }

    pub(crate) fn refresh_summary(&mut self, global_ctx: GlobalContext<'_>) {
        let selected = self.data.selected_stage.as_ref().and_then(|id| self.data.registry.stages.get(id)).and_then(|stage| {
            let map_key = GlobalMapId { category: stage.category.clone(), map: stage.map_id };

            self.data.registry.maps.get(&map_key).map(|map| (stage, map))
        });

        self.battleground.refresh(selected, self.selected_crown, self.savings, &global_ctx);
        self.continuation.refresh(selected.map(|(stage, _)| stage), &self.data.registry.stages, &global_ctx.vault.vfs);
    }

    pub fn view<'a>(&'a self, settings: &Settings, global_ctx: GlobalContext<'a>, sandboxed: bool) -> Element<'a, Message> {
        let mut base = self.view_main_panel(global_ctx, sandboxed);

        if settings.stages.sidebar_behavior == SidebarBehavior::Push {
            let push_spacer = space()
                .width(Length::Fixed(self.sidebar_span() + SIDEBAR_PUSH_GAP))
                .height(Length::Fill);

            base = row![slide(push_spacer, self.is_sidebar_open, Slide::Left).snap(self.entered), base]
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        }

        let sidebar_overlay = self.view_sidebar_overlay();

        stack![base, sidebar_overlay]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    pub fn filter_popup_open(&self) -> bool {
        self.filter.filter_state.is_open
    }

    pub fn filter_popup_view<'a>(&'a self, window: Size, names: &'a NameBook) -> Option<Element<'a, Message>> {
        self.filter
            .filter_state
            .is_open
            .then(|| self.filter.view(window, names).map(Message::Filter))
    }

    pub(crate) fn attributes_popup_open(&self) -> bool {
        self.filter.attributes_open()
    }

    pub(crate) fn attributes_popup_view<'a>(&'a self, art: Art<'a>, window: Size, names: &'a NameBook) -> Option<Element<'a, Message>> {
        self.filter.attributes_view(art, window, names).map(|view| view.map(Message::Filter))
    }

    fn prune_selection(&mut self) {
        if self.data.selected_stage.as_ref().is_some_and(|id| !self.data.registry.stages.contains_key(id)) {
            warn!("Dropping restored stage selection missing from the rebuilt registry");
            self.data.selected_stage = None;
        }
        if self.data.selected_map.as_ref().is_some_and(|id| !self.data.registry.maps.contains_key(id)) {
            self.data.selected_map = None;
            self.data.selected_stage = None;
        }
        if self.data.selected_category.as_ref().is_some_and(|category| {
            !self.data.registry.maps.keys().any(|key| key.category == *category)
        }) {
            self.data.selected_category = None;
            self.data.selected_map = None;
            self.data.selected_stage = None;
        }
    }

    fn clamp_crown(&mut self) {
        let Some(stage) = self.data.selected_stage.as_ref().and_then(|id| self.data.registry.stages.get(id)) else {
            return;
        };

        if self.selected_crown >= stage.max_crowns {
            debug!(current = self.selected_crown, max = stage.max_crowns, "Resetting selected crown out of bounds");
            self.selected_crown = 0;
        }
    }

    pub(crate) fn sidebar_open(&self) -> bool {
        self.is_sidebar_open
    }

    fn sidebar_span(&self) -> f32 {
        list::sidebar_width(&self.data) + SIDEBAR_PADDING * 2.0
    }

    fn view_sidebar_overlay(&self) -> Element<'_, Message> {
        let arrow_text = if self.is_sidebar_open { "◀" } else { "▶" };
        let toggle_btn = button(theme::centered_text(arrow_text).font(fonts::MISC_SYMBOLS).size(16).width(Length::Fill).height(Length::Fill))
            .width(TOGGLE_BUTTON_SIZE)
            .height(TOGGLE_BUTTON_SIZE)
            .padding(0)
            .on_press(Message::ToggleSidebar)
            .style(theme::neutral_button);

        let toggle_container = container(toggle_btn)
            .padding(Padding { top: TOGGLE_BUTTON_GAP, left: TOGGLE_BUTTON_GAP, ..Padding::ZERO });

        let mut sidebar_content = column![].height(Length::Fill);

        sidebar_content = sidebar_content.push(self.list.view(&self.data, &self.filter.filter_state, self.is_indexing()).map(Message::List));

        let sidebar_panel = container(sidebar_content)
            .width(Length::Fixed(self.sidebar_span()))
            .height(Length::Fill)
            .padding(SIDEBAR_PADDING)
            .style(theme::left_sidebar_container);

        let layer = row![opaque(slide(sidebar_panel, self.is_sidebar_open, Slide::Left).snap(self.entered)), toggle_container]
            .height(Length::Fill)
            .align_y(Alignment::Start);

        container(layer)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_left(Length::Fill)
            .into()
    }

    fn is_indexing(&self) -> bool {
        self.scan_progress.is_some() && self.data.registry.stages.is_empty()
    }

    fn scan_status(&self) -> Option<Element<'_, Message>> {
        if !self.is_indexing() {
            return None;
        }

        let (done, total) = self.scan_progress?;

        if total == 0 {
            return Some(status(if self.hydrating { "Loading Stages..." } else { "Indexing File System..." }, None));
        }

        Some(status("Scanning Stages...", Some(format!("{} / {}", done, total))))
    }

    fn view_main_panel<'a>(&'a self, global_ctx: GlobalContext<'a>, sandboxed: bool) -> Element<'a, Message> {
        if let Some(progress) = self.scan_status() {
            return progress;
        }

        let Some(stage_id) = &self.data.selected_stage else {
            let label = if self.data.registry.stages.is_empty() {
                "No Stage Data"
            } else {
                "Select a stage to view details"
            };

            return container(theme::centered_text(label).size(16))
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into();
        };

        let Some(stage) = self.data.registry.stages.get(stage_id) else {
            warn!("Selected stage could not be located in registry");
            return space().into();
        };

        let map_key = GlobalMapId { category: stage.category.clone(), map: stage.map_id };
        let Some(map) = self.data.registry.maps.get(&map_key) else {
            warn!("Failed to locate parent map for stage view");
            return space().into();
        };

        let vfs = &global_ctx.vault.vfs;

        let mut content = column![]
            .spacing(CONTENT_SPACING)
            .padding(Padding {
                top: CONTENT_TOP_PADDING,
                right: CONTENT_PADDING,
                bottom: CONTENT_PADDING,
                left: CONTENT_PADDING,
            });

        let items = &global_ctx.vault.vds.items;
        let drops = treasure::Tables { vault: global_ctx.vault, names: global_ctx.names, drop_charas: &self.data.drop_chara_registry, unit_buys: &self.data.unit_buy_registry };

        content = content.push(self.info.view(stage, map, global_ctx.vault, &self.data, self.selected_crown, self.export.view_row().map(Message::Export)));

        if materials::has_drops(stage, map) {
            content = content.push(
                row![
                    self.materials.view(stage, map, self.selected_crown, items, vfs),
                    self.treasure.view(stage, drops),
                ]
                    .spacing(DROP_TABLE_GAP)
                    .align_y(Alignment::Start)
            );
        } else {
            content = content.push(self.treasure.view(stage, drops));
        }

        if let Some(continued) = self.continuation.view() {
            content = content.push(continued);
        }

        if let Some(preset) = stage.fixed_lineups.get(&self.selected_crown) {
            let resolved = core_fixedlineup::resolve_lineup(vfs, preset);
            content = content.push(self.fixedlineup.view(&resolved, preset, vfs, global_ctx.names, cat_scanner::vault_width(global_ctx.vault)));
        }

        content = content.push(self.battleground.view(stage, map, self.selected_crown, &self.data, global_ctx.treasure, sandboxed));

        smooth_scroll(
            scrollable(content)
                .width(Length::Fill)
                .height(Length::Fill)
        )
            .into()
    }
}

fn shot(data: &StageDataState, crown: u8, ctx: GlobalContext<'_>) -> Option<Work> {
    let stage = data.registry.stages.get(data.selected_stage.as_ref()?)?;
    let map = data.registry.maps.get(&GlobalMapId { category: stage.category.clone(), map: stage.map_id })?;
    let drawn = Arc::new(sheet::build(Subject {
        stage,
        map,
        stages: &data.registry.stages,
        crown,
        enemies: &data.enemy_registry,
        drop_charas: &data.drop_chara_registry,
        unit_buys: &data.unit_buy_registry,
        lock_skips: &data.lock_skip_registry,
        cpu: &data.scat_cpu_setting,
        ctx,
    }));
    let saved = Arc::clone(&drawn);

    Some(Work {
        draw: Box::new(move || build_stage_image(&drawn, &StageFonts::embedded())),
        save: Box::new(move |image| save_stage_to_disk(image, &saved).map(|_| ())),
    })
}
