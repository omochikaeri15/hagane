use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::alignment::{Horizontal, Vertical};
use iced::widget::image::Handle;
use arboard::Clipboard;
use iced::widget::{button, column, container, image as iced_image, mouse_area, pick_list, row, scrollable, sensor, stack, text, text_input, Column, Row, Space};
use iced::{mouse, Border, Color, Element, Font, Length, Padding, Point, Size, Task, Theme};
use image::RgbaImage;
use tracing::{debug, error, info};

use foundry::common::context::GlobalContext;
use foundry::systems::combat::NameBook;
use foundry::domains::cat::scanner::{self, CatEntry};
use foundry::domains::cat::game::stats::get_final_stats;
use foundry::systems::treasure::Bonus;
use foundry::domains::sandbox::base::Parts;
use foundry::domains::sandbox::loadout::{self as sheet, Sources};
use foundry::domains::sandbox::rules::Rules;
use foundry::domains::sandbox::{mount_of, Arrangement, Cell, Edge, Lineup, Member, Placed, Roster, BENCH_SLOTS, LINEUP_SLOTS};
use foundry::domains::settings::Settings;
use foundry::common::files::formats;
use foundry::systems::loadout::{self, Action, Format};
use foundry::systems::statblock::{self, LineupSheet};
use foundry::Vfs;
use foundry::Source;
use foundry::common::gfx::open_image;
use codex::combat::Entity;

use crate::app::state::AppState;
use crate::app::theme;
use crate::common::dialog;
use crate::common::feedback::{Slot as Confirm, CONFIRM_SHORT_LABEL, FAILURE_LABEL};
use crate::common::glyphs::{Clipper, Ruler};
use crate::common::header_icon;
use crate::common::SpriteSheet;
use crate::domains::cat::{self, Picked};
use crate::editor;
use crate::widget::statblock_export::copy_to_clipboard;
use crate::widget::{list_row, popup, roster_list, scrim, smooth_scroll, subsection};

use super::combos;

pub(super) const LIST_SCOPE: &str = "sandbox-cat-banner-list";
const BENCH_NOTE: &str = "Does not affect battle";

const UNIT_POPUP: popup::Spec = popup::Spec::new(popup::Kind::SandboxUnit, Size::new(760.0, 540.0));
const MANAGE_POPUP: popup::Spec = popup::Spec::new(popup::Kind::LineupManage, Size::new(348.0, 296.0));
const IMPORT_FILTER: &str = "Lineup";
const IMPORT_EXTENSIONS: [&str; 3] = ["yaml", "wikitext", "png"];
const PASTE_HINT: &str = "Paste...";
const IMPORTED_LABEL: &str = "Imported!";
const MANAGE_SPAN: f32 = 316.0;
const MANAGE_GAP: f32 = 8.0;
const MANAGE_PADDING: f32 = 16.0;
const SHARED_FORMATS: [Format; 3] = [Format::Image, Format::Yaml, Format::WikiText];
const MANAGE_WIDTH: f32 = (MANAGE_SPAN - MANAGE_GAP * (SHARED_FORMATS.len() as f32 - 1.0)) / SHARED_FORMATS.len() as f32;
pub(super) const RIPE: Duration = Duration::from_millis(160);
pub(super) const DOUBLE_CLICK: Duration = Duration::from_millis(400);
pub(super) const SLACK: f32 = 6.0;
const FIRST_TALENT_FORM: usize = 2;

pub(super) const LEFT_WIDTH: f32 = roster_list::LIST_WIDTH + 16.0;
pub(super) const RIGHT_WIDTH: f32 = LEFT_WIDTH;
pub(super) const PANEL_PADDING: f32 = 8.0;
pub(super) const SAVED_PADDING: [f32; 2] = [6.0, 8.0];
pub(super) const SAVED_GAP: f32 = 6.0;
const NAME_ROOM: f32 = RIGHT_WIDTH - (PANEL_PADDING + SAVED_PADDING[1]) * 2.0 - SAVED_GAP;
pub(super) const TOP_PAD: f32 = 10.0;
pub(super) const CARD_GAP: f32 = 10.0;
const COLUMNS: usize = 5;
const DECK_SHARE: f32 = 0.68;
const ACTIONS_HEIGHT: f32 = 34.0;
pub(super) const SMALLEST: f32 = 0.45;
const TEXT_FLOOR: f32 = 0.8;

pub(super) const LEVEL_SIZE: f32 = 11.0;
pub(super) const BADGE_SIZE: f32 = 12.0;
const COST_SIZE: f32 = 12.0;
const BARRED_SHADE: f32 = 0.6;
const ORB_SIZE: f32 = 26.0;
const COIN_SIZE: f32 = 18.0;
const ORB_STEP: f32 = 0.55;
const NP_ICON: &str = "gatyaitemD_07_f.png";
const BADGE_FILL: f32 = 0.62;
pub(super) const GHOST_ALPHA: f32 = 0.75;
const EMPTY_FILL: f32 = 0.07;
pub(super) const NAME_SIZE: f32 = 13.0;
const UNUSED_SIZE: f32 = 14.0;
const UNUSED_PADDING: [f32; 2] = [10.0, 16.0];
pub(super) const ECHO: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Metrics {
    pub(super) scale: f32,
    pad: f32,
    pub(super) cell_width: f32,
    pub(super) cell_height: f32,
    pub(super) gap: f32,
    header: f32,
    header_gap: f32,
    bench_gap: f32,
    bench_title: f32,
    bench_note: f32,
    actions: f32,
}

impl Metrics {
    pub(super) const FULL: Self = Self::at(1.0);

    pub(super) const fn with_actions(scale: f32) -> Self {
        Self { actions: ACTIONS_HEIGHT * scale, ..Self::at(scale) }
    }

    pub(super) const fn at(scale: f32) -> Self {
        Self {
            actions: 0.0,
            scale,
            pad: 12.0 * scale,
            cell_width: 110.0 * scale,
            cell_height: 85.0 * scale,
            gap: 6.0 * scale,
            header: 22.0 * scale,
            header_gap: 8.0 * scale,
            bench_gap: 10.0 * scale,
            bench_title: 18.0 * scale,
            bench_note: 14.0 * scale,
        }
    }

    fn fitting(area: Size) -> Self {
        Self::fit(area, Self::at)
    }

    pub(super) fn fitting_actions(area: Size) -> Self {
        Self::fit(area, Self::with_actions)
    }

    fn fit(area: Size, sized: fn(f32) -> Self) -> Self {
        let full = sized(1.0);

        if area.width <= 0.0 || area.height <= 0.0 {
            return full;
        }

        let across = (area.width - LEFT_WIDTH - RIGHT_WIDTH - CARD_GAP * 2.0) / full.deck_width();
        let down = area.height * DECK_SHARE / full.deck_height();

        sized(across.min(down).clamp(SMALLEST, 1.0))
    }

