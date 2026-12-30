mod details;
mod export;
mod filter;
mod list;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use iced::alignment::{Horizontal, Vertical};
use iced::futures::channel::mpsc;
use iced::widget::{
    button, column, container, image as iced_image, row, rule,
    text, text_input, Id, Space,
};
use iced::{Element, Length, Size, Subscription, Task, Theme};
use codex::combat::{Body, Entity, Foe, Identity, Terms};
use tracing::info;

use foundry::common::context::GlobalContext;
use foundry::common::layout;
use codex::combat::Faction;
use foundry::systems::combat::NameBook;
use foundry::common::files::formats::SpriteSheet as CoreSpriteSheet;
use foundry::systems::combat::lens::{self, Lens, Pace};
use foundry::systems::combat::registry::{format_stat, Magnification, StatContext, STAT_ATK_CYCLE, STAT_ATTACK, STAT_CASH_DROP, STAT_DPS, STAT_HITPOINTS, STAT_KNOCKBACKS, STAT_RANGE, STAT_SPEED};
use foundry::systems::combat::RenderContext;
use foundry::domains::enemy::animation as enemy_animation;
use foundry::domains::enemy::scanner::{self, EnemyEntry};
use foundry::domains::enemy::EnemyDataState;
use foundry::domains::stage::peaks::Peaks;
use foundry::domains::settings::Settings;
use foundry::systems::loadout::Export;
use foundry::systems::treasure::Bonus;
use foundry::{Vfs, Vault};

use crate::systems::animation;
use crate::systems::combat::abilities as combat_abilities;
use crate::systems::combat::dials;
use crate::app::state::{AnimState, AppState, EnemyListState};
use crate::app::theme;
use crate::common::CustomAssets;
use crate::common::SpriteSheet;
use crate::systems::combat::enemy_filter::Art;
use crate::common::header_icon::{self, HeaderIcon};
use crate::editor;
use crate::widget::{cell_body, cell_input, fitted_badge, grid_frames, grid_header, grid_value, header_cell, name_box, popup, roster_list, sideways, statblock_export, status, unit_id, Tag, IDENTITY_LEAD, TAB_GAP, TAB_WIDTH};

const HEADER_BUTTON_WIDTH: f32 = TAB_WIDTH;
const HEADER_BUTTON_HEIGHT: f32 = 26.0;
const HEADER_BUTTON_TOP_PADDING: f32 = 5.0;
const ACTION_RULE_GAP: f32 = layout::RULE_GAP;
const MOST_LABEL: &str = "Max";
const UNSEEN: &str = "None";
const DETAIL_RULE_HEIGHT: f32 = 96.0;
const DIALS_GAP: f32 = 6.0;
const ICON_BOX_WIDTH: f32 = layout::ICON_WIDTH;
const ICON_BOX_HEIGHT: f32 = layout::ICON_HEIGHT;
const APPEARANCES_TEXT_SIZE: f32 = 12.0;
const EMPTY_CAT_ICON: &str = "uni.png";

fn animation_preload(state: &mut animation::State, enemy: &EnemyEntry, vfs: &Vfs, anim_state: &AnimState) -> Task<Message> {
    let key = enemy_animation::set_id(enemy);

    state.preload(&key, || enemy_animation::motions(enemy, vfs), anim_state).map(Message::Animation)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    Abilities,
    Details,
    Animation,
}

