mod find;
mod grid;
mod history;
mod odds;
mod options;
mod owned;
mod peek;
mod picker;
mod plan;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use iced::alignment::Horizontal;
use iced::widget::image::Handle;
use iced::widget::{button, column, container, image as iced_image, mouse_area, operation, pick_list, responsive, row, rule, scrollable, stack, text, text_input, Column, Id, Space};
use iced::{mouse, Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Size, Subscription, Task, Theme};

use codex::gacha::{lines, seed_at, Banner, Line, Spot, Track, UBER};
use emulator::runtime::VERSION;
use foundry::common::game::region::Region;
use foundry::domains::cat::scanner::{self as cat_scanner, CatEntry};
use foundry::domains::settings::UnitOrder;
use foundry::domains::seedtrack::{self, versions, Account, Catalog, Failure, Listing, Section, Special};
use foundry::{Source, Vfs};

use crate::app::state::{SeedtrackSpace, SeedtrackState};
use crate::app::theme;
use crate::common::feedback::Slot;
use crate::common::dialog;
use crate::common::header_icon::{self, HeaderIcon};
use crate::common::item_icon;
use crate::domains::settings::account::digits;
use crate::widget::{darkened, dropdown, hover_hint, picker as sizing, popup, smooth_scroll};

const DEFAULT_ROWS: usize = 500;
const MAX_ROWS: usize = 9999;
const DEFAULT_ROWS_HINT: &str = "500";
const TRACK_ID: &str = "seedtrack-track";
const TAB_WIDTH: f32 = 140.0;
const TAB_HEIGHT: f32 = 34.0;
const TAB_SIZE: f32 = 15.0;
const TAB_PADDING: f32 = 8.0;
const BANNER_WIDTH: f32 = 645.0;
const BANNER_HEIGHT: f32 = 180.0;
const SEED_WIDTH: f32 = 200.0;
const SEED_BUTTON: f32 = 90.0;
const AREA_WIDTH: f32 = 120.0;
const CATEGORIES: [&str; 4] = ["RR", "SR", "UR", "LR"];
const OWN_WIDTH: f32 = 130.0;
const EXPORTS: &str = "exports";
const OWNED_FILE: &str = "owned.json";
const LANE_MIN: f32 = 48.0;
const LANE_MAX: f32 = 260.0;
const OWNED_SCROLL: &str = "seedtrack-owned";
const PAGE_ID: &str = "seedtrack-page";
const MAX_FUTURE: u32 = 99;
const CHEATED: [u32; 1] = [673];
pub(super) const FUTURE_BASE: u32 = 1_000_000;
const OPENING_OUTLINE: f32 = 2.0;
const BLOCK_BORDER: f32 = popup::FRAME_BORDER;
const LOCKED_NOTE: &str = "Locked by the active plan";
const FIND_NOTE: &str = "Unavailable while a plan is selected";
const VERSION_WIDTH: f32 = 90.0;
const RANGE_SIZE: f32 = 12.0;
const DATE_SIZE: f32 = 11.0;
const LINE_HEIGHT: f32 = 1.3;
const LIST_SPACING: f32 = 2.0;
const LIST_PADDING: f32 = 4.0;
const HEADING_PADDING: [f32; 2] = [6.0, 8.0];
const MENU_ID: &str = "seedtrack-banners";
const HEADING_SIZE: f32 = 12.0;
const SPACING: f32 = 10.0;
const SCROLL_ROOM: f32 = 16.0;
const MENU_INSET: f32 = 36.0;
const MENU_HEIGHT: f32 = 340.0;
const CLOSED_PADDING: [f32; 2] = [10.0, 12.0];
const ROW_PADDING: [f32; 2] = [6.0, 12.0];
const ARROW: &str = "\u{25BE}";
const IDLE_LABEL: &str = "Select Banner";
const IDLE_RANGE: &str = "YYYY-MM-DD to YYYY-MM-DD";
const NO_ACCOUNT: &str = "No account to track with!";
pub(crate) const FOREIGN_NOTE: &str = "This account belongs to another region";
const ICON_BATCH: usize = 32;
const FIRST_RARITY: i32 = 2;
const MARK_SCALE: f32 = 0.8;
const OWN_MARK: &str = "+";
const DISOWN_MARK: &str = "-";
const CONFIRM_MARK: &str = "?";
const OWNED_TINT: Color = Color::from_rgb(0.32, 0.80, 0.46);
const OWNED_FILL: f32 = 0.22;
const DIMMED_SHADE: f32 = 0.6;
const PLATINUM_TICKET: Color = Color::from_rgb(0.53, 0.81, 0.98);
const LEGEND_TICKET: Color = Color::from_rgb(1.0, 0.80, 0.24);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Track,
    Owned,
    Find,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Listed,
    Track(Spot),
    Promise(Spot),
    Badge(Spot),
}

#[derive(Debug, Clone, Copy)]
pub enum Claim {
    Own(u32),
    Disown(u32, Place),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Version,
    Foreign,
}

pub(crate) fn refusal(failure: &Failure) -> Option<Refusal> {
    match failure {
        Failure::Refused(_) => Some(Refusal::Version),
        Failure::Foreign => Some(Refusal::Foreign),
        Failure::Network(_) | Failure::Malformed(_) => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area(pub(crate) Region);

pub(crate) const AREAS: [Area; 4] = [Area(Region::En), Area(Region::Ja), Area(Region::Tw), Area(Region::Ko)];

impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Region::En => "Global",
            Region::Ja => "Japanese",
            Region::Tw => "Taiwan",
            Region::Ko => "Korea",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Decoded {
    id: u32,
    path: PathBuf,
    icon: Option<HeaderIcon>,
    shaded: Option<Handle>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Tab(Tab),
    Toggle,
    Fold,
    Pick(usize),
    Art(PathBuf, Option<Handle>),
    Callout(PathBuf, Option<(Handle, Option<Handle>)>),
    SeedChanged(String),
    Region(Area),
    Refresh,
    Refreshed(Result<(), Option<Refusal>>),
    VersionTyped(String),
    VersionRetry,
    Find(find::Message),
    Grid(grid::Message),
    Owned(owned::Message),
    History(history::Message),
    Options(options::Message),
    OpenHistory,
    OpenOptions,
    OpenPeek,
    Peek(peek::Message),
    OpenOdds,
    Odds(odds::Message),
    OpenCat(u32),
    OpenPlan,
    Plan(plan::Message),
    PageScrolled(f32),
    DisownExpired,
    OwnAll(usize),
    OwnNone(usize),
    WipeExpired,
    ExportOwned,
    ExportExpired,
    ImportOwned,
    ImportPicked(Option<PathBuf>),
    ImportExpired,
    Icons(Vec<Decoded>),
}

#[derive(Clone, Copy)]
pub struct Sources<'a> {
    pub cats: &'a [CatEntry],
    pub vfs: &'a Vfs,
    pub priority: &'a [String],
    pub order: UnitOrder,
}

pub(super) struct Unit {
    label: String,
    id_text: String,
    width: usize,
    names: Vec<String>,
    path: Option<PathBuf>,
    icon: Option<Handle>,
    shaded: Option<Handle>,
    cap: u32,
    np: u32,
    tier: usize,
}

enum Entry {
    Heading(Section),
    Banner(usize),
}

#[derive(Clone, Copy)]
struct Owning<'a> {
    owned: &'a BTreeSet<u32>,
    armed: Option<(u32, Place)>,
}