    pub(super) fn landing(&self, at: Point) -> Landing {
        let on_card = (0.0..self.deck_width()).contains(&at.x) && (0.0..self.deck_height()).contains(&at.y);

        if !on_card {
            return Landing::Off;
        }

        let half = self.gap / 2.0;
        let across = at.x - self.pad + half;
        let pitch = self.cell_width + self.gap;

        if !(0.0..pitch * COLUMNS as f32).contains(&across) {
            return Landing::Card;
        }

        let column = (across / pitch) as usize;
        let offset = across - column as f32 * pitch;
        let edge = if offset < pitch / 2.0 { Edge::Before } else { Edge::After };
        let fall = self.cell_height + self.gap;
        let bench = at.y - self.bench_top() + half;

        if (0.0..fall).contains(&bench) {
            return Landing::Cell(Cell::Bench(column), edge);
        }

        let grid = at.y - self.grid_top() + half;
        let lines = LINEUP_SLOTS / COLUMNS;

        if !(0.0..fall * lines as f32).contains(&grid) {
            return Landing::Card;
        }

        let line = (grid / fall) as usize;

        Landing::Cell(Cell::Slot(line * COLUMNS + column), edge)
    }

    pub(super) fn grid_width(&self) -> f32 {
        self.cell_width * COLUMNS as f32 + self.gap * (COLUMNS as f32 - 1.0)
    }

    pub(super) fn deck_width(&self) -> f32 {
        self.grid_width() + self.pad * 2.0
    }

    fn grid_top(&self) -> f32 {
        self.pad + self.header + self.header_gap + self.actions
    }

    fn bench_top(&self) -> f32 {
        self.grid_top() + self.cell_height * 2.0 + self.gap + self.bench_gap + self.bench_title + self.bench_note + self.gap
    }

    pub(super) fn deck_height(&self) -> f32 {
        self.bench_top() + self.cell_height + self.pad
    }

    pub(super) fn text(&self, size: f32) -> f32 {
        size * self.scale.max(TEXT_FLOOR)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cargo {
    Fresh(u32),
    Held(Cell),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Landing {
    Off,
    Card,
    Cell(Cell, Edge),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Drag {
    #[default]
    Idle,
    Pressed {
        cargo: Cargo,
        since: Instant,
        from: Option<Point>,
    },
    Moving {
        cargo: Cargo,
        lifted: Option<Cell>,
        at: Point,
        landing: Landing,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    File,
    Paste,
}

#[derive(Clone, Debug)]
pub enum Message {
    Cat(cat::Message),
    Combos(combos::Message),
    Measured(Size),
    PressCell(Cell),
    DragMove(Point),
    DragEnd,
    DragCancel,
    UnitPopup(popup::Message),
    Drop(Cell),
    Create,
    OpenManage,
    ManagePopup(popup::Message),
    ManagePick(Action),
    ManageGenerate(Format),
    ManageWritten(Format, Result<(), String>),
    ManageExpired,
    ManageImport,
    ManageDrawn(Format, Result<Option<Arc<RgbaImage>>, String>),
    ManageRead(Option<Result<Vec<u8>, String>>),
    ManageTyped(String),
    ManagePasted(String),
    ManageImportExpired,
    Duplicate,
    Delete,
    DeleteExpired,
    Load(usize),
    Rename(String),
    Search(String),
}

impl Message {
    pub(super) fn imports(&self) -> bool {
        matches!(self, Self::ManageRead(_) | Self::ManagePasted(_))
    }
}

pub(super) fn name_clipper() -> Clipper {
    let count = Ruler::new(Font::DEFAULT, LEVEL_SIZE).width(&format!("{LINEUP_SLOTS}/{LINEUP_SLOTS}"));

    Clipper::new(Font::DEFAULT, NAME_SIZE, NAME_ROOM - count)
}

fn abandoned(event: iced::Event, _status: iced::event::Status, _window: iced::window::Id) -> Option<Message> {
    matches!(event, iced::Event::Mouse(mouse::Event::CursorLeft) | iced::Event::Window(iced::window::Event::Unfocused)).then_some(Message::DragCancel)
}

#[derive(Clone, Copy, Debug, Default)]
struct Priced {
    cost: i32,
    barred: bool,
    talented: bool,
}

pub(super) fn cell_frame(aimed: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let palette = theme.palette();

        container::Style {
            background: Some(Color { a: EMPTY_FILL, ..palette.text }.into()),
            border: Border::default().rounded(6.0).width(if aimed { 2.0 } else { 1.0 }).color(if aimed {
                palette.primary
            } else {
                Color { a: 0.25, ..palette.text }
            }),
            ..container::Style::default()
        }
    }
}

pub(super) fn cell_outline(theme: &Theme) -> container::Style {
    container::Style { border: Border::default().rounded(6.0).width(2.0).color(theme.palette().danger), ..container::Style::default() }
}

pub(super) fn cell_badge<'a, M: 'a>(shown: String, size: f32) -> iced::widget::Container<'a, M> {
    container(theme::bold_text(shown).size(size).color(Color::WHITE)).padding([1, 6]).style(|_: &Theme| container::Style {
        background: Some(Color { a: BADGE_FILL, ..Color::BLACK }.into()),
        border: Border::default().rounded(6.0),
        ..container::Style::default()
    })
}

pub(super) fn deck_card<'a, M: 'a>(metrics: Metrics, bench_note: &'a str, actions: Option<Element<'a, M>>, mut cell: impl FnMut(Cell) -> Element<'a, M>) -> Element<'a, M> {
    let mut grid = Column::new().spacing(metrics.gap);

    for line in 0..LINEUP_SLOTS / COLUMNS {
        let mut cells = Row::new().spacing(metrics.gap);

        for column in 0..COLUMNS {
            cells = cells.push(cell(Cell::Slot(line * COLUMNS + column)));
        }

        grid = grid.push(cells);
    }

    let mut bench = Row::new().spacing(metrics.gap);

    for index in 0..BENCH_SLOTS {
        bench = bench.push(cell(Cell::Bench(index)));
    }

    let titled = |label: &'a str, height: f32, size: f32| {
        container(theme::bold_text(label).size(size)).width(Length::Fill).height(Length::Fixed(height)).align_x(Horizontal::Center).align_y(Vertical::Center)
    };

    let note = container(
        text(bench_note)
            .size(metrics.text(LEVEL_SIZE))
            .style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) }),
    )
        .width(Length::Fill)
        .height(Length::Fixed(metrics.bench_note))
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);

    let actions = actions.map(|actions| container(actions).width(Length::Fill).height(Length::Fixed(metrics.actions)).align_x(Horizontal::Center));
    let card = Column::new()
        .push(titled("Lineup", metrics.header, metrics.text(16.0)))
        .push(Space::new().height(Length::Fixed(metrics.header_gap)))
        .push(actions)
        .push(grid)
        .push(Space::new().height(Length::Fixed(metrics.bench_gap)))
        .push(titled("Bench", metrics.bench_title, metrics.text(14.0)))
        .push(note)
        .push(Space::new().height(Length::Fixed(metrics.gap)))
        .push(bench);

    container(card)
        .padding(metrics.pad)
        .width(Length::Fixed(metrics.deck_width()))
        .height(Length::Fixed(metrics.deck_height()))
        .style(theme::outlined_card_container)
        .into()
}