#[derive(Clone)]
pub enum Message {
    AnimationTick,
    SheetsCheck,
    ScanProgress(u64, usize, usize),
    Loaded(u64, Vec<EnemyEntry>, Option<u64>, HashSet<Identity>),
    Img015Loaded(u64, usize, Option<CoreSpriteSheet>),
    SearchChanged(String),
    SelectEnemy(u32),
    JumpToEnemyMagnified(u32, String),
    SelectTab(DetailTab),
    ToggleOrigin(bool),
    ToggleParts(bool),
    ToggleWorld(bool),
    ToggleCombat(bool),
    MagnificationChanged(String),
    NavigateAppearances(u32),
    List(list::Message),
    Filter(filter::Message),
    Export(statblock_export::Message),
    Animation(animation::Message),
    Dials(dials::Message),
    ToggleVersus,
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AnimationTick => write!(f, "AnimationTick"),
            Self::SheetsCheck => write!(f, "SheetsCheck"),
            Self::ScanProgress(_, done, total) => write!(f, "ScanProgress({}/{})", done, total),
            Self::Loaded(_, enemies, _, _) => write!(f, "Loaded({})", enemies.len()),
            Self::Img015Loaded(_, i, _) => write!(f, "Img015Loaded({})", i),
            Self::SearchChanged(s) => write!(f, "SearchChanged({})", s),
            Self::SelectEnemy(id) => write!(f, "SelectEnemy({})", id),
            Self::JumpToEnemyMagnified(id, mag_input) => write!(f, "JumpToEnemyMagnified({}, {})", id, mag_input),
            Self::SelectTab(t) => write!(f, "SelectTab({:?})", t),
            Self::ToggleOrigin(b) => write!(f, "ToggleOrigin({})", b),
            Self::ToggleParts(b) => write!(f, "ToggleParts({})", b),
            Self::ToggleWorld(b) => write!(f, "ToggleWorld({})", b),
            Self::ToggleCombat(b) => write!(f, "ToggleCombat({})", b),
            Self::MagnificationChanged(s) => write!(f, "MagnificationChanged({})", s),
            Self::NavigateAppearances(id) => write!(f, "NavigateAppearances({})", id),
            Self::List(msg) => write!(f, "List({:?})", msg),
            Self::Filter(msg) => write!(f, "Filter({:?})", msg),
            Self::Export(msg) => write!(f, "Export({:?})", msg),
            Self::Animation(msg) => write!(f, "Animation({:?})", msg),
            Self::Dials(msg) => write!(f, "Dials({:?})", msg),
            Self::ToggleVersus => write!(f, "ToggleVersus"),
        }
    }
}

pub struct EnemyState {
    pub data: EnemyDataState,
    pub selected_enemy: Option<u32>,
    pub selected_tab: DetailTab,
    pub search_query: String,

    pub mag_input: String,
    pub magnification: Magnification,
    peaks: Peaks,
    target: Body,
    surveyed: bool,
    peak: Option<Tag>,
    peaked: Option<u32>,

    img015_sheets: Vec<SpriteSheet>,
    sheet_generation: u64,
    scan_generation: u64,
    custom_assets: CustomAssets,

    dynamic_stats: RefCell<Option<(u32, Option<Entity>)>>,
    header_icon_cache: header_icon::Cache,
    header_icon_dummy: HeaderIcon,

    scan_progress: Option<(usize, usize)>,
    hydrating: bool,
    cached_key: Option<u64>,

    list: list::State,
    filter: filter::State,
    abilities: combat_abilities::State,
    dials: dials::State,
    versus: bool,
    export: statblock_export::State,
    animation: animation::State,
}

impl Default for EnemyState {
    fn default() -> Self {
        let header_icon_dummy = HeaderIcon::dummy();

        Self {
            data: EnemyDataState::default(),
            selected_enemy: None,
            selected_tab: DetailTab::Abilities,
            search_query: String::new(),
            mag_input: Magnification::default().marked(),
            magnification: Magnification::default(),
            peaks: Peaks::default(),
            target: Body::default(),
            surveyed: false,
            peak: None,
            peaked: None,

            img015_sheets: Vec::new(),
            sheet_generation: 0,
            scan_generation: 0,
            custom_assets: CustomAssets::new(),

            dynamic_stats: RefCell::new(None),
            header_icon_cache: RefCell::new(HashMap::new()),
            header_icon_dummy,

            scan_progress: None,
            hydrating: false,
            cached_key: None,

            list: list::State::default(),
            filter: filter::State::default(),
            abilities: combat_abilities::State::default(),
            dials: dials::State::default(),
            versus: false,
            export: statblock_export::State::new("Enemy"),
            animation: animation::State::with_popup(popup::Kind::EnemyAnimationExport),
        }
    }
}

impl EnemyState {
    pub(crate) fn list_scrollable_id() -> Id {
        list::State::scrollable_id()
    }

    pub(crate) fn list_scroll_offset(&self) -> f32 {
        self.list.scroll_offset()
    }

    pub(crate) fn restore_state(&mut self, state: &EnemyListState) {
        self.list.set_scroll_offset(state.list_scroll_offset);
        self.selected_enemy = state.selected_enemy;
        self.search_query = state.search_query.clone();
        self.versus = state.versus;
        self.export.choose(state.export_action, state.export_format);
    }

    pub(crate) fn sync_state(&self, state: &mut EnemyListState) {
        state.list_scroll_offset = self.list.scroll_offset();
        state.selected_enemy = self.selected_enemy;
        state.versus = self.versus;
        (state.export_action, state.export_format) = self.export.choice();

        if state.search_query != self.search_query {
            state.search_query = self.search_query.clone();
        }
    }