impl Owning<'_> {
    fn has(&self, id: u32) -> bool {
        self.owned.contains(&id)
    }
}

fn id_label(units: &HashMap<u32, Unit>, id: u32) -> String {
    let width = units.values().next().map_or(0, |unit| unit.width);

    format!("{id:0width$}")
}

fn matches(units: &HashMap<u32, Unit>, id: u32, query: &str) -> bool {
    let Some(unit) = units.get(&id) else {
        return id_label(units, id).contains(query);
    };

    unit.id_text.contains(query) || unit.names.iter().any(|name| name.contains(query))
}

fn own_button<'a, M: Clone + 'a>(owning: Owning<'_>, id: u32, place: Place, size: f32, dimmed: bool, claimed: impl Fn(Claim) -> M) -> Element<'a, M> {
    let owned = owning.has(id);
    let (glyph, style): (&str, fn(&Theme, button::Status) -> button::Style) = match (owned, owning.armed == Some((id, place))) {
        (false, _) => (OWN_MARK, theme::primary_button),
        (true, false) => (DISOWN_MARK, theme::neutral_button),
        (true, true) => (CONFIRM_MARK, theme::danger_button),
    };

    button(theme::bold_text(glyph).size(size * MARK_SCALE).center().width(Length::Fill).height(Length::Fill))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .padding(0)
        .style(move |theme: &Theme, status| {
            let shown = style(theme, status);

            if !dimmed {
                return shown;
            }

            let background = shown.background.map(|background| match background {
                Background::Color(color) => Background::Color(theme::darken_color(color, DIMMED_SHADE)),
                other => other,
            });

            button::Style { background, text_color: theme::darken_color(shown.text_color, DIMMED_SHADE), ..shown }
        })
        .on_press(claimed(if owned { Claim::Disown(id, place) } else { Claim::Own(id) }))
        .into()
}

fn load_art(path: PathBuf) -> Task<Message> {
    Task::perform(
        smol::unblock(move || {
            let decoded = image::open(&path).ok().map(|opened| {
                let rgba = opened.to_rgba8();

                Handle::from_rgba(rgba.width(), rgba.height(), rgba.into_raw())
            });

            (path, decoded)
        }),
        |(path, decoded)| Message::Art(path, decoded),
    )
}

fn decode(batch: Vec<(u32, Source)>) -> Vec<Decoded> {
    batch
        .into_iter()
        .map(|(id, source)| {
            let icon = header_icon::decode(&source);
            let shaded = icon.as_ref().and_then(|icon| darkened(&icon.handle));

            Decoded { id, path: source.path, icon, shaded }
        })
        .collect()
}

#[derive(Default)]
pub struct State {
    tab: Tab,
    region: Option<Region>,
    catalog: Catalog,
    entries: Vec<Entry>,
    menu_width: f32,
    open: bool,
    selected: Option<usize>,
    chosen: Option<(u32, i64)>,
    image: Option<Handle>,
    arts: HashMap<PathBuf, Handle>,
    wanted: Option<PathBuf>,
    seed: String,
    units: HashMap<u32, Unit>,
    decoded: header_icon::Cache,
    grid: grid::Grid,
    account: bool,
    refreshing: bool,
    asked: Option<String>,
    foreign: bool,
    find: find::State,
    owned: BTreeSet<u32>,
    armed: Slot<(u32, Place)>,
    rarities: [Vec<u32>; 4],
    collection: owned::State,
    pending: HashSet<u32>,
    ledger: history::Ledger,
    history: history::State,
    planner: plan::Planner,
    loading: HashSet<PathBuf>,
    missing: Vec<PathBuf>,
    callouts: HashMap<PathBuf, (Handle, Option<Handle>)>,
    sketching: HashSet<PathBuf>,
    unsketched: Vec<PathBuf>,
    opening: Option<(u32, i64)>,
    locked: bool,
    future: u32,
    future_text: String,
    page_offset: f32,
    options: options::State,
    peek: peek::State,
    odds: odds::State,
    length: Option<usize>,
    length_text: String,
    forced: BTreeSet<(u32, i64)>,
    walk: Option<plan::Walk>,
    stuck: bool,
    plan_offset: usize,
    others: BTreeMap<Region, SeedtrackSpace>,
    wipe: Slot<usize>,
    exported: Slot<bool>,
    imported: Slot<bool>,
}

fn marked(special: Option<Special>) -> Option<Color> {
    special.map(|special| match special {
        Special::Platinum => PLATINUM_TICKET,
        Special::Legend => LEGEND_TICKET,
    })
}

const fn heading(section: Section) -> &'static str {
    match section {
        Section::Future => "[FUTURE]",
        Section::Present => "[PRESENT]",
        Section::Past => "[PAST]",
    }
}

fn closed_style(theme: &Theme, status: button::Status) -> button::Style {
    let shown = theme::combo_box(theme, if status == button::Status::Hovered { pick_list::Status::Hovered } else { pick_list::Status::Active });

    button::Style { background: Some(shown.background), text_color: shown.text_color, border: shown.border, ..button::Style::default() }
}

fn scroll_menu<'a, M: 'a>(list: Column<'a, M>, id: &'static str) -> Element<'a, M> {
    let rail = scrollable::Direction::Vertical(scrollable::Scrollbar::new().spacing(LIST_PADDING));

    container(smooth_scroll(scrollable(list).id(Id::new(id)).direction(rail))).width(Length::Fill).max_height(MENU_HEIGHT).style(menu_style).into()
}

fn menu_style(theme: &Theme) -> container::Style {
    let menu = theme::combo_box_menu(theme);

    container::Style { background: Some(menu.background), text_color: Some(menu.text_color), border: menu.border, ..container::Style::default() }
}

fn row_style(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status| {
        let menu = theme::combo_box_menu(theme);
        let lit = chosen || matches!(status, button::Status::Hovered | button::Status::Pressed);

        button::Style {
            background: lit.then_some(menu.selected_background),
            text_color: if lit { menu.selected_text_color } else { menu.text_color },
            border: Border::default().rounded(4.0),
            ..button::Style::default()
        }
    }
}

fn block(theme: &Theme) -> container::Style {
    let header = theme::zebra_table_header(theme);
    let edge = match header.background {
        Some(Background::Color(color)) => color,
        _ => Color::TRANSPARENT,
    };

    container::Style { border: Border { color: edge, width: BLOCK_BORDER, radius: theme::RADIUS_SM.into() }, ..container::Style::default() }
}

fn outlined(style: button::Style, edge: Option<Color>) -> button::Style {
    let Some(color) = edge else {
        return style;
    };

    button::Style { border: Border { color, width: OPENING_OUTLINE, ..style.border }, ..style }
}

impl State {
    pub(crate) fn restore_state(&mut self, saved: &SeedtrackState) {
        self.region = saved.region;
        self.others.clone_from(&saved.others);
        self.load_space(&saved.space);
    }