pub struct State {
    inspector: cat::State,
    combos: combos::State,
    drag: Drag,
    plan: Option<Arrangement>,
    area: Size,
    metrics: Metrics,
    rules: Rules,
    priced: HashMap<Cell, Priced>,
    dropped_at: Option<Instant>,
    id_width: usize,
    clicked: Option<(Cell, Instant)>,
    icons: HashMap<(u32, usize), Handle>,
    decoded: header_icon::Cache,
    coin: Option<Handle>,
    banner_form: usize,
    editing: Option<u32>,
    unit_popup: popup::State,
    deleting: Confirm<()>,
    search: String,
    found: Vec<(usize, String)>,
    clipper: Option<Clipper>,
    altar: Option<u32>,
    orphans: HashMap<u32, [Option<Entity>; 4]>,
    mount: String,
    orb_slots: Arc<HashMap<u32, usize>>,
    orb_gates: Arc<HashMap<u32, Vec<i32>>>,
    manage: popup::State,
    managing: bool,
    writing: Option<Format>,
    written: Confirm<(Format, bool)>,
    importing: bool,
    imported: Confirm<(Entry, bool)>,
    clipboard: Option<Clipboard>,
}

pub(super) type Layers = Vec<formats::SpriteSheet>;

pub(super) fn drawn(art: impl FnOnce() -> (Layers, Layers) + Send + 'static, data: LineupSheet, settings: &Settings, action: Action) -> smol::Task<Result<Option<Arc<RgbaImage>>, String>> {
    let priority = settings.general.language_priority.clone();
    let file = loadout::named_file(&data.name, Format::Image);

    smol::unblock(move || {
        let (layers, items) = art();
        let image = statblock::build_lineup_image(&priority, &layers, &items, &data, &statblock::PageFonts::embedded())?;

        if action == Action::Copy {
            return Ok(Some(Arc::new(image)));
        }

        let bytes = statblock::lineup_png(&image, &data)?;

        loadout::save_bytes(&bytes, &file.ok_or("The lineup image has no file name")?).map(|_| None)
    })
}

impl State {
    pub fn new(banner_form: usize) -> Self {
        Self {
            inspector: cat::State::inspector(LIST_SCOPE, banner_form, popup::Kind::SandboxAnimationExport).orbing(popup::Kind::SandboxOrb).filtering(popup::Kind::SandboxFilter),
            combos: combos::State::default(),
            drag: Drag::Idle,
            plan: None,
            area: Size::ZERO,
            metrics: Metrics::FULL,
            rules: Rules::default(),
            priced: HashMap::new(),
            dropped_at: None,
            id_width: 0,
            clicked: None,
            icons: HashMap::new(),
            decoded: header_icon::Cache::default(),
            coin: None,
            banner_form,
            editing: None,
            unit_popup: popup::State::default(),
            deleting: Confirm::default(),
            search: String::new(),
            found: Vec::new(),
            clipper: None,
            altar: None,
            orphans: HashMap::new(),
            mount: String::new(),
            orb_slots: Arc::default(),
            orb_gates: Arc::default(),
            manage: popup::State::default(),
            managing: false,
            writing: None,
            written: Confirm::default(),
            importing: false,
            imported: Confirm::default(),
            clipboard: None,
        }
    }

    pub fn subscription(&self) -> iced::Subscription<Message> {
        let inspecting = if self.editing.is_some() { self.inspector.subscription().map(Message::Cat) } else { iced::Subscription::none() };
        let dragging = if self.drag == Drag::Idle { iced::Subscription::none() } else { iced::event::listen_with(abandoned) };

        iced::Subscription::batch([inspecting, dragging])
    }

    pub fn icon_stream(&mut self) -> Task<Message> {
        self.inspector.icon_stream().map(Message::Cat)
    }

    pub fn adopt_cats(&mut self, cats: &[CatEntry], app_state: &mut AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        self.id_width = scanner::roster_width(cats);
        let started = Instant::now();
        let forms: HashMap<u32, [bool; 4]> = cats.iter().map(|cat| (cat.id, cat.forms)).collect();
        let moved = app_state.sandbox.roster.settle_forms(&forms);

        if moved > 0 {
            info!(moved, "Sandbox members on a form the current data lacks fell back to their highest form");
        }

        let adopted = self.inspector.adopt_cats(cats, ctx.vault).map(Message::Cat);
        let inspector_ms = started.elapsed().as_millis();

        self.combos.invalidate();
        self.decoded.borrow_mut().clear();
        self.coin = None;
        self.settle(app_state, ctx);

        debug!(inspector_ms, total_ms = started.elapsed().as_millis(), "Sandbox lineup adopted the cat list");

        adopted
    }

    pub fn retable(&mut self, app_state: &AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        let started = Instant::now();
        let refreshed = self.inspector.retable(ctx.vault).map(Message::Cat);

        self.combos.invalidate();
        self.settle(app_state, ctx);

        debug!(total_ms = started.elapsed().as_millis(), "Sandbox lineup took the changed cat tables");

        refreshed
    }

    pub fn set_banner_form(&mut self, banner_form: usize) {
        self.banner_form = banner_form;
        self.inspector.set_banner_form(banner_form);
    }

    pub(super) fn area(&self) -> Size {
        self.area
    }

    pub(super) fn fit(&mut self, area: Size) {
        self.area = area;
        self.metrics = Metrics::fitting(area);
    }

    pub fn set_treasure(&mut self, treasure: Bonus) {
        self.inspector.set_treasure(treasure);
    }

    pub fn enter(&mut self, app_state: &AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        self.settle(app_state, ctx);

        self.inspector.restore_list(app_state.sandbox.list_scroll_offset, &app_state.sandbox.search_query).map(Message::Cat)
    }

    pub fn unit_open(&self) -> bool {
        self.editing.is_some()
    }

    pub fn unit_expanded(&self) -> bool {
        self.unit_open() && self.inspector.animation_expanded()
    }