    fn dynamic_stats(&self, id: u32, vault: &Vault, show_invalid: bool) -> Option<Entity> {
        if let Some((cached_id, stats)) = self.dynamic_stats.borrow().as_ref()
            && *cached_id == id
        {
            return stats.clone();
        }

        let stats = scanner::scan_single(id, vault, show_invalid).map(|entry| entry.stats);
        *self.dynamic_stats.borrow_mut() = Some((id, stats.clone()));
        stats
    }

    pub(crate) fn invalidate_assets(&mut self, icons: &HashSet<u32>, data: &HashSet<u32>, vault: &Vault, show_invalid: bool) {
        self.dynamic_stats.replace(None);
        self.animation.invalidate_paths();

        let mut dropped: Vec<u32> = Vec::new();
        let mut restored: Vec<EnemyEntry> = Vec::new();

        for id in icons {
            self.list.forget(*id);
        }

        for id in icons.union(data).copied() {
            let Some(index) = self.data.enemies.iter().position(|entry| entry.id == id) else {
                restored.extend(scanner::scan_single(id, vault, show_invalid));
                continue;
            };

            if data.contains(&id) {
                if let Some(entry) = scanner::scan_single(id, vault, show_invalid) {
                    self.data.enemies[index] = entry;
                } else {
                    dropped.push(id);
                }

                continue;
            }

            if !scanner::revalidate(&vault.vfs, &mut self.data.enemies[index], show_invalid) {
                dropped.push(id);
            }
        }

        if !dropped.is_empty() {
            info!(count = dropped.len(), "Dropping enemies that no longer have a listable icon");
            self.data.enemies.retain(|entry| !dropped.contains(&entry.id));
        }

        for entry in restored {
            info!(id = entry.id, "Restoring an enemy that became listable again");

            let at = self.data.enemies.partition_point(|existing| existing.id < entry.id);
            self.data.enemies.insert(at, entry);
        }

        scanner::fit_ids(&mut self.data.enemies, vault);
        self.header_icon_cache.borrow_mut().clear();
        self.list.refresh(&self.data.enemies, &self.search_query, &self.filter.filter_state);

        if !data.is_empty() {
            self.write_peak();
        }
    }

    pub(crate) fn set_treasure(&mut self, treasure: Bonus) {
        self.list.set_treasure(treasure);
        self.list.refresh(&self.data.enemies, &self.search_query, &self.filter.filter_state);
    }

    pub(crate) fn reload_selected(&mut self, vault: &Vault, show_invalid: bool) {
        let Some(id) = self.selected_enemy else { return; };
        let Some(index) = self.data.enemies.iter().position(|entry| entry.id == id) else { return; };
        let Some(entry) = scanner::scan_single(id, vault, show_invalid) else { return; };

        self.data.enemies[index] = entry;
        self.write_peak();
    }

    pub(crate) fn aim(&mut self, target: Body) {
        self.target = target;
    }

    pub(crate) fn adopt_peaks(&mut self, peaks: &Peaks) {
        self.peaks.clone_from(peaks);
        self.surveyed = true;
        self.write_peak();
    }

    fn write_peak(&mut self) {
        let shown = self.selected_enemy.and_then(|id| self.data.enemies.iter().find(|entry| entry.id == id));

        self.peaked = self.selected_enemy;
        self.peak = shown.filter(|_| self.surveyed).map(|entry| {
            let most = self.peaks.of(entry.id).map_or_else(|| UNSEEN.to_owned(), |peak| peak.folded(&entry.stats).marked());

            Tag::fitted(MOST_LABEL, most)
        });
    }

    pub fn set_indexing(&mut self, hydrating: bool) {
        self.scan_progress = Some((0, 0));
        self.hydrating = hydrating;
    }

    pub(crate) fn clear_indexing(&mut self) {
        self.scan_progress = None;
    }

    pub fn icon_stream(&mut self) -> Task<Message> {
        self.list.result_stream().map(Message::List)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        if self.selected_tab != DetailTab::Animation {
            return Subscription::none();
        }

        iced::time::every(self.animation.pace()).map(|_| Message::AnimationTick)
    }