    pub(crate) fn sync_state(&self, saved: &mut SeedtrackState) {
        saved.region = self.region;

        if saved.others != self.others {
            saved.others.clone_from(&self.others);
        }

        self.store_space(&mut saved.space);
    }

    pub fn region(&self) -> Option<Region> {
        self.region
    }

    fn load_space(&mut self, saved: &SeedtrackSpace) {
        self.seed.clone_from(&saved.seed);
        self.chosen = saved.banner;
        self.owned.clone_from(&saved.owned);
        self.ledger.starts.clone_from(&saved.starts);
        self.ledger.current = saved.current.filter(|index| *index < saved.starts.len());
        self.length = saved.length.map(|rows| rows.clamp(1, MAX_ROWS));
        self.length_text = self.length.map(|rows| rows.to_string()).unwrap_or_default();
        self.forced.clone_from(&saved.forced);
        self.planner.plans.clone_from(&saved.plans);
        self.future = saved.future.min(MAX_FUTURE);
        self.future_text = if self.future > 0 { self.future.to_string() } else { String::new() };
        self.planner.current = saved.plan.filter(|index| *index < saved.plans.len());
    }

    fn store_space(&self, saved: &mut SeedtrackSpace) {
        if saved.seed != self.seed {
            saved.seed.clone_from(&self.seed);
        }

        saved.banner = self.chosen;

        if saved.owned != self.owned {
            saved.owned.clone_from(&self.owned);
        }

        if saved.starts != self.ledger.starts {
            saved.starts.clone_from(&self.ledger.starts);
        }

        if saved.forced != self.forced {
            saved.forced.clone_from(&self.forced);
        }

        saved.current = self.ledger.current;
        saved.length = self.length;
        saved.plan = self.planner.current;
        saved.future = self.future;

        if saved.plans != self.planner.plans {
            saved.plans.clone_from(&self.planner.plans);
        }
    }

    fn seed_value(&self) -> Option<u32> {
        self.seed.parse::<u32>().ok().filter(|seed| *seed != 0)
    }

    fn key(&self) -> Option<(u32, i64)> {
        self.listing().map(|listing| (listing.set, listing.starts))
    }

    fn forcing(&self) -> bool {
        self.key().is_some_and(|key| self.forced.contains(&key))
    }

    fn advance(&mut self, unit: u32, next: Spot, cells: usize, vfs: &Vfs) -> Task<Message> {
        let Some(seed) = self.seed_value() else {
            return Task::none();
        };

        let landed = seed_at(seed, next);

        self.ledger.advance(seed, unit, landed, u32::try_from(cells).unwrap_or(u32::MAX));
        self.seed = landed.to_string();
        self.land(vfs)
    }

    fn land(&mut self, vfs: &Vfs) -> Task<Message> {
        self.redraw(vfs);
        self.grid.scrolled(0.0);

        operation::scroll_to(Id::new(TRACK_ID), scrollable::AbsoluteOffset { x: 0.0, y: 0.0 })
    }