    pub fn expanded_view<'a>(&'a self, settings: &'a Settings, app_state: &'a AppState) -> Option<Element<'a, Message>> {
        self.unit_open().then(|| self.inspector.expanded_animation_view(settings, app_state)).flatten().map(|view| view.map(Message::Cat))
    }

    pub fn orb_open(&self) -> bool {
        self.editing.is_some() && self.inspector.orb_popup_open()
    }

    pub fn export_open(&self) -> bool {
        self.editing.is_some() && self.inspector.export_popup_open()
    }

    pub fn export_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        (self.editing.is_some() && self.inspector.export_popup_visible())
            .then(|| self.inspector.export_popup_view(window))
            .flatten()
            .map(|view| view.map(Message::Cat))
    }

    pub fn filter_open(&self) -> bool {
        self.inspector.filter_popup_open()
    }

    pub fn inspector(&self) -> &cat::State {
        &self.inspector
    }

    pub fn worn<'a>(&'a self, member: &'a Member) -> impl Iterator<Item = (usize, u32)> + 'a {
        let caps = self.inspector.cat(member.id).and_then(|cat| cat.unitbuy.level_caps());
        let open = member.open(self.orb_slots.get(&member.id).copied().unwrap_or(0), self.orb_gates.get(&member.id), caps);

        member.worn(&open, self.inspector.orb_catalog()).collect::<Vec<_>>().into_iter()
    }

    pub fn set_altar(&mut self, cap: Option<u32>) {
        self.altar = cap;
    }

    pub fn set_rules(&mut self, rules: Rules, app_state: &AppState) {
        if self.rules == rules {
            return;
        }

        self.rules = rules;
        self.combos.ban(&self.rules);
        self.reprice(app_state);
    }

    fn reprice(&mut self, app_state: &AppState) {
        self.priced.clear();

        let Some(lineup) = app_state.sandbox.roster.current() else {
            return;
        };

        let slots = lineup.slots.iter().enumerate().map(|(index, member)| (Cell::Slot(index), member));
        let bench = lineup.bench.iter().enumerate().filter_map(|(index, member)| Some((Cell::Bench(index), member.as_ref()?)));
        let mut fielded: Vec<usize> = Vec::new();

        for (cell, member) in slots.chain(bench) {
            let cat = self.inspector.cat(member.id);
            let stats = match cat {
                Some(cat) => cat.stats.get(member.form).and_then(Option::as_ref),
                None => self.orphans.get(&member.id).and_then(|stats| stats.get(member.form)).and_then(Option::as_ref),
            };
            let talents = (member.form >= FIRST_TALENT_FORM).then_some(&member.talents);
            let (level, plus) = member.levels(cat.and_then(|cat| cat.unitbuy.level_caps()));
            let base = stats.map_or(0, |stats| {
                get_final_stats(stats, cat.and_then(|cat| cat.curve.as_ref()), (level + plus) as i32, cat.and_then(|cat| cat.talent_data.as_ref()), talents, &Bonus::default())
                    .eoc1_cost
            });
            let rarity = cat.and_then(|cat| usize::try_from(cat.unitbuy.rarity).ok()).unwrap_or(0);
            let cost = self.rules.cost(base, rarity);
            let groups = cat.and_then(|cat| cat.talent_data.as_ref()).map_or(0, |talent| talent.groups.len());
            let talented = member.talented() && member.talents.iter().any(|(index, level)| *level > 0 && usize::from(*index) < groups);
            let earlier = fielded.iter().filter(|held| **held == rarity).count();

            self.priced.insert(cell, Priced { cost, talented, barred: self.rules.bars(member.id, rarity, cost, earlier, match cell {
                Cell::Slot(slot) => Some(slot),
                Cell::Bench(_) => None,
            }) });

            if matches!(cell, Cell::Slot(_)) {
                fielded.push(rarity);
            }
        }
    }

    fn settle(&mut self, app_state: &AppState, ctx: GlobalContext<'_>) {
        self.orphans.clear();
        self.mount = mount_of(&ctx.vault.vfs);
        self.orb_slots = ctx.vault.vds.cats.orb_slots(&ctx.vault.vfs);
        self.orb_gates = ctx.vault.vds.cats.orb_gates(&ctx.vault.vfs);

        let members = app_state.sandbox.roster.current().into_iter().flat_map(|lineup| lineup.slots.iter().chain(lineup.bench.iter().flatten()));

        for member in members {
            if self.inspector.cat(member.id).is_none() && !self.orphans.contains_key(&member.id) {
                self.orphans.insert(member.id, scanner::orphan_stats(&ctx.vault.vfs, member.id));
            }
        }

        self.reprice(app_state);

        let roster = &app_state.sandbox.roster;
        let lineup = roster.current();

        self.icons.clear();

        if self.coin.is_none() {
            self.coin = ctx.vault.vfs.find(NP_ICON).and_then(|path| open_image(&ctx.vault.vfs.source(&path))).map(|opened| {
                let cropped = foundry::common::gfx::autocrop(opened.to_rgba8());

                Handle::from_rgba(cropped.width(), cropped.height(), cropped.into_raw())
            });
        }

        for member in lineup.into_iter().flat_map(|lineup| lineup.slots.iter().chain(lineup.bench.iter().flatten())) {
            let path = match self.inspector.cat(member.id) {
                Some(cat) => scanner::deploy_icon(&ctx.vault.vfs, cat, member.form),
                None => scanner::orphan_icon(&ctx.vault.vfs, member.id, member.form),
            };

            if let Some(icon) = path.and_then(|path| header_icon::load(&self.decoded, &ctx.vault.vfs.source(&path))) {
                self.icons.insert((member.id, member.form), icon.handle);
            }
        }

        let wanted = self.search.to_lowercase();

        let clipper = self.clipper.get_or_insert_with(name_clipper);

        self.found = roster
            .lineups
            .iter()
            .enumerate()
            .filter(|(_, lineup)| wanted.is_empty() || lineup.name.to_lowercase().contains(&wanted))
            .map(|(index, lineup)| (index, clipper.clip(&lineup.name)))
            .collect();

        self.combos.ensure(ctx, &self.inspector.data.cats, lineup);
        self.combos.refresh(ctx, lineup);
    }

    fn recruit(&self, id: u32, form: Option<usize>, settings: &Settings, roster: &Roster) -> Option<Member> {
        let (lowest, level) = self.inspector.seeded(id, self.banner_form, settings)?;
        let slots = 0;

        let fresh = Member { id, form: form.unwrap_or(lowest), level, talents: HashMap::new(), orbs: vec![None; slots] };

        Some(roster.dress(fresh, form, &self.mount))
    }

    fn open(&mut self, cell: Cell, lineup: &Lineup, vfs: &Vfs) {
        let Some(member) = lineup.get(cell) else {
            return;
        };

        self.inspector.reveal(member.id, member.form, vfs);
        self.inspector.set_export_scope(format!("lineup-{:016x}", lineup.id));
        self.inspector.inspect(member.id, member.form, &member.level, &member.talents, &member.orbs);
        self.editing = Some(member.id);
        self.combos.focus(Some((member.id, member.form)));
        popup::raise(UNIT_POPUP.kind());
    }

    pub(super) fn close(&mut self) {
        self.editing = None;
        self.combos.focus(None);
    }

    fn landing(&self, at: Point) -> Landing {
        if self.area.width <= 0.0 {
            return Landing::Card;
        }

        let metrics = self.metrics;
        let card_left = LEFT_WIDTH + ((self.area.width - LEFT_WIDTH - RIGHT_WIDTH - metrics.deck_width()) / 2.0).max(0.0);

        metrics.landing(Point::new(at.x - card_left, at.y - TOP_PAD))
    }

    fn plan(lifted: Option<Cell>, landing: Landing, lineup: Option<&Lineup>) -> Option<Arrangement> {
        let Landing::Cell(target, edge) = landing else {
            return None;
        };

        lineup?.arrange(lifted, target, edge)
    }

    fn held(&self, lineup: Option<&Lineup>) -> Option<Cell> {
        lineup?.find(self.editing?)
    }

    pub fn update(&mut self, message: Message, settings: &mut Settings, app_state: &mut AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        let task = self.update_inner(message, settings, app_state, ctx);

        self.settle(app_state, ctx);
        app_state.sandbox.roster.remember(&self.mount);

        task
    }

    fn update_inner(&mut self, message: Message, settings: &mut Settings, app_state: &mut AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        match message {
            Message::Cat(msg) => {
                match msg.picked() {
                    Some(Picked::Pressed(id)) => {
                        self.drag = Drag::Pressed { cargo: Cargo::Fresh(id), since: Instant::now(), from: None };

                        return Task::none();
                    }
                    Some(Picked::Chosen(id)) => {
                        if let Some(member) = self.recruit(id, None, settings, &app_state.sandbox.roster) {
                            app_state.sandbox.roster.current_mut().add(self.fitted(member, ctx));
                        }

                        return Task::none();
                    }
                    None => (),
                }

                let task = self.inspector.update(msg, settings, app_state, ctx).map(Message::Cat);

                self.write_back(app_state, ctx);
                app_state.sandbox.list_scroll_offset = self.inspector.list_scroll_offset();

                if app_state.sandbox.search_query != self.inspector.search_query {
                    app_state.sandbox.search_query.clone_from(&self.inspector.search_query);
                }

                task
            }
            Message::Combos(msg) => {
                let Some(line) = self.combos.update(msg) else {
                    return Task::none();
                };

                let rows = ctx.vault.vds.cats.combos(&ctx.vault.vfs);

                if let Some(row) = rows.get(line) {
                    let mut lineup = std::mem::take(app_state.sandbox.roster.current_mut());

                    lineup.adopt(row, |id, form| {
                        self.recruit(id, Some(form), settings, &app_state.sandbox.roster)
                            .map_or_else(|| Member { id, form, ..Member::default() }, |member| self.fitted(member, ctx))
                    });

                    *app_state.sandbox.roster.current_mut() = lineup;
                }

                Task::none()
            }
            Message::Measured(size) => {
                self.fit(size);

                Task::none()
            }
            Message::PressCell(cell) => {
                if self.dropped_at.take().is_some_and(|at| at.elapsed() <= ECHO) {
                    return Task::none();
                }

                let filled = app_state.sandbox.roster.current().is_some_and(|lineup| lineup.get(cell).is_some());

                if filled {
                    self.drag = Drag::Pressed { cargo: Cargo::Held(cell), since: Instant::now(), from: None };
                }

                Task::none()
            }
            Message::DragMove(at) => {
                let lineup = app_state.sandbox.roster.current();

                self.drag = match self.drag {
                    Drag::Pressed { cargo, since, from } => {
                        let origin = from.unwrap_or(at);
                        let strayed = (at.x - origin.x).abs() > SLACK || (at.y - origin.y).abs() > SLACK;

                        if strayed || since.elapsed() >= RIPE {
                            let landing = self.landing(at);
                            let lifted = match cargo {
                                Cargo::Held(cell) => Some(cell),
                                Cargo::Fresh(id) => lineup.and_then(|lineup| lineup.find(id)),
                            };

                            self.plan = Self::plan(lifted, landing, lineup);

                            Drag::Moving { cargo, lifted, at, landing }
                        } else {
                            Drag::Pressed { cargo, since, from: Some(origin) }
                        }
                    }
                    Drag::Moving { cargo, lifted, landing: before, .. } => {
                        let landing = self.landing(at);

                        if landing != before {
                            self.plan = Self::plan(lifted, landing, lineup);
                        }

                        Drag::Moving { cargo, lifted, at, landing }
                    }
                    Drag::Idle => Drag::Idle,
                };

                Task::none()
            }
            Message::DragCancel => {
                self.drag = Drag::Idle;
                self.plan = None;

                Task::none()
            }
            Message::DragEnd => {
                let settled = std::mem::take(&mut self.drag);
                let plan = self.plan.take();

                match settled {
                    Drag::Pressed { cargo: Cargo::Fresh(id), .. } => {
                        if let Some(member) = self.recruit(id, None, settings, &app_state.sandbox.roster) {
                            app_state.sandbox.roster.current_mut().add(self.fitted(member, ctx));
                        }
                    }
                    Drag::Pressed { cargo: Cargo::Held(cell), .. } => {
                        let now = Instant::now();
                        let doubled = self.clicked.is_some_and(|(held, at)| held == cell && now.duration_since(at) <= DOUBLE_CLICK);

                        self.clicked = (!doubled).then_some((cell, now));

                        if doubled && let Some(lineup) = app_state.sandbox.roster.current() {
                            self.open(cell, lineup, &ctx.vault.vfs);
                        }
                    }
                    Drag::Moving { cargo, landing: Landing::Cell(..), .. } if let Some(plan) = plan => {
                        let fresh = match cargo {
                            Cargo::Fresh(id) if plan.lifted.is_none() => self.recruit(id, None, settings, &app_state.sandbox.roster).map(|member| self.fitted(member, ctx)),
                            _ => None,
                        };

                        if plan.lifted.is_some() || fresh.is_some() {
                            app_state.sandbox.roster.current_mut().commit(&plan, fresh);
                        }
                    }
                    Drag::Moving { cargo: Cargo::Held(from), landing: Landing::Off, .. } => {
                        app_state.sandbox.roster.current_mut().take(from);
                    }
                    _ => (),
                }

                Task::none()
            }
            Message::UnitPopup(msg) => {
                if self.unit_popup.update(msg, UNIT_POPUP) {
                    self.close();
                }

                Task::none()
            }
            Message::Drop(cell) => {
                let gone = app_state.sandbox.roster.current_mut().take(cell);

                if gone.is_some_and(|member| self.editing == Some(member.id)) {
                    self.close();
                }

                Task::none()
            }
            Message::Create => {
                app_state.sandbox.roster.create();
                self.close();

                Task::none()
            }
            Message::OpenManage => {
                self.managing = true;
                popup::raise(MANAGE_POPUP.kind());

                Task::none()
            }
            Message::ManagePopup(msg) => {
                if self.manage.update(msg, MANAGE_POPUP) {
                    self.managing = false;
                }

                Task::none()
            }
            Message::ManagePick(action) => {
                app_state.sandbox.lineup_action = action;
                self.written.clear();

                Task::none()
            }
            Message::ManageGenerate(format) => self.generate(format, settings, app_state, ctx),
            Message::ManageDrawn(format, drawn) => {
                self.writing = None;

                let passed = match drawn {
                    Ok(None) => Ok(()),
                    Ok(Some(image)) => self.ensure_clipboard().map_or_else(|| Err("Clipboard unavailable".to_owned()), |clipboard| copy_to_clipboard(clipboard, &image)),
                    Err(err) => Err(err),
                };

                if let Err(err) = &passed {
                    error!("The lineup image could not be made: {err}");
                }

                self.written.set((format, passed.is_ok()), Message::ManageExpired)
            }
            Message::ManageWritten(format, result) => {
                self.writing = None;
                self.written.set((format, result.is_ok()), Message::ManageExpired)
            }
            Message::ManageExpired => {
                self.written.expire();

                Task::none()
            }
            Message::ManageImport => {
                if self.importing {
                    return Task::none();
                }

                self.importing = true;
                self.imported.clear();

                Task::perform(
                    async {
                        let path = dialog::file(IMPORT_FILTER, &IMPORT_EXTENSIONS).await?;

                        Some(smol::unblock(move || std::fs::read(&path).map_err(|err| err.to_string()).inspect_err(|err| error!("The lineup file could not be read: {err}"))).await)
                    },
                    Message::ManageRead,
                )
            }
            Message::ManageRead(read) => {
                self.importing = false;

                match read {
                    Some(Ok(bytes)) => match loadout::text_of(&bytes) {
                        Some(text) => self.import(&text, Entry::File, settings, app_state, ctx),
                        None => {
                            error!("The picture carries no lineup, so nothing was imported");

                            self.imported.set((Entry::File, false), Message::ManageImportExpired)
                        }
                    },
                    Some(Err(_)) => self.imported.set((Entry::File, false), Message::ManageImportExpired),
                    None => Task::none(),
                }
            }
            Message::ManageTyped(_) => Task::none(),
            Message::ManagePasted(_) => {
                let pasted = self.ensure_clipboard().map_or_else(|| Err("Clipboard unavailable".to_owned()), |clipboard| clipboard.get_text().map_err(|err| err.to_string()));

                match pasted {
                    Ok(text) => self.import(&text, Entry::Paste, settings, app_state, ctx),
                    Err(err) => {
                        error!("The clipboard could not be read: {err}");

                        self.imported.set((Entry::Paste, false), Message::ManageImportExpired)
                    }
                }
            }
            Message::ManageImportExpired => {
                self.imported.expire();

                Task::none()
            }
            Message::Duplicate => {
                app_state.sandbox.roster.duplicate();
                self.deleting.clear();
                self.close();

                Task::none()
            }
            Message::Delete => {
                if !self.deleting.is_set() {
                    return self.deleting.set((), Message::DeleteExpired);
                }

                self.deleting.clear();
                app_state.sandbox.roster.delete();
                self.close();

                Task::none()
            }
            Message::DeleteExpired => {
                self.deleting.expire();

                Task::none()
            }
            Message::Load(index) => {
                if index < app_state.sandbox.roster.lineups.len() {
                    app_state.sandbox.roster.selected = index;
                }

                self.deleting.clear();
                self.close();

                Task::none()
            }
            Message::Rename(name) => {
                app_state.sandbox.roster.current_mut().name = name;

                Task::none()
            }
            Message::Search(query) => {
                self.search = query;

                Task::none()
            }
        }
    }

    fn drawing(sheets: &[SpriteSheet], lineup: &Lineup, sources: &Sources<'_>, settings: &Settings, action: Action) -> Task<Message> {
        let format = Format::Image;
        let vfs = &sources.global.vault.vfs;
        let layers: Layers = match !sheets.is_empty() && sheets.iter().all(SpriteSheet::is_settled) {
            true => sheets.iter().map(|sheet| sheet.core.clone()).collect(),
            false => formats::sheets(vfs, sheet::ICON_SHEET),
        };
        let items = formats::sheets(vfs, sheet::ITEM_SHEET);

        Task::perform(drawn(move || (layers, items), sheet::picture(lineup, sources), settings, action), move |drawn: Result<Option<Arc<RgbaImage>>, String>| Message::ManageDrawn(format, drawn))
    }

    fn generate(&mut self, format: Format, settings: &Settings, app_state: &AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        if self.writing.is_some() {
            return Task::none();
        }

        let Some(lineup) = app_state.sandbox.roster.current() else {
            return Task::none();
        };

        let parts = Parts::load(&ctx.vault.vfs);
        let treasures = ctx.vault.vds.treasures.catalog(&ctx.vault.vfs);
        let sources = Sources { cats: &self.inspector.data.cats, config: &app_state.sandbox.config, parts: &parts, treasures: &treasures, global: ctx, version: emulator::runtime::VERSION };

        if format == Format::Image {
            let task = Self::drawing(self.inspector.img015(), lineup, &sources, settings, app_state.sandbox.lineup_action);

            self.writing = Some(format);
            self.written.clear();

            return task;
        }

        let written = sheet::lineup(lineup, &sources, format);
        let (Some(body), Some(file)) = (loadout::lineup_text(&written, format), loadout::lineup_file_name(&written, format)) else {
            return Task::none();
        };

        if app_state.sandbox.lineup_action == Action::Copy {
            let copied = self.ensure_clipboard().map_or_else(|| Err("Clipboard unavailable".to_owned()), |clipboard| clipboard.set_text(body).map_err(|err| err.to_string()));

            if let Err(err) = &copied {
                error!("The lineup could not be copied: {err}");
            }

            return self.written.set((format, copied.is_ok()), Message::ManageExpired);
        }

        self.writing = Some(format);
        self.written.clear();

        Task::perform(
            smol::unblock(move || loadout::save(&body, &file).map(|_| ()).inspect_err(|err| error!("The lineup could not be written to a file: {err}"))),
            move |result| Message::ManageWritten(format, result),
        )
    }

    fn import(&mut self, text: &str, entry: Entry, settings: &Settings, app_state: &mut AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        let parts = Parts::load(&ctx.vault.vfs);
        let treasures = ctx.vault.vds.treasures.catalog(&ctx.vault.vfs);
        let sources = Sources { cats: &self.inspector.data.cats, config: &app_state.sandbox.config, parts: &parts, treasures: &treasures, global: ctx, version: emulator::runtime::VERSION };

        let Some(imported) = sheet::import(text, &sources, settings) else {
            error!("The text is not a lineup this app can read, so nothing was imported");

            return self.imported.set((entry, false), Message::ManageImportExpired);
        };

        info!(name = %imported.lineup.name, cats = imported.lineup.slots.len(), base = imported.config.is_some(), "Imported a lineup");
        app_state.sandbox.roster.adopt(imported.lineup);

        if let Some(config) = imported.config {
            app_state.sandbox.config = config;
        }

        self.deleting.clear();
        self.close();
        self.imported.set((entry, true), Message::ManageImportExpired)
    }

    fn ensure_clipboard(&mut self) -> Option<&mut Clipboard> {
        if self.clipboard.is_none() {
            match Clipboard::new() {
                Ok(clipboard) => self.clipboard = Some(clipboard),
                Err(err) => error!("Failed to open the system clipboard: {err}"),
            }
        }

        self.clipboard.as_mut()
    }

    pub fn manage_open(&self) -> bool {
        self.managing
    }

    pub fn manage_popup_view<'a>(&'a self, window: Size, action: Action) -> Option<Element<'a, Message>> {
        self.managing.then(|| self.manage.view("Manage Lineup", MANAGE_POPUP, window, Message::ManagePopup, move || self.manage_body(action), None))
    }

    fn manage_body(&self, action: Action) -> Element<'_, Message> {
        let pick = pick_list(Action::ALL, Some(action), Message::ManagePick)
            .width(Length::Fixed(MANAGE_SPAN))
            .style(theme::combo_box)
            .menu_style(theme::combo_box_menu);
        let buttons = SHARED_FORMATS.iter().fold(Row::new().spacing(MANAGE_GAP), |held, format| held.push(self.format_button(*format, action)));
        let export = subsection("Export", column![pick, buttons].spacing(MANAGE_GAP));
        let wide = MANAGE_SPAN;
        let ended = |entry: Entry| self.imported.get().filter(|(held, _)| *held == entry).map(|(_, passed)| *passed);
        let file = match (self.importing, ended(Entry::File)) {
            (true, _) => theme::sized_button("Importing...", wide, theme::warning_status),
            (false, Some(true)) => theme::sized_button(IMPORTED_LABEL, wide, theme::success_status),
            (false, Some(false)) => theme::sized_button(FAILURE_LABEL, wide, theme::danger_status),
            (false, None) => theme::sized_button("File", wide, theme::primary_button).on_press(Message::ManageImport),
        };
        let hint = match ended(Entry::Paste) {
            Some(true) => IMPORTED_LABEL,
            Some(false) => FAILURE_LABEL,
            None => PASTE_HINT,
        };
        let paste = text_input(hint, "")
            .on_input(Message::ManageTyped)
            .on_paste(Message::ManagePasted)
            .padding(4)
            .size(NAME_SIZE)
            .width(Length::Fixed(wide))
            .style(theme::rounded_input);
        let import = subsection("Import", column![file, paste].spacing(MANAGE_GAP));
        let body = column![export, import].spacing(MANAGE_PADDING);

        smooth_scroll(scrollable(container(body).width(Length::Fill).padding(MANAGE_PADDING)).height(Length::Fill)).into()
    }

    fn format_button(&self, format: Format, action: Action) -> Element<'_, Message> {
        let ended = self.written.get().filter(|(held, _)| *held == format).map(|(_, passed)| *passed);
        let (busy, done) = match action {
            Action::Copy => ("Copying...", "Copied!"),
            Action::File => ("Exporting...", "Exported!"),
        };

        match (self.writing == Some(format), ended) {
            (true, _) => theme::sized_button(busy, MANAGE_WIDTH, theme::warning_status),
            (false, Some(true)) => theme::sized_button(done, MANAGE_WIDTH, theme::success_status),
            (false, Some(false)) => theme::sized_button(FAILURE_LABEL, MANAGE_WIDTH, theme::danger_status),
            (false, None) => theme::sized_button(format.label(), MANAGE_WIDTH, theme::primary_button).on_press_maybe(self.writing.is_none().then_some(Message::ManageGenerate(format))),
        }
            .into()
    }

    fn fitted(&self, mut member: Member, ctx: GlobalContext<'_>) -> Member {
        let slots = ctx.vault.vds.cats.orb_slots(&ctx.vault.vfs).get(&member.id).copied().unwrap_or(0);

        member.orbs.resize(slots, None);
        member
    }

    fn write_back(&mut self, app_state: &mut AppState, ctx: GlobalContext<'_>) {
        let Some(cell) = self.held(app_state.sandbox.roster.current()) else {
            return;
        };
        let Some(seen) = self.inspector.inspected() else {
            return;
        };
        let slots = ctx.vault.vds.cats.orb_slots(&ctx.vault.vfs);

        let Some(member) = app_state.sandbox.roster.current_mut().get_mut(cell) else {
            return;
        };

        member.form = seen.form;
        self.combos.focus(Some((member.id, member.form)));

        if member.level != seen.level {
            member.level = seen.level.to_owned();
        }

        let talents = seen.talents.cloned().unwrap_or_default();

        if member.talents != talents {
            member.talents = talents;
        }

        if let Some(orbs) = seen.orbs
            && member.orbs != *orbs
        {
            member.orbs.clone_from(orbs);
        }

        member.orbs.resize(slots.get(&member.id).copied().unwrap_or(0), None);
    }

    pub fn unit_popup_view<'a>(
        &'a self,
        window: Size,
        settings: &'a Settings,
        app_state: &'a AppState,
        ctx: GlobalContext<'a>,
    ) -> Option<Element<'a, Message>> {
        let lineup = app_state.sandbox.roster.current()?;
        let member = lineup.get(self.held(Some(lineup))?)?;
        let title = self.inspector.cat(member.id).map_or("Unit", |cat| cat.names.get(member.form).and_then(Option::as_deref).unwrap_or("Unit"));

        Some(self.unit_popup.view(
            title,
            UNIT_POPUP,
            window,
            Message::UnitPopup,
            move || self.inspector.detail_view(settings, app_state, ctx).map(Message::Cat),
            None,
        ))
    }

    pub fn orb_popup_view<'a>(&'a self, window: Size, names: &'a NameBook) -> Option<Element<'a, Message>> {
        self.editing?;
        self.inspector.orb_popup_view(window, names).map(|view| view.map(Message::Cat))
    }

    pub fn filter_popup_view<'a>(&'a self, window: Size, names: &'a NameBook) -> Option<Element<'a, Message>> {
        self.inspector.filter_popup_view(window, names).map(|view| view.map(Message::Cat))
    }

    pub fn view<'a>(&'a self, app_state: &'a AppState) -> Element<'a, Message> {
        let lineup = app_state.sandbox.roster.current();
        let lifted = match self.drag {
            Drag::Moving { lifted, .. } => lifted,
            _ => None,
        };

        let center = container(
            column![
                self.view_deck(lineup, lifted, self.plan.as_ref()),
                self.combos.view((self.area.width - LEFT_WIDTH - RIGHT_WIDTH - CARD_GAP * 2.0).max(0.0)).map(Message::Combos),
            ]
                .spacing(CARD_GAP)
                .align_x(Horizontal::Center),
        )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding { top: TOP_PAD, right: CARD_GAP, bottom: CARD_GAP, left: CARD_GAP })
            .align_x(Horizontal::Center);

        let content = row![self.inspector.sidebar_view().map(Message::Cat), center, self.view_saved(app_state)]
            .width(Length::Fill)
            .height(Length::Fill);

        let mut layers = stack![sensor(content).on_show(Message::Measured).on_resize(Message::Measured)];

        if self.drag != Drag::Idle {
            let ghost: Element<'_, Message> = match self.drag {
                Drag::Moving { cargo, at, .. } => self.ghost(cargo, at, lineup, &app_state.sandbox.roster),
                _ => Space::new().width(Length::Fill).height(Length::Fill).into(),
            };

            layers = layers.push(
                mouse_area(ghost)
                    .interaction(mouse::Interaction::Grabbing)
                    .on_move(Message::DragMove)
                    .on_release(Message::DragEnd),
            );
        }

        let unused = self.rules.deck().note();

        if let Some(note) = unused {
            let told = container(text(note).size(UNUSED_SIZE)).padding(UNUSED_PADDING).style(theme::outlined_card_container);

            layers = layers.push(scrim()).push(container(told).center(Length::Fill));
        }

        editor::suppress(layers, self.drag != Drag::Idle || unused.is_some())
    }

    fn ghost<'a>(&'a self, cargo: Cargo, at: Point, lineup: Option<&'a Lineup>, roster: &Roster) -> Element<'a, Message> {
        let metrics = self.metrics;
        let handle = match cargo {
            Cargo::Held(cell) => lineup.and_then(|lineup| lineup.get(cell)).and_then(|member| self.icons.get(&(member.id, member.form))).cloned(),
            Cargo::Fresh(id) => self.inspector.cat(id).and_then(|cat| {
                let shown = cat::State::shown_form(cat, self.banner_form);
                let form = roster.recall(id, &self.mount).map_or(shown, |past| past.form);

                cat.deploy_icon_paths
                    .get(form)
                    .or_else(|| cat.deploy_icon_paths.get(shown))
                    .and_then(Option::as_ref)
                    .and_then(|path| header_icon::load(&self.decoded, &Source::disk(path)))
                    .map(|icon| icon.handle)
            }),
        };

        let carried: Element<'a, Message> = handle.map_or_else(
            || Space::new().width(Length::Fixed(metrics.cell_width)).height(Length::Fixed(metrics.cell_height)).into(),
            |handle| {
                iced_image(handle)
                    .width(Length::Fixed(metrics.cell_width))
                    .height(Length::Fixed(metrics.cell_height))
                    .opacity(GHOST_ALPHA)
                    .into()
            },
        );

        let placed = Padding::default()
            .top((at.y - metrics.cell_height / 2.0).max(0.0))
            .left((at.x - metrics.cell_width / 2.0).max(0.0));

        container(carried).padding(placed).width(Length::Fill).height(Length::Fill).into()
    }

    fn view_deck<'a>(&'a self, lineup: Option<&'a Lineup>, lifted: Option<Cell>, plan: Option<&Arrangement>) -> Element<'a, Message> {
        let metrics = self.metrics;
        let shown = |cell: Cell| -> (Option<(Cell, &'a Member)>, bool) {
            let source = plan.map_or_else(|| (lifted != Some(cell)).then_some(Placed::Kept(cell)), |plan| plan.get(cell));

            match source {
                Some(Placed::Kept(source)) => (lineup.and_then(|lineup| lineup.get(source)).map(|member| (source, member)), false),
                Some(Placed::Carried) => (None, true),
                None => (None, false),
            }
        };
        deck_card(metrics, BENCH_NOTE, None, |cell| {
            let (member, aimed) = shown(cell);

            self.view_cell(cell, member, aimed)
        })
    }

    fn view_cell<'a>(&'a self, cell: Cell, member: Option<(Cell, &'a Member)>, aimed: bool) -> Element<'a, Message> {
        let metrics = self.metrics;
        let (width, height) = (Length::Fixed(metrics.cell_width), Length::Fixed(metrics.cell_height));

        let frame = cell_frame(aimed);

        let Some((source, member)) = member else {
            return container(Space::new()).width(width).height(height).style(frame).into();
        };

        let face: Element<'a, Message> = self.icons.get(&(member.id, member.form)).map_or_else(
            || container(text(format!("{:0width$}-{}", member.id, member.form + 1, width = self.id_width)).size(LEVEL_SIZE)).center_x(Length::Fill).center_y(Length::Fill).into(),
            |handle| iced_image(handle.clone()).width(width).height(height).into(),
        );

        let caps = self.inspector.cat(member.id).and_then(|cat| cat.unitbuy.level_caps());
        let (level, plus) = match (member.levels(caps), self.altar) {
            ((level, _), Some(cap)) => (level.min(cap.saturating_add(1)), 0),
            (levels, None) => levels,
        };
        let shown = if plus > 0 { format!("Lv{level}+{plus}") } else { format!("Lv{level}") };
        let badge = cell_badge(shown, metrics.text(BADGE_SIZE));

        let orb_size = ORB_SIZE * metrics.scale;
        let spread = self.worn(member).count().saturating_sub(1) as f32 * orb_size * ORB_STEP + orb_size;
        let mut worn = stack![Space::new().width(Length::Fixed(spread)).height(Length::Fixed(orb_size))];

        for (place, (_, orb)) in self.worn(member).enumerate() {
            let shifted = Padding::default().left(place as f32 * orb_size * ORB_STEP);

            worn = worn.push(container(self.inspector.orb_picture(orb, orb_size)).padding(shifted));
        }

        let coin: Element<'a, Message> = self
            .coin
            .clone()
            .filter(|_| self.priced.get(&source).is_some_and(|priced| priced.talented))
            .map_or_else(|| Space::new().into(), |handle| iced_image(handle).height(Length::Fixed(COIN_SIZE * metrics.scale)).into());

        let corner = |content: Element<'a, Message>, across: Horizontal, down: Vertical| {
            container(content).width(Length::Fill).height(Length::Fill).align_x(across).align_y(down)
        };

        let priced = self.priced.get(&source).copied().unwrap_or_default();
        let price = container(theme::bold_text(format!("{}\u{00a2}", priced.cost)).size(metrics.text(COST_SIZE)).color(Color::WHITE))
            .padding([1, 6])
            .style(|_: &Theme| container::Style {
                background: Some(Color { a: BADGE_FILL, ..Color::BLACK }.into()),
                border: Border::default().rounded(6.0),
                ..container::Style::default()
            });
        let shade: Element<'a, Message> = if priced.barred {
            container(Space::new())
                .width(width)
                .height(height)
                .style(|_: &Theme| container::Style {
                    background: Some(Color { a: BARRED_SHADE, ..Color::BLACK }.into()),
                    border: Border::default().rounded(6.0),
                    ..container::Style::default()
                })
                .into()
        } else {
            Space::new().into()
        };

        let tile = stack![
            container(face).width(width).height(height).style(frame),
            shade,
            corner(worn.into(), Horizontal::Left, Vertical::Top),
            corner(coin, Horizontal::Left, Vertical::Bottom),
            corner(badge.into(), Horizontal::Right, Vertical::Top),
            corner(price.into(), Horizontal::Right, Vertical::Bottom),
        ]
            .width(width)
            .height(height);

        let layered = mouse_area(tile).interaction(mouse::Interaction::Grab).on_press(Message::PressCell(cell));

        editor::target(layered, editor::Target::LineupCell(cell))
    }

    fn view_saved<'a>(&'a self, app_state: &'a AppState) -> Element<'a, Message> {
        let roster = &app_state.sandbox.roster;
        let named = roster.current().map_or("", |lineup| lineup.name.as_str());
        let delete = if self.deleting.is_set() { CONFIRM_SHORT_LABEL } else { "Delete" };

        let actions = column![
            button(theme::centered_text("New").size(NAME_SIZE).width(Length::Fill)).width(Length::Fill).style(theme::success_button).on_press(Message::Create),
            button(theme::centered_text(delete).size(NAME_SIZE).width(Length::Fill)).width(Length::Fill).style(theme::danger_button).on_press(Message::Delete),
        ]
            .spacing(6);

        let search = text_input("Search Lineup...", &self.search)
            .on_input(Message::Search)
            .padding(4)
            .size(NAME_SIZE)
            .style(theme::rounded_input);

        let manage = button(theme::centered_text("Manage").size(NAME_SIZE).width(Length::Fill))
            .width(Length::Fill)
            .style(theme::primary_button)
            .on_press(Message::OpenManage);

        let duplicate = button(theme::centered_text("Duplicate").size(NAME_SIZE).width(Length::Fill))
            .width(Length::Fill)
            .style(theme::primary_button)
            .on_press_maybe(roster.current().is_some().then_some(Message::Duplicate));

        let rename = text_input("Lineup Name", named).on_input(Message::Rename).padding(4).size(NAME_SIZE).style(theme::rounded_input);

        let mut listed = Column::new().spacing(4);

        for (index, shown) in &self.found {
            let Some(lineup) = roster.lineups.get(*index) else {
                continue;
            };

            let label = container(
                row![
                    text(shown.as_str()).size(NAME_SIZE).width(Length::Fill).wrapping(text::Wrapping::None),
                    text(format!("{}/{}", lineup.slots.len(), LINEUP_SLOTS))
                        .size(LEVEL_SIZE)
                        .style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) }),
                ]
                    .spacing(SAVED_GAP)
                    .align_y(Vertical::Center),
            )
                .padding(SAVED_PADDING)
                .width(Length::Fill)
                .clip(true);

            listed = listed.push(list_row(label, *index == roster.selected, true, Length::Fill, Message::Load(*index)));
        }

        container(
            column![
                actions,
                search,
                smooth_scroll(scrollable(listed).width(Length::Fill).height(Length::Fill)),
                manage,
                duplicate,
                rename,
            ]
                .spacing(8),
        )
            .width(Length::Fixed(RIGHT_WIDTH))
            .height(Length::Fill)
            .padding(PANEL_PADDING)
            .style(theme::list_panel_container_right)
            .into()
    }
}