    pub fn start_load(&mut self, settings: &Settings, vault: &Arc<Vault>, active_mod: Option<String>, cached: bool) -> Task<Message> {
        info!(cached, "Triggering enemy load");
        let config = settings.scanner_config(active_mod);
        let scan_store = Arc::clone(vault);
        let (tx, rx) = mpsc::unbounded();

        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;

        thread::spawn(move || {
            if cached && let Some((key, enemies)) = scanner::hydrate() {
                let available = filter::State::available(&enemies);
                let _ = tx.unbounded_send(Message::Loaded(generation, enemies, Some(key), available));
                return;
            }

            let scan = scanner::load(config, scan_store, |done, total| {
                let _ = tx.unbounded_send(Message::ScanProgress(generation, done, total));
            });

            let payload = scan.key.and_then(|key| scanner::payload(key, &scan.data));
            let available = filter::State::available(&scan.data);
            let _ = tx.unbounded_send(Message::Loaded(generation, scan.data, scan.key, available));

            if let Some(bytes) = payload {
                scanner::persist(&bytes);
            }
        });

        Task::batch([Task::stream(rx), self.check_sheets(&vault.vfs)])
    }

    pub fn rescan(&mut self, settings: &Settings, vault: &Arc<Vault>, active_mod: Option<String>) -> Task<Message> {
        info!("Rescanning enemies");
        self.clear_caches();
        self.start_load(settings, vault, active_mod, false)
    }

    pub(crate) fn cached_key(&self) -> Option<u64> {
        self.cached_key
    }

    pub(crate) fn clear_caches(&mut self) {
        self.dynamic_stats.replace(None);
        self.animation.invalidate_paths();
        self.sheet_generation = self.sheet_generation.wrapping_add(1);
        for sheet in &mut self.img015_sheets {
            sheet.mark_stale();
        }
        self.header_icon_cache.borrow_mut().clear();
    }

    pub(crate) fn relocalize(&mut self, vfs: &Vfs) -> Task<Message> {
        self.sheet_generation = self.sheet_generation.wrapping_add(1);

        for sheet in &mut self.img015_sheets {
            sheet.mark_stale();
        }

        self.check_sheets(vfs)
    }

    fn recut(&self) {
        self.abilities.clear_icons();
        self.filter.clear_icons();
    }

    fn check_sheets(&mut self, vfs: &Vfs) -> Task<Message> {
        let generation = self.sheet_generation;

        crate::common::img015::ensure_loaded(&mut self.img015_sheets, vfs, false)
            .map(move |(index, sheet)| Message::Img015Loaded(generation, index, sheet))
    }

    pub fn update(&mut self, message: Message, settings: &mut Settings, app_state: &mut AppState, global_ctx: GlobalContext<'_>) -> Task<Message> {
        let task = self.update_inner(message, settings, app_state, global_ctx);

        if self.peaked != self.selected_enemy {
            self.write_peak();
        }

        self.list.refresh(&self.data.enemies, &self.search_query, &self.filter.filter_state);

        Task::batch([task, self.list.take_scroll()])
    }