    fn owning(&self) -> Owning<'_> {
        Owning { owned: &self.owned, armed: self.armed.get().copied() }
    }

    fn claim(&mut self, claim: Claim) -> Task<Message> {
        match claim {
            Claim::Own(id) => {
                self.owned.insert(id);
                self.armed.clear();
            }
            Claim::Disown(id, place) => {
                if !self.armed.take(&(id, place)) {
                    return self.armed.set((id, place), Message::DisownExpired);
                }

                self.owned.remove(&id);
            }
        }

        Task::none()
    }

    fn fetch(&mut self, vfs: &Vfs) -> Task<Message> {
        let mut wanted = Vec::new();

        for id in self.rarities.iter().flatten() {
            let Some(unit) = self.units.get_mut(id).filter(|unit| unit.icon.is_none()) else {
                continue;
            };

            let Some(path) = unit.path.as_ref().filter(|_| !self.pending.contains(id)) else {
                continue;
            };

            match self.decoded.borrow().get(path) {
                Some(Some(icon)) => {
                    unit.shaded = darkened(&icon.handle);
                    unit.icon = Some(icon.handle.clone());
                }
                Some(None) => (),
                None => {
                    self.pending.insert(*id);
                    wanted.push((*id, vfs.source(path)));
                }
            }
        }

        let mut batches = Vec::new();

        while !wanted.is_empty() {
            let batch: Vec<(u32, Source)> = wanted.drain(..wanted.len().min(ICON_BATCH)).collect();

            batches.push(Task::perform(smol::unblock(move || decode(batch)), Message::Icons));
        }

        Task::batch(batches)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        self.find.subscription().map(Message::Find)
    }

    fn listing(&self) -> Option<&Listing> {
        self.catalog.listings.get(self.selected?)
    }

    fn banner(&self) -> Option<&Banner> {
        self.listing().map(|listing| &listing.banner)
    }

    fn switch(&mut self, region: Region, sources: Sources<'_>) -> Task<Message> {
        if self.region == Some(region) {
            return Task::none();
        }

        let mut held = SeedtrackSpace::default();

        self.store_space(&mut held);

        if let Some(old) = self.region {
            self.others.insert(old, held);
        }

        let next = self.others.remove(&region).unwrap_or_default();

        self.load_space(&next);
        self.region = Some(region);
        self.selected = None;
        self.open = false;
        self.asked = None;
        self.foreign = false;
        self.armed.clear();
        self.wipe.clear();
        self.find = find::State::default();
        self.planner.forget();
        self.grid.scrolled(0.0);

        Task::batch([self.enter(sources), operation::scroll_to(Id::new(TRACK_ID), scrollable::AbsoluteOffset { x: 0.0, y: 0.0 })])
    }

    pub fn enter(&mut self, sources: Sources<'_>) -> Task<Message> {
        let region = *self.region.get_or_insert_with(|| seedtrack::region_of(sources.priority));
        let tiers: HashMap<u32, usize> = sources.cats.iter().filter_map(|cat| Some((cat.id, usize::try_from(cat.unitbuy.fanfare_tier).ok()?))).collect();
        let mut previous = std::mem::take(&mut self.units);

        self.units = sources
            .cats
            .iter()
            .map(|cat| {
                let path = cat.deploy_icon_paths[0].clone();
                let (icon, shaded) = previous.remove(&cat.id).filter(|old| old.path == path).map_or((None, None), |old| (old.icon, old.shaded));

                let unit = Unit {
                    label: cat.display_name(0),
                    id_text: cat.base_id_str(),
                    width: cat.id_width,
                    names: cat.names.iter().flatten().map(|name| name.to_lowercase()).collect(),
                    path,
                    icon,
                    shaded,
                    cap: cat.unitbuy.level_caps().map_or(0, |(_, plus)| plus) + 1,
                    np: u32::try_from(cat.unitbuy.sell_np_yield).unwrap_or(0),
                    tier: cat.unitbuy.rarity.checked_sub(FIRST_RARITY).and_then(|slot| usize::try_from(slot).ok()).map_or(0, |slot| slot + owned::FIRST_TIER),
                };

                (cat.id, unit)
            })
            .collect();

        let width = cat_scanner::roster_width(sources.cats);

        for count in 1..=MAX_FUTURE {
            let unit = Unit { label: format!("{count}?"), id_text: String::new(), width, names: Vec::new(), path: None, icon: None, shaded: None, cap: 1, np: 0, tier: UBER };

            self.units.insert(FUTURE_BASE + count, unit);
        }

        for list in &mut self.rarities {
            list.clear();
        }

        for cat in sources.cats.iter().filter(|cat| cat.unitbuy.from_gacha() && !CHEATED.contains(&cat.id)) {
            if let Some(list) = cat.unitbuy.rarity.checked_sub(FIRST_RARITY).and_then(|slot| usize::try_from(slot).ok()).and_then(|slot| self.rarities.get_mut(slot)) {
                list.push(cat.id);
            }
        }

        let guide: HashMap<u32, Option<u32>> = sources.cats.iter().map(|cat| (cat.id, cat.unitbuy.guide_position())).collect();

        for list in &mut self.rarities {
            match sources.order {
                UnitOrder::Guide => list.sort_unstable_by_key(|id| {
                    let position = guide.get(id).copied().flatten();

                    (position.is_none(), position, *id)
                }),
                UnitOrder::Release => list.sort_unstable(),
            }
        }

        self.collection.filter(&self.rarities, &self.units);

        let held = self.listing().map(|listing| (listing.set, listing.starts)).or(self.chosen);
        let (code, password) = Account::load(region).shape();

        self.account = code && password;
        self.catalog = Catalog::build(sources.vfs, region, |id| tiers.get(&id).copied(), seedtrack::now());
        self.planner.bound(&self.catalog.listings);

        self.entries.clear();

        for section in Section::ALL {
            let mut members = self.catalog.listings.iter().enumerate().filter(|(_, listing)| listing.section == section).map(|(index, _)| Entry::Banner(index)).peekable();

            if members.peek().is_some() {
                self.entries.push(Entry::Heading(section));
                self.entries.extend(members);
            }
        }

        let names = self.catalog.listings.iter().flat_map(|listing| [listing.name(), listing.range()]).chain(Section::ALL.map(|section| heading(section).to_owned()));
        self.menu_width = sizing::combo_width(names) + MENU_INSET;

        self.selected = held
            .and_then(|(set, starts)| self.catalog.listings.iter().position(|listing| listing.set == set && listing.starts == starts))
            .or_else(|| self.catalog.listings.iter().position(|listing| listing.section == Section::Present))
            .or_else(|| (!self.catalog.listings.is_empty()).then_some(0));
        self.chosen = self.listing().map(|listing| (listing.set, listing.starts)).or(held);

        self.redraw(sources.vfs);

        let fetched = if self.tab == Tab::Owned { self.fetch(sources.vfs) } else { Task::none() };

        Task::batch([self.art(), fetched, self.restore()])
    }

    fn art(&mut self) -> Task<Message> {
        let Some(path) = self.listing().and_then(|listing| listing.image.clone()) else {
            self.image = None;
            self.wanted = None;
            return Task::none();
        };

        if let Some(handle) = self.arts.get(&path) {
            self.image = Some(handle.clone());
            self.wanted = None;
            return Task::none();
        }

        self.wanted = Some(path.clone());
        self.loading.insert(path.clone());

        load_art(path)
    }

    fn scene(&self) -> plan::Scene<'_> {
        plan::Scene {
            seed: self.seed_value(),
            last: self.ledger.last(),
            listings: &self.catalog.listings,
            arts: &self.callouts,
            selected: self.selected,
            rows: self.length.unwrap_or(DEFAULT_ROWS),
            stuck: self.stuck,
        }
    }

    fn restand(&mut self) {
        self.stuck = self.planner.stuck(self.listing());
        self.planner.settle(&self.catalog.listings, self.stuck);
        self.overlay_plan();
    }

    fn overlay_plan(&mut self) {
        let overlay = self.planner.overlay(&self.scene());

        self.unsketched.extend(overlay.wanted);
        self.walk = overlay.walk;
        self.plan_offset = overlay.offset;
        self.grid.plan(overlay.view);
    }

    fn restore(&self) -> Task<Message> {
        let at = |id: &'static str, y: f32| operation::scroll_to(Id::new(id), scrollable::AbsoluteOffset { x: 0.0, y });

        Task::batch([at(PAGE_ID, self.page_offset), at(TRACK_ID, self.grid.offset()), self.collection.restore(OWNED_SCROLL)])
    }

    fn select(&mut self, index: usize) {
        self.selected = Some(index);
        self.chosen = self.listing().map(|listing| (listing.set, listing.starts));

        let Some(path) = self.listing().and_then(|listing| listing.image.clone()) else {
            self.image = None;
            self.wanted = None;
            return;
        };

        if let Some(handle) = self.arts.get(&path) {
            self.image = Some(handle.clone());
            self.wanted = None;
        } else {
            self.wanted = Some(path.clone());
            self.missing.push(path);
        }
    }

    fn composite(&self, seed: u32, rows: usize, segments: &[(usize, usize)]) -> Vec<Line> {
        let last = self.ledger.last();
        let mut drawn: HashMap<usize, Vec<Line>> = HashMap::new();

        for (_, index) in segments {
            if !drawn.contains_key(index)
                && let Some(listing) = self.catalog.listings.get(*index)
            {
                drawn.insert(*index, lines(seed, &listing.banner, rows, last));
            }
        }

        (0..rows)
            .map(|row| {
                let mut line = Line::default();

                for (side, track) in Track::ALL.into_iter().enumerate() {
                    let spot = Spot::at(row, track).0;
                    let segment = segments.partition_point(|(start, _)| *start <= spot).saturating_sub(1);

                    if let Some(source) = segments.get(segment).and_then(|(_, index)| drawn.get(index)).and_then(|held| held.get(row)) {
                        line.cells[side] = source.cells[side].clone();
                        line.guaranteed[side] = source.guaranteed[side].clone();
                        line.guaranteed_rerolled[side] = source.guaranteed_rerolled[side].clone();
                    }
                }

                line
            })
            .collect()
    }

    fn drain_arts(&mut self) -> Task<Message> {
        let wanted = std::mem::take(&mut self.missing);
        let mut tasks = Vec::new();

        for path in wanted {
            if self.arts.contains_key(&path) || !self.loading.insert(path.clone()) {
                continue;
            }

            tasks.push(load_art(path));
        }

        for path in std::mem::take(&mut self.unsketched) {
            if self.callouts.contains_key(&path) || !self.sketching.insert(path.clone()) {
                continue;
            }

            tasks.push(Task::perform(smol::unblock(move || {
                let scaled = item_icon::load_scaled(&Source::disk(&path), grid::CALLOUT_ART).map(|art| {
                    let shaded = darkened(&art);

                    (art, shaded)
                });

                (path, scaled)
            }), |(path, scaled)| Message::Callout(path, scaled)));
        }

        Task::batch(tasks)
    }

    fn pick(&mut self, index: usize, vfs: &Vfs) -> Task<Message> {
        self.selected = Some(index);
        self.chosen = self.listing().map(|listing| (listing.set, listing.starts));
        self.open = false;
        self.redraw(vfs);

        self.art()
    }

    fn present(&self) -> f32 {
        let heading = HEADING_SIZE * LINE_HEIGHT + HEADING_PADDING[0] * 2.0 + LIST_SPACING;
        let banner = (sizing::TEXT_SIZE + DATE_SIZE) * LINE_HEIGHT + ROW_PADDING[0] * 2.0 + LIST_SPACING;
        let mut offset = 0.0;

        for entry in &self.entries {
            offset += match entry {
                Entry::Heading(Section::Present) => return offset,
                Entry::Heading(_) => heading,
                Entry::Banner(_) => banner,
            };
        }

        0.0
    }

    fn stock(&mut self, vfs: &Vfs, extra: &[usize]) {
        let banners = self.banner().into_iter().chain(extra.iter().filter_map(|index| self.catalog.listings.get(*index)).map(|listing| &listing.banner));
        let wanted: Vec<u32> = banners.flat_map(|banner| banner.pools.iter().flatten().copied()).chain(self.find.rolls().iter().copied()).collect();

        for id in wanted {
            let Some(unit) = self.units.get_mut(&id).filter(|unit| unit.icon.is_none()) else {
                continue;
            };

            unit.icon = unit.path.as_ref().and_then(|path| header_icon::load(&self.decoded, &vfs.source(path))).map(|icon| icon.handle);
            unit.shaded = unit.icon.as_ref().and_then(darkened);
        }
    }

    fn redraw(&mut self, vfs: &Vfs) {
        self.stuck = self.planner.stuck(self.listing());
        self.planner.settle(&self.catalog.listings, self.stuck);

        let overlay = self.planner.overlay(&self.scene());
        let segments: Vec<(usize, usize)> = overlay
            .segments
            .iter()
            .filter_map(|(spot, key)| self.catalog.listings.iter().position(|listing| (listing.set, listing.starts) == *key).map(|index| (*spot, index)))
            .collect();

        self.locked = !segments.is_empty() && self.planner.automatic();
        self.opening = overlay.opening;
        self.unsketched.extend(overlay.wanted);
        self.walk = overlay.walk;
        self.plan_offset = overlay.offset;

        if let Some(&(_, first)) = segments.first().filter(|_| self.locked)
            && self.selected != Some(first)
        {
            self.select(first);
        }

        let extra: Vec<usize> = segments.iter().map(|(_, index)| *index).collect();

        self.stock(vfs, &extra);

        let forcing = self.forcing();
        let rows = self.length.unwrap_or(DEFAULT_ROWS);

        let (drawn, draws) = match (self.banner(), self.seed_value()) {
            (Some(banner), Some(seed)) if !segments.is_empty() => (self.composite(seed, rows, &segments), banner.guaranteed.map(|_| banner.draws())),
            (Some(banner), Some(seed)) => {
                let banner = if (forcing && banner.guaranteed.is_none()) || self.future > 0 {
                    let mut held = banner.clone();

                    if forcing {
                        held.guaranteed.get_or_insert(UBER);
                    }

                    held.pools[UBER].extend((1..=self.future).map(|count| FUTURE_BASE + count));
                    Cow::Owned(held)
                } else {
                    Cow::Borrowed(banner)
                };

                (lines(seed, &banner, rows, self.ledger.last()), banner.guaranteed.map(|_| banner.draws()))
            }
            _ => (Vec::new(), None),
        };

        self.grid.rebuild(&drawn, draws);
        self.grid.plan(overlay.view);
    }

    fn refresh(&mut self) -> Task<Message> {
        let Some(region) = self.region else {
            return Task::none();
        };

        let account = Account::load(region);
        let (code, password) = account.shape();

        self.account = code && password;

        if !self.account {
            return Task::none();
        }

        self.refreshing = true;

        Task::perform(
            smol::unblock(move || seedtrack::refresh(&account, region, VERSION).map(|_| ()).map_err(|failure| refusal(&failure))),
            Message::Refreshed,
        )
    }

    pub fn update(&mut self, message: Message, sources: Sources<'_>) -> Task<Message> {
        if matches!(message, Message::Grid(grid::Message::Grip(_) | grid::Message::Press(..)) | Message::Find(find::Message::Press(_))) {
            self.open = false;
        }

        let task = self.react(message, &sources);

        Task::batch([task, self.drain_arts()])
    }

    fn react(&mut self, message: Message, sources: &Sources<'_>) -> Task<Message> {
        match message {
            Message::Tab(tab) => {
                self.tab = tab;
                self.open = false;

                if tab == Tab::Owned {
                    return Task::batch([self.fetch(sources.vfs), self.restore()]);
                }

                return self.restore();
            }
            Message::Toggle if self.locked => self.open = false,
            Message::Pick(_) if self.locked => (),
            Message::Toggle => {
                self.open = !self.open;

                if self.open {
                    return operation::scroll_to(Id::new(MENU_ID), scrollable::AbsoluteOffset { x: 0.0, y: self.present() });
                }
            }
            Message::Fold => {
                self.open = false;
                self.grid.update(grid::Message::Fold);
            }
            Message::Pick(index) => return self.pick(index, sources.vfs),
            Message::Art(path, decoded) => {
                self.loading.remove(&path);

                if let Some(handle) = &decoded {
                    self.arts.insert(path.clone(), handle.clone());
                }

                if self.wanted.as_ref() == Some(&path) {
                    self.image = decoded;
                    self.wanted = None;
                }
            }
            Message::Callout(path, scaled) => {
                self.sketching.remove(&path);

                if let Some(handle) = scaled {
                    self.callouts.insert(path, handle);
                    self.overlay_plan();
                }
            }
            Message::SeedChanged(typed) => {
                let typed: String = typed.chars().filter(char::is_ascii_digit).collect();

                if typed.is_empty() || typed.parse::<u32>().is_ok() {
                    self.seed = typed;

                    if let Some(seed) = self.seed_value() {
                        self.ledger.typed(seed);
                    }

                    self.redraw(sources.vfs);
                }
            }
            Message::Region(area) => return self.switch(area.0, *sources),
            Message::Refresh => {
                if !self.refreshing {
                    return self.refresh();
                }
            }
            Message::Refreshed(result) => {
                self.refreshing = false;

                self.foreign = result == Err(Some(Refusal::Foreign));

                match result {
                    Ok(()) => {
                        self.asked = None;

                        return self.enter(*sources);
                    }
                    Err(Some(Refusal::Version)) => {
                        self.asked.get_or_insert_with(String::new);
                    }
                    Err(Some(Refusal::Foreign)) => self.asked = None,
                    Err(None) => (),
                }
            }
            Message::VersionTyped(typed) => self.asked = Some(digits(&typed)),
            Message::VersionRetry => {
                let typed = self.asked.clone().unwrap_or_default();

                if let Some(region) = self.region
                    && versions::set(region, &typed)
                {
                    return self.refresh();
                }
            }
            Message::Grid(msg) => match self.grid.update(msg) {
                Some(grid::Action::Claim(claim)) => return self.claim(claim),
                Some(grid::Action::Advance(unit, next, cells, listing)) => {
                    if let Some(index) = listing {
                        self.select(index);
                    }

                    return self.advance(unit, next, cells, sources.vfs);
                }
                Some(grid::Action::Open(id)) => return Task::done(Message::OpenCat(id)),
                Some(grid::Action::Cut(spot)) => {
                    let seed = self.seed_value().unwrap_or_default();

                    if let Some(walk) = self.walk.as_ref()
                        && self.planner.cut(spot, walk, seed)
                    {
                        self.redraw(sources.vfs);
                    }
                }
                Some(grid::Action::Roll(spot, through)) => {
                    let seed = self.seed_value().unwrap_or_default();

                    if let Some(walk) = self.walk.as_ref()
                        && self.planner.roll(spot, through, walk, seed)
                    {
                        self.redraw(sources.vfs);
                    }
                }
                Some(grid::Action::Guarantee(spot)) => {
                    let seed = self.seed_value().unwrap_or_default();

                    if let Some(walk) = self.walk.as_ref()
                        && self.planner.guarantee(spot, walk, seed)
                    {
                        self.redraw(sources.vfs);
                    }
                }
                Some(grid::Action::Pay(spot, resource)) => {
                    if !self.planner.pay(spot.0 + self.plan_offset, resource, &self.catalog.listings) {
                        return Task::none();
                    }

                    self.redraw(sources.vfs);
                }
                None => (),
            },
            Message::OpenHistory => self.history.open(),
            Message::PageScrolled(offset) => self.page_offset = offset,
            Message::OpenPlan => {
                self.planner.open();

                return self.fetch(sources.vfs);
            }
            Message::Plan(msg) => {
                let targeting = matches!(msg, plan::Message::OpenTargets);
                let ctx = plan::Context { seed: self.seed_value(), last: self.ledger.last(), listings: &self.catalog.listings, units: &self.units, rarities: &self.rarities, owned: &self.owned };
                let (task, change) = self.planner.update(msg, &ctx);

                match change {
                    plan::Change::Track => self.redraw(sources.vfs),
                    plan::Change::Standing => self.restand(),
                    plan::Change::None => (),
                }

                let fetched = if targeting { self.fetch(sources.vfs) } else { Task::none() };

                return Task::batch([task.map(Message::Plan), fetched]);
            }
            Message::OpenCat(_) => (),
            Message::OpenOptions => self.options.open(),
            Message::OpenPeek => self.peek.open(),
            Message::OpenOdds => self.odds.open(),
            Message::Odds(msg) => self.odds.update(msg),
            Message::Peek(msg) => {
                if let Some(peek::Message::Jump(spot)) = self.peek.update(msg) {
                    let y = grid::Grid::row_offset(spot.row());

                    self.grid.scrolled(y);

                    return operation::scroll_to(Id::new(TRACK_ID), scrollable::AbsoluteOffset { x: 0.0, y });
                }
            }
            Message::History(msg) => match self.history.update(msg) {
                (task, Some(history::Message::Delete)) => {
                    self.ledger.remove();
                    self.redraw(sources.vfs);

                    return task.map(Message::History);
                }
                (_, Some(history::Message::Pick(index))) => {
                    if let Some(seed) = self.ledger.pick(index) {
                        self.seed = seed.to_string();
                        return self.land(sources.vfs);
                    }
                }
                (_, Some(history::Message::Jump(index))) => {
                    if let Some(seed) = self.ledger.jump(index) {
                        self.seed = seed.to_string();
                        return self.land(sources.vfs);
                    }
                }
                (_, Some(history::Message::Name(name))) => self.ledger.name(name),
                (task, _) => return task.map(Message::History),
            },
            Message::Options(msg) => match self.options.update(msg) {
                Some(options::Message::Length(typed)) => {
                    let typed: String = typed.chars().filter(char::is_ascii_digit).collect();

                    self.length = (!typed.is_empty()).then(|| typed.parse::<usize>().unwrap_or(MAX_ROWS).clamp(1, MAX_ROWS));
                    self.length_text = self.length.map(|rows| rows.to_string()).unwrap_or_default();
                    self.redraw(sources.vfs);
                }
                Some(options::Message::Force(on)) => {
                    if let Some(key) = self.key() {
                        if on {
                            self.forced.insert(key);
                        } else {
                            self.forced.remove(&key);
                        }

                        self.redraw(sources.vfs);
                    }
                }
                Some(options::Message::Future(typed)) => {
                    let typed: String = typed.chars().filter(char::is_ascii_digit).collect();

                    self.future = if typed.is_empty() { 0 } else { typed.parse::<u32>().unwrap_or(MAX_FUTURE).min(MAX_FUTURE) };
                    self.future_text = if typed.is_empty() { typed } else { self.future.to_string() };
                    self.redraw(sources.vfs);
                }
                Some(options::Message::Popup(_)) | None => (),
            },
            Message::Owned(msg) => {
                let (task, out) = self.collection.update(msg, OWNED_SCROLL, &self.rarities, &self.units);
                let claimed = match out {
                    Some(owned::Message::Claim(claim)) => self.claim(claim),
                    _ => Task::none(),
                };

                return Task::batch([task.map(Message::Owned), claimed]);
            }
            Message::DisownExpired => self.armed.expire(),
            Message::OwnAll(index) => {
                if let Some(list) = self.rarities.get(index) {
                    self.owned.extend(list.iter().copied());
                }

                self.wipe.clear();
            }
            Message::OwnNone(index) => {
                if !self.wipe.take(&index) {
                    return self.wipe.set(index, Message::WipeExpired);
                }

                if let Some(list) = self.rarities.get(index) {
                    for id in list {
                        self.owned.remove(id);
                    }
                }
            }
            Message::WipeExpired => self.wipe.expire(),
            Message::ExportOwned => {
                let folder = Path::new(EXPORTS);
                let saved = serde_json::to_string_pretty(&self.owned).ok().is_some_and(|json| fs::create_dir_all(folder).and_then(|()| fs::write(folder.join(OWNED_FILE), json)).is_ok());

                return self.exported.set(saved, Message::ExportExpired);
            }
            Message::ExportExpired => self.exported.expire(),
            Message::ImportOwned => return Task::perform(dialog::file("JSON", &["json"]), Message::ImportPicked),
            Message::ImportPicked(None) => (),
            Message::ImportPicked(Some(path)) => {
                let parsed = fs::read_to_string(&path).ok().and_then(|data| serde_json::from_str::<BTreeSet<u32>>(&data).ok());
                let loaded = parsed.is_some();

                if let Some(owned) = parsed {
                    self.owned = owned;
                    self.armed.clear();
                    self.wipe.clear();
                }

                return self.imported.set(loaded, Message::ImportExpired);
            }
            Message::ImportExpired => self.imported.expire(),
            Message::Icons(decoded) => {
                for Decoded { id, path, icon, shaded } in decoded {
                    self.pending.remove(&id);

                    if let Some(unit) = self.units.get_mut(&id).filter(|unit| unit.icon.is_none() && unit.path.as_ref() == Some(&path)) {
                        unit.icon = icon.as_ref().map(|icon| icon.handle.clone());
                        unit.shaded = shaded;
                    }

                    self.decoded.borrow_mut().insert(path, icon);
                }
            }
            Message::Find(msg) => {
                let picked = matches!(msg, find::Message::Picker(_));
                let banner = self.selected.and_then(|index| self.catalog.listings.get(index)).map(|listing| &listing.banner);
                let task = self.find.update(msg, banner, &self.units).map(Message::Find);

                if picked {
                    self.stock(sources.vfs, &[]);
                }

                return task;
            }
        }

        Task::none()
    }

    pub fn options_open(&self) -> bool {
        self.options.is_open
    }

    pub fn history_open(&self) -> bool {
        self.history.is_open
    }

    pub fn plan_open(&self) -> bool {
        self.planner.is_open
    }

    pub fn peek_open(&self) -> bool {
        self.peek.is_open
    }

    pub fn odds_open(&self) -> bool {
        self.odds.is_open
    }

    pub fn odds_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.odds.is_open.then(|| self.odds.view(window, self.listing()).map(Message::Odds))
    }

    pub fn peek_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.peek.is_open.then(|| self.peek.view(window, self.grid.peeks(), &self.units).map(Message::Peek))
    }

    pub fn targets_open(&self) -> bool {
        self.planner.is_open && self.planner.targets_open
    }

    pub fn plan_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.planner.is_open.then(|| self.planner.view(window, &self.units).map(Message::Plan))
    }

    pub fn targets_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.planner.targets_view(window, &self.units).filter(|_| self.planner.is_open).map(|view| view.map(Message::Plan))
    }

    pub fn options_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        let force = options::Force {
            on: self.forcing(),
            native: self.banner().is_some_and(|banner| banner.guaranteed.is_some()),
            available: self.listing().is_some(),
        };

        self.options.is_open.then(|| self.options.view(window, &self.length_text, DEFAULT_ROWS_HINT, &self.future_text, force).map(Message::Options))
    }

    pub fn history_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.history.is_open.then(|| self.history.view(window, &self.ledger, &self.units).map(Message::History))
    }

    pub fn unit_open(&self) -> bool {
        self.find.picker_open()
    }

    pub fn unit_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.find.picker_open().then(|| self.find.picker_view(window, self.banner(), &self.units).map(Message::Find))
    }

    fn dropdown(&self) -> Element<'_, Message> {
        let listing = self.listing();
        let width = Length::Fixed(self.menu_width);

        let label = listing.map_or_else(|| IDLE_LABEL.to_owned(), Listing::name);
        let mut shown = text(label).size(sizing::TEXT_SIZE).width(Length::Fill);

        if let Some(color) = marked(listing.and_then(|listing| listing.special)) {
            shown = shown.color(color);
        }

        let opened = listing.is_some_and(|listing| self.opening == Some((listing.set, listing.starts)));
        let stuck = self.stuck;

        let closed = button(row![shown, text(ARROW).size(sizing::TEXT_SIZE)].spacing(8).align_y(Alignment::Center))
            .width(width)
            .padding(CLOSED_PADDING)
            .style(move |theme: &Theme, status| {
                let edge = if stuck { Some(theme.palette().danger) } else { opened.then_some(grid::PLAN_COLOR) };

                outlined(closed_style(theme, status), edge)
            })
            .on_press_maybe((!self.locked).then_some(Message::Toggle));
        let closed: Element<'_, Message> = if self.locked { hover_hint(closed, LOCKED_NOTE) } else { closed.into() };

        let range = listing.map_or_else(|| IDLE_RANGE.to_owned(), Listing::range);
        let range = text(range).size(RANGE_SIZE).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) });

        let mut menu = None;

        if self.open {
            let mut list = Column::new().spacing(LIST_SPACING).padding(LIST_PADDING).width(Length::Fill);

            for entry in &self.entries {
                let shown: Element<'_, Message> = match entry {
                    Entry::Heading(section) => Element::from(
                        row![
                            text(heading(*section)).size(HEADING_SIZE).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) }),
                            rule::horizontal(1),
                        ]
                        .spacing(8)
                        .padding(HEADING_PADDING)
                        .align_y(Alignment::Center),
                    ),
                    Entry::Banner(index) => {
                        let Some(listing) = self.catalog.listings.get(*index) else {
                            continue;
                        };

                        let mut named = text(listing.name()).size(sizing::TEXT_SIZE).width(Length::Fill);

                        if let Some(color) = marked(listing.special) {
                            named = named.color(color);
                        }

                        let date = text(listing.range()).size(DATE_SIZE).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) });

                        let chosen = self.selected == Some(*index);
                        let opening = self.opening == Some((listing.set, listing.starts));

                        button(column![named, date])
                            .width(Length::Fill)
                            .padding(ROW_PADDING)
                            .style(move |theme: &Theme, status| outlined(row_style(chosen)(theme, status), opening.then_some(grid::PLAN_COLOR)))
                            .on_press(Message::Pick(*index))
                            .into()
                    }
                };

                list = list.push(shown);
            }

            menu = Some(scroll_menu(list, MENU_ID));
        }

        container(column![dropdown(closed, menu), range].spacing(4).align_x(Horizontal::Center)).width(Length::Fill).align_x(Horizontal::Center).into()
    }

    fn header(&self) -> Element<'_, Message> {
        let mut bar = row![].spacing(6);

        for (tab, label) in [(Tab::Track, "Track"), (Tab::Owned, "Owned"), (Tab::Find, "Find")] {
            let chosen = self.tab == tab;
            let available = tab != Tab::Find || !self.planner.active();

            let pressed = button(theme::centered_text(label).size(TAB_SIZE))
                .width(Length::Fixed(TAB_WIDTH))
                .height(Length::Fixed(TAB_HEIGHT))
                .on_press_maybe(available.then_some(Message::Tab(tab)))
                .style(move |theme: &Theme, status| theme::header_toggle_button(theme, status, chosen, available));

            bar = bar.push(if available { Element::from(pressed) } else { hover_hint(pressed, FIND_NOTE) });
        }

        container(bar).width(Length::Fill).align_x(Horizontal::Center).padding([TAB_PADDING, 0.0]).into()
    }

    fn banner_art(&self) -> Element<'_, Message> {
        let art: Element<'_, Message> = match &self.image {
            Some(handle) => iced_image(handle.clone()).width(Length::Fill).content_fit(ContentFit::Contain).into(),
            None => container(Space::new()).width(Length::Fill).height(Length::Fixed(BANNER_HEIGHT)).style(theme::outlined_card_container).into(),
        };

        container(container(art).max_width(BANNER_WIDTH)).width(Length::Fill).align_x(Horizontal::Center).into()
    }

    fn ownership(&self) -> Element<'_, Message> {
        let own = |index: usize| {
            let held = self.rarities.get(index).is_some_and(|list| list.iter().any(|id| self.owned.contains(id)));
            let category = CATEGORIES[index];

            if !held {
                return theme::sized_button(format!("Own All {category}"), OWN_WIDTH, theme::primary_button).on_press(Message::OwnAll(index));
            }

            let label = if self.wipe.get() == Some(&index) { "Continue?".to_owned() } else { format!("Own No {category}") };

            theme::sized_button(label, OWN_WIDTH, theme::danger_button).on_press(Message::OwnNone(index))
        };

        let exported = self.exported.get().copied();
        let imported = self.imported.get().copied();
        let export_label = exported.map_or("Export Owned", |saved| if saved { "Exported!" } else { "Failed!" });
        let import_label = imported.map_or("Import Owned", |loaded| if loaded { "Imported!" } else { "Failed!" });

        let files = row![
            theme::sized_button(export_label, OWN_WIDTH, theme::feedback_button_style(exported)).on_press(Message::ExportOwned),
            theme::sized_button(import_label, OWN_WIDTH, theme::feedback_button_style(imported)).on_press(Message::ImportOwned),
        ]
        .spacing(SPACING);

        let rows = column![row![own(0), own(1), own(2), own(3)].spacing(SPACING), files].spacing(SPACING).align_x(Horizontal::Center);

        container(rows).width(Length::Fill).align_x(Horizontal::Center).padding(Padding::default().top(SPACING)).into()
    }

    fn version_prompt(&self) -> Option<Element<'_, Message>> {
        if self.foreign {
            let note = text(FOREIGN_NOTE).size(13).style(|theme: &Theme| text::Style { color: Some(theme.palette().danger) });

            return Some(container(note).width(Length::Fill).align_x(Horizontal::Center).into());
        }

        let typed = self.asked.as_ref()?;

        let prompt = row![
            text("Game Version").size(13),
            text_input("X.Y.Z", typed).on_input(Message::VersionTyped).on_submit(Message::VersionRetry).size(12).width(Length::Fixed(VERSION_WIDTH)).style(theme::rounded_input),
            theme::sized_button("Retry", theme::POPUP_ACTION_BUTTON_WIDTH, theme::primary_button).on_press_maybe((!self.refreshing).then_some(Message::VersionRetry)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        Some(container(prompt).width(Length::Fill).align_x(Horizontal::Center).into())
    }

    fn tracking(&self) -> Element<'_, Message> {
        responsive(move |size| self.tracks(size)).into()
    }

    fn tracks(&self, size: Size) -> Element<'_, Message> {
        let height = size.height;
        let refresh = theme::sized_button(if self.refreshing { "Refreshing..." } else { "Refresh" }, SEED_BUTTON, theme::primary_button)
            .on_press_maybe((self.account && !self.refreshing).then_some(Message::Refresh));
        let refresh: Element<'_, Message> = if self.account { refresh.into() } else { hover_hint(refresh, NO_ACCOUNT) };

        let seed = row![
            text_input("Seed...", &self.seed).on_input(Message::SeedChanged).style(theme::rounded_input).width(Length::Fixed(SEED_WIDTH)),
            pick_list(AREAS, self.region.map(Area), Message::Region).width(Length::Fixed(AREA_WIDTH)).style(theme::combo_box).menu_style(theme::combo_box_menu),
        ]
        .spacing(SPACING)
        .align_y(Alignment::Center);
        let buttons = row![
            refresh,
            theme::sized_button("Plan", SEED_BUTTON, if self.planner.active() { theme::primary_button } else { theme::neutral_button }).on_press(Message::OpenPlan),
            theme::sized_button("Peek", SEED_BUTTON, theme::primary_button).on_press(Message::OpenPeek),
            theme::sized_button("Odds", SEED_BUTTON, theme::primary_button).on_press(Message::OpenOdds),
            theme::sized_button("History", SEED_BUTTON, theme::primary_button).on_press(Message::OpenHistory),
            theme::sized_button("Options", SEED_BUTTON, theme::primary_button).on_press(Message::OpenOptions),
        ]
        .spacing(SPACING)
        .align_y(Alignment::Center);

        let mut page = column![
            self.banner_art(),
            self.dropdown(),
            container(seed).width(Length::Fill).align_x(Horizontal::Center),
            container(buttons).width(Length::Fill).align_x(Horizontal::Center),
        ]
        .spacing(SPACING)
        .padding(SPACING);

        if let Some(prompt) = self.version_prompt() {
            page = page.push(prompt);
        }

        let room = ((size.width - SPACING * 2.0 - self.grid.width() - SCROLL_ROOM * 2.0) / 2.0).min(LANE_MAX);
        let lane = if self.grid.lanes() && room >= LANE_MIN { room } else { 0.0 };
        let wide = self.grid.width() + lane * 2.0 + SCROLL_ROOM;
        let viewport = (height - grid::HEADER_HEIGHT).max(0.0);
        let body = smooth_scroll(
            scrollable(self.grid.view(&self.units, self.owning(), viewport, lane).map(Message::Grid))
                .id(Id::new(TRACK_ID))
                .on_scroll(|viewport| Message::Grid(grid::Message::Scrolled(viewport.absolute_offset().y)))
                .height(Length::Fill)
                .width(Length::Fixed(wide)),
        );
        let table = container(column![self.grid.header(wide, lane), body].width(Length::Fixed(wide)))
            .padding(Padding::default().left(BLOCK_BORDER).right(BLOCK_BORDER).bottom(BLOCK_BORDER))
            .width(Length::Fixed(wide + BLOCK_BORDER * 2.0))
            .height(Length::Fixed(height))
            .style(block);

        smooth_scroll(
            scrollable(column![page, container(row![Space::new().width(Length::Fixed(SCROLL_ROOM)), table]).width(Length::Fill).align_x(Horizontal::Center)].width(Length::Fill))
                .id(Id::new(PAGE_ID))
                .on_scroll(|viewport| Message::PageScrolled(viewport.absolute_offset().y))
                .height(Length::Fill)
                .width(Length::Fill),
        )
        .into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let body = match self.tab {
            Tab::Track => self.tracking(),
            Tab::Owned => column![self.ownership(), self.collection.view(OWNED_SCROLL, &self.units, owned::Decor::Owning(self.owning())).map(Message::Owned)].width(Length::Fill).height(Length::Fill).into(),
            Tab::Find => smooth_scroll(
                scrollable(column![self.banner_art(), self.dropdown(), self.find.view(self.banner(), &self.units).map(Message::Find)].spacing(12).padding(SPACING))
                    .height(Length::Fill)
                    .width(Length::Fill),
            )
            .into(),
        };

        let page = column![self.header(), rule::horizontal(1), body].width(Length::Fill).height(Length::Fill);
        let mut area = mouse_area(page);

        if self.open || self.grid.menu_open() {
            area = area.on_press(Message::Fold);
        }

        if self.grid.dragging() {
            area = area.on_release(Message::Grid(grid::Message::Release));
        }

        if self.grid.grabbing() {
            area = area.interaction(mouse::Interaction::Grabbing);
        }

        if self.tab != Tab::Find {
            return area.into();
        }

        let area = area.on_move(|at| Message::Find(find::Message::Moved(at))).on_release(Message::Find(find::Message::Released));
        let area = if self.find.dragging() { area.interaction(mouse::Interaction::Grabbing) } else { area };

        stack![area, self.find.ghost(&self.units).map(Message::Find)].width(Length::Fill).height(Length::Fill).into()
    }
}