    fn update_inner(&mut self, message: Message, settings: &mut Settings, app_state: &mut AppState, global_ctx: GlobalContext<'_>) -> Task<Message> {
        match message {
            Message::SheetsCheck => self.check_sheets(&global_ctx.vault.vfs),
            Message::Img015Loaded(generation, index, sheet) => {
                if generation == self.sheet_generation
                    && let Some(slot) = self.img015_sheets.get_mut(index)
                {
                    slot.apply(sheet);
                    self.recut();
                }
                Task::none()
            }
            Message::ScanProgress(generation, done, total) => {
                if generation != self.scan_generation {
                    return Task::none();
                }

                if self.scan_progress.is_none_or(|(prev, _)| done > prev) {
                    self.scan_progress = Some((done, total));
                }
                Task::none()
            }
            Message::Loaded(generation, enemies, key, available) => {
                if generation != self.scan_generation {
                    return Task::none();
                }

                info!("Enemy load finished with {} entries", enemies.len());
                self.cached_key = key;
                self.scan_progress = None;
                self.list.invalidate();
                self.header_icon_cache.borrow_mut().clear();
                self.data.enemies = enemies;
                self.write_peak();
                let filter_task = self.filter.refresh_available(available).map(Message::Filter);
                let preload_task = match self.selected_enemy.and_then(|id| self.data.enemies.iter().find(|e| e.id == id)) {
                    Some(enemy) => {
                        if self.selected_tab != DetailTab::Animation {
                            self.animation.clear();
                        }
                        animation_preload(&mut self.animation, enemy, &global_ctx.vault.vfs, &app_state.animation)
                    }
                    None => Task::none(),
                };

                Task::batch([filter_task, preload_task])
            }
            Message::AnimationTick => {
                let measuring = match self.selected_enemy.and_then(|id| self.data.enemies.iter().find(|e| e.id == id)) {
                    Some(enemy) => {
                        let vfs = &global_ctx.vault.vfs;
                        let key = enemy_animation::set_id(enemy);
                        self.animation.sync(&key, || enemy_animation::motions(enemy, vfs), settings, &app_state.animation)
                    }
                    None => Task::none(),
                };
                self.animation.tick();
                measuring.map(Message::Animation)
            }
            Message::SearchChanged(query) => {
                self.search_query = query;
                Task::none()
            }
            Message::SelectEnemy(id) => {
                if self.selected_enemy == Some(id) {
                    return Task::none();
                }

                self.selected_enemy = Some(id);
                self.mag_input = Magnification::default().marked();
                self.magnification = Magnification::default();
                self.animation.reset_playhead();

                info!("Selected enemy ID: {}", id);
                if self.selected_tab != DetailTab::Animation {
                    self.animation.clear();
                }
                match self.data.enemies.iter().find(|e| e.id == id) {
                    Some(enemy) => animation_preload(&mut self.animation, enemy, &global_ctx.vault.vfs, &app_state.animation),
                    None => Task::none(),
                }
            }
            Message::JumpToEnemyMagnified(id, mag_input) => {
                let select = self.update(Message::SelectEnemy(id), settings, app_state, global_ctx);
                let magnified = self.update(Message::MagnificationChanged(mag_input), settings, app_state, global_ctx);
                Task::batch([select, magnified])
            }
            Message::SelectTab(tab) => {
                self.selected_tab = tab;

                if tab == DetailTab::Animation {
                    return Task::batch([Task::done(Message::AnimationTick), self.export_scroll_task()]);
                }

                Task::none()
            }
            Message::ToggleOrigin(val) => {
                settings.animation.show_origin = val;
                Task::none()
            }
            Message::ToggleParts(val) => {
                settings.animation.show_rig = val;
                Task::none()
            }
            Message::ToggleWorld(val) => {
                settings.animation.show_world = val;
                Task::none()
            }
            Message::ToggleCombat(val) => {
                settings.animation.show_combat = val;
                Task::none()
            }
            Message::MagnificationChanged(input) => {
                if !Magnification::typable(&input) {
                    return Task::none();
                }

                self.magnification = Magnification::parse(&input);
                self.mag_input = input;
                Task::none()
            }
            Message::NavigateAppearances(_) => Task::none(),
            Message::List(msg) => {
                if let list::Message::Select(id) = msg {
                    return self.update(Message::SelectEnemy(id), settings, app_state, global_ctx);
                }

                self.list.update(msg);
                Task::none()
            }
            Message::Filter(msg) => {
                self.filter.update(msg);
                Task::none()
            }
            Message::Export(msg) => {
                let enemy = self.selected_enemy.and_then(|id| self.data.enemies.iter().find(|e| e.id == id));
                let ctx = enemy.map(|enemy| export::Ctx {
                    tab: self.selected_tab,
                    enemy,
                    magnification: self.magnification,
                    sheets: &self.img015_sheets,
                    global: global_ctx,
                    settings,
                    vault: global_ctx.vault,
                    lens: sighted(&self.dials, self.versus, &enemy.stats),
                    target: self.target,
                });

                self.export.update_output(msg, |picked| ctx.and_then(|ctx| export::output(ctx, picked))).map(Message::Export)
            }
            Message::Animation(msg) => self.animation.update(msg, settings, &mut app_state.animation).map(Message::Animation),
            Message::Dials(msg) => {
                self.dials.update(msg);
                Task::none()
            }
            Message::ToggleVersus => {
                self.versus = !self.versus;
                Task::none()
            }
        }
    }

    fn lens(&self, stats: &Entity) -> Lens {
        sighted(&self.dials, self.versus, stats)
    }

    pub(crate) fn animation_expanded(&self) -> bool {
        self.animation.is_expanded()
    }

    pub(crate) fn selected_motion(&self) -> Option<String> {
        self.animation.selected_label()
    }

    pub fn expanded_animation_view<'a>(&'a self, settings: &'a Settings, app_state: &'a AppState) -> Option<Element<'a, Message>> {
        self.animation.expanded_view(settings, &app_state.animation).map(|view| view.map(Message::Animation))
    }

    pub fn export_popup_open(&self) -> bool {
        self.animation.export_popup_open()
    }

    pub fn export_popup_visible(&self) -> bool {
        self.selected_tab == DetailTab::Animation
    }

    pub fn filter_popup_open(&self) -> bool {
        self.filter.filter_state.is_open
    }

    pub(crate) fn filter_art(&self) -> Art<'_> {
        self.filter.art(&self.img015_sheets, &self.custom_assets)
    }

    pub(crate) fn filter_scroll_task<M: 'static>(&self) -> Task<M> {
        self.filter.restore_scroll()
    }

    pub fn filter_popup_view<'a>(&'a self, window: Size, names: &'a NameBook) -> Option<Element<'a, Message>> {
        self.filter
            .filter_state
            .is_open
            .then(|| self.filter.view(&self.img015_sheets, &self.custom_assets, window, names).map(Message::Filter))
    }

    pub(crate) fn export_scroll_task<M: 'static>(&self) -> Task<M> {
        self.animation.export_scroll_task()
    }

    pub fn export_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.animation.export_popup_view(window).map(|view| view.map(Message::Animation))
    }

    pub fn view<'a>(&'a self, settings: &'a Settings, app_state: &'a AppState, global_ctx: GlobalContext<'a>) -> Element<'a, Message> {
        let sidebar = self.view_sidebar();
        let main_content = self.view_main_content(settings, app_state, global_ctx);

        let base_layout = row![sidebar, main_content]
            .width(Length::Fill)
            .height(Length::Fill);

        base_layout.into()
    }

    fn view_sidebar(&self) -> Element<'_, Message> {
        const FILTER_SEARCH_GAP: f32 = 4.0;
        const SEARCH_LIST_GAP: f32 = 8.0;

        let search_input = text_input("Search Enemy...", &self.search_query)
            .on_input(Message::SearchChanged)
            .padding(4)
            .size(13)
            .width(Length::Fill)
            .style(theme::rounded_input);

        let filter_button = button(theme::button_label("Filter").size(13))
            .on_press(Message::Filter(filter::Message::Toggle))
            .padding([4, 8])
            .width(Length::Fill)
            .style(move |t: &Theme, status| theme::toggle_button(t, status, self.filter.filter_state.is_active()));

        let enemy_list = self.list.view(&self.data.enemies, self.selected_enemy, self.is_indexing()).map(Message::List);

        let mut sidebar = column![
            filter_button,
            Space::new().height(Length::Fixed(FILTER_SEARCH_GAP)),
            search_input,
            Space::new().height(Length::Fixed(SEARCH_LIST_GAP)),
        ];

        sidebar = sidebar.push(enemy_list);

        container(
            sidebar
                .spacing(0)
                .height(Length::Fill)
        )
            .width(Length::Fixed(roster_list::LIST_WIDTH + 16.0))
            .height(Length::Fill)
            .padding(8)
            .style(theme::list_panel_container)
            .into()
    }

    fn is_indexing(&self) -> bool {
        self.scan_progress.is_some() && self.data.enemies.is_empty()
    }

    fn scan_status(&self) -> Option<Element<'_, Message>> {
        if !self.is_indexing() {
            return None;
        }

        let (done, total) = self.scan_progress?;

        if total == 0 {
            return Some(status(if self.hydrating { "Loading Enemies..." } else { "Indexing File System..." }, None));
        }

        Some(status("Scanning Enemies...", Some(format!("{} / {}", done, total))))
    }

    fn view_main_content<'a>(&'a self, settings: &'a Settings, app_state: &'a AppState, global_ctx: GlobalContext<'a>) -> Element<'a, Message> {
        if let Some(progress) = self.scan_status() {
            return progress;
        }

        let Some(selected_id) = self.selected_enemy else {
            return container(text("Select a Unit").size(24))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into();
        };

        let Some(enemy) = self.data.enemies.iter().find(|e| e.id == selected_id) else {
            return container(text("No Enemy Data"))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into();
        };

        let header = self.view_header(enemy, &global_ctx.vault.vfs, settings);

        let content = match self.selected_tab {
            DetailTab::Abilities => self.view_abilities(enemy, settings, global_ctx),
            DetailTab::Details => details::view(enemy),
            DetailTab::Animation => editor::target(
                self.animation.view(settings, &app_state.animation).map(Message::Animation),
                editor::Target::EnemyAnimation,
            ),
        };

        column![
            header,
            Space::new().height(Length::Fixed(8.0)),
            rule::horizontal(1),
            Space::new().height(Length::Fixed(8.0)),
            content
        ]
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(iced::Padding { top: 4.0, right: 16.0, bottom: 16.0, left: 16.0 })
            .into()
    }

    fn view_header<'a>(&'a self, enemy: &'a EnemyEntry, vfs: &Vfs, settings: &'a Settings) -> Element<'a, Message> {
        let mut tab_row = row![].spacing(TAB_GAP);
        let tabs = [
            (DetailTab::Abilities, "Abilities"),
            (DetailTab::Details, "Details"),
            (DetailTab::Animation, "Animation"),
        ];

        for (tab_enum, label) in tabs {
            let is_selected = self.selected_tab == tab_enum;

            let btn = button(theme::centered_text(label).size(12))
                .width(Length::Fixed(HEADER_BUTTON_WIDTH))
                .height(Length::Fixed(HEADER_BUTTON_HEIGHT))
                .on_press(Message::SelectTab(tab_enum))
                .style(move |t: &Theme, status| theme::header_toggle_button(t, status, is_selected, true));

            tab_row = tab_row.push(btn);
        }

        let ruled = || container(rule::vertical(1)).height(Length::Fixed(DETAIL_RULE_HEIGHT));
        let split = || Space::new().width(Length::Fixed(ACTION_RULE_GAP));

        let flow = match self.selected_tab {
            DetailTab::Abilities => row![
                self.magnify_cell(),
                split(),
                ruled(),
                split(),
                column![
                    self.dials.hits_card(&enemy.stats, !self.versus).map(Message::Dials),
                    self.dials.mode_card(!self.versus).map(Message::Dials),
                    dials::block_card(self.versus, Message::ToggleVersus),
                ].spacing(DIALS_GAP),
                split(),
                ruled(),
                split(),
                self.export.view_picked(&Export::ENEMY).map(Message::Export),
            ],
            DetailTab::Details => row![
                self.view_appearances_button(enemy.id),
                split(),
                ruled(),
                split(),
                self.export.view().map(Message::Export),
            ],
            DetailTab::Animation => row![
                animation::debug_toggles(settings, Message::ToggleOrigin, Message::ToggleParts, Message::ToggleWorld, Some(Message::ToggleCombat)),
            ],
        };

        let identity = row![self.view_enemy_icon(enemy, vfs), self.view_info_box(enemy)].spacing(layout::NAME_GAP).align_y(Vertical::Center);
        let split_flow = row![ruled(), sideways(flow.align_y(Vertical::Center))].spacing(ACTION_RULE_GAP).align_y(Vertical::Center);
        let detail_row = row![identity, Space::new().width(Length::Fixed(IDENTITY_LEAD)), split_flow].spacing(layout::HEADER_GAP).align_y(Vertical::Center);

        column![
            Space::new().height(Length::Fixed(HEADER_BUTTON_TOP_PADDING)),
            tab_row,
            Space::new().height(Length::Fixed(8.0)),
            rule::horizontal(1),
            Space::new().height(Length::Fixed(8.0)),
            detail_row,
        ].into()
    }

    fn view_appearances_button(&self, enemy_id: u32) -> Element<'_, Message> {
        let label = theme::centered_text("Appearances")
            .size(APPEARANCES_TEXT_SIZE)
            .width(Length::Fill)
            .height(Length::Fill);

        button(label)
            .width(Length::Fixed(statblock_export::ACTIONS_WIDTH))
            .height(Length::Fixed(statblock_export::ACTIONS_HEIGHT))
            .padding(0)
            .on_press(Message::NavigateAppearances(enemy_id))
            .style(theme::primary_button)
            .into()
    }

    fn view_enemy_icon(&self, enemy: &EnemyEntry, vfs: &Vfs) -> Element<'_, Message> {
        let icon = self.enemy_icon(enemy.icon_path.as_ref(), vfs);
        let (width, height) = icon.scale(ICON_BOX_WIDTH, ICON_BOX_HEIGHT);

        editor::target(
            container(
                iced_image(icon.handle)
                    .width(Length::Fixed(width))
                    .height(Length::Fixed(height))
            )
                .width(Length::Fixed(ICON_BOX_WIDTH))
                .height(Length::Fixed(ICON_BOX_HEIGHT))
                .align_x(Horizontal::Center)
                .align_y(Vertical::Bottom),
            editor::Target::EnemyIcon,
        )
    }

    fn enemy_icon(&self, path: Option<&PathBuf>, vfs: &Vfs) -> HeaderIcon {
        if let Some(path) = path
            && let Some(icon) = header_icon::load(&self.header_icon_cache, &vfs.source(path))
        {
            return icon;
        }

        vfs.find(EMPTY_CAT_ICON)
            .and_then(|fallback| header_icon::load(&self.header_icon_cache, &vfs.source(&fallback)))
            .unwrap_or_else(|| self.header_icon_dummy.clone())
    }


    fn view_info_box<'a>(&'a self, enemy: &'a EnemyEntry) -> Element<'a, Message> {
        let disp_name = enemy.display_name();

        column![
            editor::target(name_box(disp_name, layout::NAME_WIDTH, layout::NAME_HEIGHT, layout::NAME_WRAP), editor::Target::EnemyName),
            unit_id(enemy.id_str()),
        ].spacing(0).into()
    }

    fn magnify_cell(&self) -> Element<'_, Message> {
        let field = cell_input("100%", &self.mag_input, Message::MagnificationChanged).width(Length::Fixed(layout::ORB_ROOM));

        header_cell("Magnify", cell_body(field, self.peak.as_ref().map(|peak| fitted_badge(MOST_LABEL, peak))))
    }

    fn view_abilities<'a>(&'a self, enemy: &'a EnemyEntry, settings: &'a Settings, global_ctx: GlobalContext<'a>) -> Element<'a, Message> {
        let dynamic_entry = self.dynamic_stats(enemy.id, global_ctx.vault, settings.show_invalid_enemies());
        let stats = dynamic_entry.as_ref().unwrap_or(&enemy.stats);

        let enemy_ctx = RenderContext::enemy(global_ctx, stats, self.magnification);
        let stat_ctx = StatContext::enemy(stats, enemy.atk_anim_frames, self.magnification, global_ctx.treasure);
        let groups = lens::plain(&enemy_ctx, Pace::of(&stat_ctx), self.lens(stats));

        editor::target(
            column![
                self.view_stats(enemy, stats, global_ctx),
                Space::new().height(Length::Fixed(8.0)),
                self.abilities.view(groups, Faction::Enemy, None, &self.img015_sheets, &self.custom_assets, |items, layout| {
                    self.abilities.ability_list(items, &self.img015_sheets, &self.custom_assets, layout, Faction::Enemy)
                })
            ]
                .width(Length::Fill)
                .height(Length::Fill),
            editor::Target::EnemyAttributes,
        )
    }

    fn view_stats(&self, enemy: &EnemyEntry, stats: &Entity, global_ctx: GlobalContext<'_>) -> Element<'_, Message> {
        let stat_ctx = StatContext::enemy(stats, enemy.atk_anim_frames, self.magnification, global_ctx.treasure);
        let measured = lens::measure(&stat_ctx, &lens::rules(&global_ctx), Foe::default(), Terms::default(), self.lens(stats));

        let atk_str = lens::rate(measured.attack);
        let dps_str = lens::rate(measured.dps);
        let range_str = format_stat(&STAT_RANGE, &stat_ctx);
        let cash_str = format_stat(&STAT_CASH_DROP, &stat_ctx);
        let hp_str = format_stat(&STAT_HITPOINTS, &stat_ctx);
        let kb_str = format_stat(&STAT_KNOCKBACKS, &stat_ctx);
        let speed_str = format_stat(&STAT_SPEED, &stat_ctx);

        let cycle = (STAT_ATK_CYCLE.get_value)(&stat_ctx);

        let header_row = row![
            grid_header(STAT_ATTACK.display_name),
            grid_header(STAT_DPS.display_name),
            grid_header(STAT_RANGE.display_name),
            grid_header(STAT_ATK_CYCLE.display_name),
        ].spacing(4);

        let value_row = row![
            grid_value(STAT_ATTACK.display_name, &atk_str),
            grid_value(STAT_DPS.display_name, &dps_str),
            grid_value(STAT_RANGE.display_name, &range_str),
            grid_frames(STAT_ATK_CYCLE.display_name, cycle),
        ].spacing(4);

        let header_row2 = row![
            grid_header(STAT_HITPOINTS.display_name),
            grid_header(STAT_KNOCKBACKS.display_name),
            grid_header(STAT_SPEED.display_name),
            grid_header(STAT_CASH_DROP.display_name),
        ].spacing(4);

        let value_row2 = row![
            grid_value(STAT_HITPOINTS.display_name, &hp_str),
            grid_value(STAT_KNOCKBACKS.display_name, &kb_str),
            grid_value(STAT_SPEED.display_name, &speed_str),
            grid_value(STAT_CASH_DROP.display_name, &cash_str),
        ].spacing(4);

        column![header_row, value_row, header_row2, value_row2].spacing(4).into()
    }
}

fn sighted(dials: &dials::State, versus: bool, stats: &Entity) -> Lens {
    lens::fitted(stats, Lens { versus, ..dials.lens(stats) })
}
