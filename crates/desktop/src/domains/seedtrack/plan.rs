use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::image::Handle;
use iced::widget::{button, column, container, image as iced_image, mouse_area, pick_list, row, scrollable, stack, text, text_input, Column, Row, Space};
use iced::{Alignment, Border, Color, Element, Length, Size, Task, Theme};

use codex::gacha::{draw, pull, seed_at, walk, Banner, Pulled, Spot, Stride, Track, GUARANTEED_DRAW, STEP_UP_DRAW};
use foundry::domains::seedtrack::{self, Aim, Bill, Budget, Charge, Goal, Listing, Market, Priority, Pull, Reserve, Resource, Shortfall, Special, Tally, Venue};

use crate::app::state::{NewUnits, PlanMode, PlanResult, PlanStep, SeedPlan};
use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL};
use crate::widget::{dropdown, entry_combo_row, entry_row, hover_hint, popup, section, smooth_scroll};

use super::owned::{self, Decor};
use super::{closed_style, grid, id_label, row_style, scroll_menu, Unit, ARROW, FUTURE_BASE, LIST_PADDING, LIST_SPACING, MAX_ROWS, ROW_PADDING};

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::SeedtrackPlan, Size::new(560.0, 640.0));
const TARGETS: popup::Spec = popup::Spec::new(popup::Kind::SeedtrackTargets, Size::new(680.0, 560.0));
pub(super) const TARGETS_SCROLL: &str = "seedtrack-targets";
const MENU_ID: &str = "seedtrack-plans";
const DEFAULT_RANGE: usize = 500;
const RANGE_HINT: &str = "500";
const DEFAULT_LIMIT: u32 = 50;
const LIMIT_HINT: &str = "50";
const NUMBER_HINT: &str = "0";
const LABEL_WIDTH: f32 = 190.0;
const YEAR_WIDTH: f32 = 84.0;
const MONTH_WIDTH: f32 = 76.0;
const DAY_WIDTH: f32 = 64.0;
const DATE_GAP: f32 = 4.0;
const MINUS: f32 = 16.0;
const MINUS_SIZE: f32 = 13.0;
const AREA_PADDING: f32 = 8.0;
const SCROLLBAR_SPACING: f32 = 6.0;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const NO_TARGETS: &str = "No targets yet";
const NO_YIELD: &str = "No targets obtained";
const NUMBER_LENGTH: usize = 9;
const SPACING: f32 = 14.0;
const NAME_SIZE: f32 = 14.0;
const NOTE_SIZE: f32 = 13.0;
const ICON_WIDTH: f32 = 56.0;
const ICON_HEIGHT: f32 = 43.0;
const COUNT_SIZE: f32 = 10.0;
const COUNT_FILL: f32 = 0.66;
const ACTION_WIDTH: f32 = 220.0;
const EMPTY_NOTE: &str = "Select a plan!";
const UNSELECTED: &str = "No Plan Selected";
const UNOFFERED: &str = "No banner in the frame offers every target";
const SUCCESS: &str = "SUCCESS: Found plan to obtain targets within budget";
const WORKING: &str = "WORKING: Budget available but targets not obtained";
const TIME_TRAVEL: &str = "ERROR: Can not time travel backwards";
const NO_BUDGET: &str = "No budget to plan with!";
const VERDICT_SIZE: f32 = 16.0;
const GAP_SPACE: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    CatFood,
    Tickets,
    Platinum,
    Legend,
    PlatinumDodges,
    LegendDodges,
    Range,
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Year,
    Month,
    Day,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Month(u32);

type Day = (i32, u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    Zero,
    One,
    Two,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preference(Priority);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hoard(Reserve);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aiming(Aim);

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Toggle,
    Fold,
    Pick(usize),
    Clear,
    New,
    Delete,
    DeleteExpired,
    Name(String),
    Field(Field, String),
    HalfElevens(Count),
    HalfSingles(Count),
    Mode(PlanMode),
    Prefer(Preference),
    Hoard(Hoard),
    Novelty(NewUnits),
    Aim(Aiming),
    Date(Edge, Part, i32),
    Unask(u32),
    OpenTargets,
    Targets(popup::Message),
    Catalog(owned::Message),
    Search,
    OverwriteExpired,
    Searched(u32, bool, Box<Option<PlanResult>>),
    FeedbackExpired,
}

#[derive(Default)]
pub(super) struct Overlay {
    pub(super) view: grid::PlanView,
    pub(super) wanted: Vec<PathBuf>,
    pub(super) segments: Vec<(usize, (u32, i64))>,
    pub(super) opening: Option<(u32, i64)>,
    pub(super) offset: usize,
    pub(super) walk: Option<Walk>,
}

pub(super) struct Scene<'a> {
    pub(super) seed: Option<u32>,
    pub(super) last: Option<u32>,
    pub(super) listings: &'a [Listing],
    pub(super) arts: &'a HashMap<PathBuf, (Handle, Option<Handle>)>,
    pub(super) selected: Option<usize>,
    pub(super) rows: usize,
    pub(super) stuck: bool,
}

pub(super) struct Walk {
    head: Spot,
    last: Option<u32>,
    offset: usize,
    banner: (u32, i64),
    pull: Pull,
    multi: Pull,
    at: i64,
    strides: Vec<Stride>,
    offers: HashMap<Spot, Pulled>,
}

impl Walk {
    fn single(&self, stride: &Stride) -> PlanStep {
        PlanStep { banner: self.banner, pull: self.pull, at: self.at, rolls: vec![(stride.spot.0 + self.offset, stride.unit)], next: stride.next.0 + self.offset, paid: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Ready,
    Failed,
    Identical,
}

fn same_course(held: &[PlanStep], fresh: &[PlanStep]) -> bool {
    held.len() == fresh.len() && held.iter().zip(fresh).all(|(held, fresh)| (held.banner, held.pull, &held.rolls, held.next) == (fresh.banner, fresh.pull, &fresh.rolls, fresh.next))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Change {
    None,
    Standing,
    Track,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Good,
    Bad,
    Working,
}

#[derive(Default)]
struct Standing {
    tally: Tally,
    budget: Budget,
    verdict: Option<(String, Tone)>,
}

pub(super) struct Context<'a> {
    pub(super) seed: Option<u32>,
    pub(super) last: Option<u32>,
    pub(super) listings: &'a [Listing],
    pub(super) units: &'a HashMap<u32, Unit>,
    pub(super) rarities: &'a [Vec<u32>; 4],
    pub(super) owned: &'a BTreeSet<u32>,
}

struct Job {
    id: u32,
    abort: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct Planner {
    pub(super) plans: Vec<SeedPlan>,
    pub(super) current: Option<usize>,
    pub(super) is_open: bool,
    pub(super) targets_open: bool,
    popup: popup::State,
    targets: popup::State,
    catalog: owned::State,
    menu: bool,
    armed: Slot<()>,
    overwrite: Slot<()>,
    job: Option<Job>,
    feedback: Slot<Outcome>,
    span: Option<(Day, Day)>,
    framed: [Vec<u32>; 4],
    standing: Standing,
}

impl fmt::Display for PlanMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Manual => "Manual",
            Self::Automatic => "Automatic",
        })
    }
}

impl fmt::Display for Aiming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Aim::Targets => "Targets",
            Aim::Budget => "Budget",
        })
    }
}

impl fmt::Display for NewUnits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ignore => "Ignore",
            Self::Pursue => "Pursue",
        })
    }
}

impl fmt::Display for Month {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MONTHS.get(self.0.saturating_sub(1) as usize).copied().unwrap_or(""))
    }
}

impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Zero => "Zero",
            Self::One => "One",
            Self::Two => "Two",
        })
    }
}

impl fmt::Display for Hoard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Reserve::Legend => "Legend",
            Reserve::Uber => "Uber",
        })
    }
}

impl fmt::Display for Preference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Priority::Tickets => "Rare Tickets",
            Priority::CatFood => "Cat Food",
        })
    }
}

impl Count {
    const ALL: [Self; 3] = [Self::Zero, Self::One, Self::Two];

    const fn of(value: u32) -> Self {
        match value {
            0 => Self::Zero,
            1 => Self::One,
            _ => Self::Two,
        }
    }

    const fn value(self) -> u32 {
        match self {
            Self::Zero => 0,
            Self::One => 1,
            Self::Two => 2,
        }
    }
}

type Stall = (Banner, i64, i64, Venue, (u32, i64));

const MODES: [PlanMode; 2] = [PlanMode::Manual, PlanMode::Automatic];
const PREFERENCES: [Preference; 2] = [Preference(Priority::Tickets), Preference(Priority::CatFood)];
const HOARDS: [Hoard; 2] = [Hoard(Reserve::Legend), Hoard(Reserve::Uber)];
const NOVELTIES: [NewUnits; 2] = [NewUnits::Ignore, NewUnits::Pursue];
const AIMS: [Aiming; 2] = [Aiming(Aim::Targets), Aiming(Aim::Budget)];
const OVER_BUDGET: &str = "Could not obtain every target within budget";

fn number(typed: &str) -> u32 {
    typed.parse().unwrap_or(0)
}

fn budget(plan: &SeedPlan) -> Budget {
    Budget {
        cat_food: number(&plan.cat_food),
        tickets: number(&plan.tickets),
        half_elevens: plan.half_elevens,
        half_singles: plan.half_singles,
        platinum: number(&plan.platinum),
        legend: number(&plan.legend),
        platinum_dodges: number(&plan.platinum_dodges),
        legend_dodges: number(&plan.legend_dodges),
    }
}

fn venue(listing: &Listing) -> Venue {
    match listing.special {
        Some(Special::Platinum) => Venue::Platinum,
        Some(Special::Legend) => Venue::Legend,
        None => Venue::Rare { tickets: listing.tickets },
    }
}

fn weak(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style { color: Some(theme::weak_text_color(theme)) }
}

fn short(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style { color: Some(theme.palette().danger) }
}

fn parsed(typed: &str) -> Option<Day> {
    let mut parts = typed.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;

    Some((year, month, day))
}

fn written(day: Day) -> String {
    format!("{:04}-{:02}-{:02}", day.0, day.1, day.2)
}

fn clamped(day: Day, (low, high): (Day, Day)) -> Day {
    let fitted = (day.0, day.1.clamp(1, 12), day.2.clamp(1, seedtrack::days_in(day.0, day.1.clamp(1, 12))));

    fitted.clamp(low, high)
}

fn edited(day: Day, part: Part, value: i32) -> Day {
    let value = u32::try_from(value).unwrap_or(1);

    match part {
        Part::Year => (i32::try_from(value).unwrap_or(day.0), day.1, day.2),
        Part::Month => (day.0, value, day.2),
        Part::Day => (day.0, day.1, value),
    }
}

fn worth(units: &HashMap<u32, Unit>, owned: &BTreeSet<u32>) -> (Vec<u32>, Vec<bool>, Vec<u8>) {
    let real = || units.iter().filter(|(id, _)| **id < FUTURE_BASE);
    let size = real().map(|(id, _)| *id as usize + 1).max().unwrap_or(0);
    let (mut worth, mut held, mut rarity) = (vec![0; size], vec![false; size], vec![0; size]);

    for (id, unit) in real() {
        worth[*id as usize] = unit.np;
        held[*id as usize] = owned.contains(id);
        rarity[*id as usize] = u8::try_from(unit.tier).unwrap_or(0);
    }

    (worth, held, rarity)
}

fn items(bill: &Bill, budget: &Budget) -> [(&'static str, u32, u32); 8] {
    [
        ("Cat Food", bill.cat_food, budget.cat_food),
        ("Rare Tickets", bill.tickets, budget.tickets),
        ("Half-Off 11-Draws", bill.half_elevens, budget.half_elevens),
        ("Half-Off Single Draws", bill.half_singles, budget.half_singles),
        ("Platinum Tickets", bill.platinum, budget.platinum),
        ("Platinum Dodges", bill.platinum_dodges, budget.platinum_dodges),
        ("Legend Tickets", bill.legend, budget.legend),
        ("Legend Dodges", bill.legend_dodges, budget.legend_dodges),
    ]
}

fn exceeded(bill: &Bill, budget: &Budget) -> Option<&'static str> {
    items(bill, budget).into_iter().find(|(_, used, held)| used > held).map(|(label, _, _)| label)
}

fn reason(missing: Shortfall, result: &PlanResult) -> String {
    match missing {
        Shortfall::Range => format!("Exceeded defined range {}", result.rows),
        Shortfall::Limit => format!("Could not find a target within {} cells of another", result.limit),
        Shortfall::Unoffered => UNOFFERED.to_owned(),
        Shortfall::Budget => OVER_BUDGET.to_owned(),
    }
}

fn judged(plan: &SeedPlan, tally: &Tally, budget: &Budget, stuck: bool) -> Option<(String, Tone)> {
    let manual = plan.mode == PlanMode::Manual;

    if manual && stuck {
        return Some((TIME_TRAVEL.to_owned(), Tone::Bad));
    }

    let result = plan.result.as_ref();

    if !manual {
        let result = result?;

        if let Some(missing) = result.shortfall.filter(|_| !tally.complete) {
            return Some((format!("FAILURE: {}", reason(missing, result)), Tone::Bad));
        }
    }

    if let Some(label) = exceeded(&tally.bill, budget) {
        return Some((format!("FAILURE: Exceeded {label} budget"), Tone::Bad));
    }

    Some(if tally.complete { (SUCCESS.to_owned(), Tone::Good) } else { (WORKING.to_owned(), Tone::Working) })
}

pub(super) fn toned(tone: Tone) -> impl Fn(&Theme) -> iced::widget::text::Style {
    move |theme: &Theme| {
        let palette = theme.palette();

        iced::widget::text::Style {
            color: Some(match tone {
                Tone::Good => palette.success,
                Tone::Bad => palette.danger,
                Tone::Working => palette.warning,
            }),
        }
    }
}

fn targets(plan: &SeedPlan) -> Vec<(u32, u32)> {
    plan.targets.iter().filter(|(_, count)| **count > 0).map(|(unit, count)| (*unit, *count)).collect()
}

fn keyed(listings: &[Listing]) -> HashMap<(u32, i64), &Listing> {
    listings.iter().map(|listing| ((listing.set, listing.starts), listing)).collect()
}

fn single(venue: Venue) -> Pull {
    match venue {
        Venue::Platinum => Pull::Platinum,
        Venue::Legend => Pull::Legend,
        Venue::Rare { .. } => Pull::Single,
    }
}

fn open_special(listings: &[Listing], special: Special, at: i64) -> Option<&Listing> {
    listings.iter().find(|listing| listing.special == Some(special) && listing.starts <= at && at < listing.ends)
}

fn rolled_on<'a>(step: &PlanStep, keyed: &HashMap<(u32, i64), &'a Listing>, listings: &'a [Listing]) -> Option<(&'a Listing, Pull)> {
    let home = keyed.get(&step.banner).copied()?;
    let single = matches!(step.pull, Pull::Single | Pull::Platinum | Pull::Legend);
    let moved = match step.paid {
        Some(Resource::Platinum) if single && home.special != Some(Special::Platinum) => open_special(listings, Special::Platinum, step.at).map(|listing| (listing, Pull::Platinum)),
        Some(Resource::Legend) if single && home.special != Some(Special::Legend) => open_special(listings, Special::Legend, step.at).map(|listing| (listing, Pull::Legend)),
        _ => None,
    };

    moved.or(Some((home, step.pull)))
}

fn choices(step: &PlanStep, keyed: &HashMap<(u32, i64), &Listing>, listings: &[Listing]) -> [bool; 4] {
    let Some(home) = keyed.get(&step.banner).filter(|_| matches!(step.pull, Pull::Single | Pull::Platinum | Pull::Legend)) else {
        return [false; 4];
    };

    let rare = home.special.is_none();

    [rare, rare && home.tickets, open_special(listings, Special::Platinum, step.at).is_some(), open_special(listings, Special::Legend, step.at).is_some()]
}

fn replay(result: &mut PlanResult, from: usize, listings: &[Listing]) {
    let keyed = keyed(listings);
    let mut last = from.checked_sub(1).and_then(|index| result.steps.get(index)).and_then(|step| step.rolls.last()).map(|(_, unit)| *unit).or(result.last);

    let Some(mut at) = result.steps.get(from).and_then(|step| step.rolls.first()).map(|(spot, _)| *spot) else {
        return;
    };

    let mut state = seed_at(result.seed, Spot(at));

    for index in from..result.steps.len() {
        let rolled = result.steps.get(index).and_then(|step| {
            let (listing, kind) = rolled_on(step, &keyed, listings)?;
            let banner = &listing.banner;

            match kind {
                Pull::Eleven | Pull::Fifteen if banner.guaranteed.is_some() => pull(banner, state, Spot(at), last).map(|pulled| {
                    let rolls: Vec<(usize, u32)> = pulled.rolls.iter().map(|(spot, unit)| (spot.0, *unit)).collect();

                    (rolls, pulled.next.0, seed_at(state, Spot(pulled.next.0 - at)))
                }),
                _ => {
                    let (mut held, mut spot, mut kept, mut rolls) = (state, at, last, Vec::with_capacity(step.rolls.len()));

                    for _ in 0..step.rolls.len() {
                        let drawn = draw(banner, held, kept, None)?;

                        rolls.push((spot, drawn.unit));
                        held = drawn.end;
                        spot += drawn.spent;
                        kept = Some(drawn.unit);
                    }

                    Some((rolls, spot, held))
                }
            }
        });

        let (Some((rolls, next, after)), Some(step)) = (rolled, result.steps.get_mut(index)) else {
            result.steps.truncate(index);
            return;
        };

        last = rolls.last().map(|(_, unit)| *unit).or(last);
        step.rolls = rolls;
        step.next = next;
        at = next;
        state = after;
    }
}

impl Planner {
    fn plan(&self) -> Option<&SeedPlan> {
        self.plans.get(self.current?)
    }

    fn plan_mut(&mut self) -> Option<&mut SeedPlan> {
        self.plans.get_mut(self.current?)
    }

    pub(super) fn bound(&mut self, listings: &[Listing]) {
        let now = seedtrack::now();
        let today = seedtrack::calendar(now);
        let farthest = listings.iter().filter(|listing| listing.tickets && listing.ends > now).map(|listing| seedtrack::calendar(listing.ends)).max();

        self.span = farthest.filter(|farthest| *farthest >= today).map(|farthest| (today, farthest));
    }

    fn frame(&self, plan: &SeedPlan) -> Option<(Day, Day)> {
        let span = self.span?;
        let start = parsed(&plan.from).map_or(span.0, |day| clamped(day, span));
        let end = parsed(&plan.until).map_or(span.1, |day| clamped(day, span));

        Some((start, end.max(start)))
    }

    fn stamps(&self, plan: &SeedPlan) -> (i64, i64) {
        let now = seedtrack::now();

        self.frame(plan).map_or((now, i64::MAX), |(start, end)| {
            let from = seedtrack::date_stamp(&written(start), false).map_or(now, |from| from.max(now));
            let until = seedtrack::date_stamp(&written(end), true).unwrap_or(i64::MAX);

            (from, until)
        })
    }

    fn reframe(&mut self, ctx: &Context<'_>) {
        let Some(plan) = self.plan() else {
            return;
        };

        let (from, until) = self.stamps(plan);
        let offered: HashSet<u32> =
            ctx.listings.iter().filter(|listing| listing.starts < until && listing.ends > from).flat_map(|listing| listing.banner.pools.iter().flatten().copied()).collect();

        self.framed = ctx.rarities.clone().map(|list| list.into_iter().filter(|id| offered.contains(id)).collect());
        self.catalog.filter(&self.framed, ctx.units);
    }

    pub(super) fn active(&self) -> bool {
        self.current.is_some()
    }

    pub(super) fn forget(&mut self) {
        if let Some(job) = self.job.take() {
            job.abort.store(true, Ordering::Relaxed);
        }

        self.menu = false;
        self.targets_open = false;
        self.armed.clear();
        self.overwrite.clear();
        self.feedback.clear();
    }

    pub(super) fn open(&mut self) {
        self.is_open = true;
        self.menu = false;
        popup::raise(POPUP.kind());
    }

    fn fresh_name(&self) -> String {
        let taken: HashSet<&str> = self.plans.iter().map(|plan| plan.name.as_str()).collect();

        (1..).map(|count| format!("Plan{count}")).find(|name| !taken.contains(name.as_str())).unwrap_or_default()
    }

    pub(super) fn update(&mut self, message: Message, ctx: &Context<'_>) -> (Task<Message>, Change) {
        match message {
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                    self.targets_open = false;
                }
            }
            Message::Toggle => self.menu = !self.menu,
            Message::Fold => self.menu = false,
            Message::Pick(index) => {
                self.menu = false;
                self.current = (index < self.plans.len()).then_some(index);
                self.armed.clear();
                self.overwrite.clear();
                self.reframe(ctx);

                return (Task::none(), Change::Track);
            }
            Message::Clear => {
                self.menu = false;
                self.current = None;
                self.armed.clear();
                self.overwrite.clear();
                self.targets_open = false;

                return (Task::none(), Change::Track);
            }
            Message::New => {
                let id = self.plans.iter().map(|plan| plan.id).max().map_or(1, |top| top + 1);

                self.plans.push(SeedPlan { id, name: self.fresh_name(), ..SeedPlan::default() });
                self.current = self.plans.len().checked_sub(1);
                self.armed.clear();
                self.overwrite.clear();
                self.reframe(ctx);

                return (Task::none(), Change::Track);
            }
            Message::Delete => {
                let Some(index) = self.current else {
                    return (Task::none(), Change::None);
                };

                if !self.armed.take(&()) {
                    return (self.armed.set((), Message::DeleteExpired), Change::None);
                }

                let removed = self.plans.remove(index);

                if let Some(job) = self.job.as_ref().filter(|job| job.id == removed.id) {
                    job.abort.store(true, Ordering::Relaxed);
                }

                self.current = None;
                self.targets_open = false;

                return (Task::none(), Change::Track);
            }
            Message::DeleteExpired => self.armed.expire(),
            Message::Name(name) => {
                if let Some(plan) = self.plan_mut() {
                    plan.name = name;
                }
            }
            Message::Field(field, typed) => {
                if let Some(plan) = self.plan_mut() {
                    edit(plan, field, &typed);
                }

                return (Task::none(), Change::Standing);
            }
            Message::HalfElevens(count) => {
                if let Some(plan) = self.plan_mut() {
                    plan.half_elevens = count.value();
                }

                return (Task::none(), Change::Standing);
            }
            Message::HalfSingles(count) => {
                if let Some(plan) = self.plan_mut() {
                    plan.half_singles = count.value();
                }

                return (Task::none(), Change::Standing);
            }
            Message::Mode(mode) => {
                if let Some(plan) = self.plan_mut() {
                    plan.mode = mode;
                }

                return (Task::none(), Change::Track);
            }
            Message::Prefer(preference) => {
                if let Some(plan) = self.plan_mut() {
                    plan.priority = preference.0;
                }

                return (Task::none(), Change::Standing);
            }
            Message::Hoard(hoard) => {
                if let Some(plan) = self.plan_mut() {
                    plan.reserve = hoard.0;
                }
            }
            Message::Novelty(chosen) => {
                if let Some(plan) = self.plan_mut() {
                    plan.new_units = chosen;
                }
            }
            Message::Aim(chosen) => {
                if let Some(plan) = self.plan_mut() {
                    plan.aim = chosen.0;
                }
            }
            Message::OpenTargets => {
                if self.current.is_some() {
                    self.targets_open = true;
                    self.reframe(ctx);
                    popup::raise(TARGETS.kind());
                }
            }
            Message::Date(edge, part, value) => {
                let Some((start, end)) = self.plan().and_then(|plan| self.frame(plan)) else {
                    return (Task::none(), Change::None);
                };

                let Some(span) = self.span else {
                    return (Task::none(), Change::None);
                };

                let (start, end) = match edge {
                    Edge::Start => {
                        let start = clamped(edited(start, part, value), span);

                        (start, end.max(start))
                    }
                    Edge::End => {
                        let end = clamped(edited(end, part, value), span);

                        (start.min(end), end)
                    }
                };

                if let Some(plan) = self.plan_mut() {
                    plan.from = written(start);
                    plan.until = written(end);
                }

                self.reframe(ctx);

                return (Task::none(), Change::Track);
            }
            Message::Unask(id) => {
                if let Some(plan) = self.plan_mut() {
                    let count = plan.targets.get(&id).copied().unwrap_or(0).saturating_sub(1);

                    if count == 0 {
                        plan.targets.remove(&id);
                    } else {
                        plan.targets.insert(id, count);
                    }
                }

                return (Task::none(), Change::Standing);
            }
            Message::Targets(msg) => {
                if self.targets.update(msg, TARGETS) {
                    self.targets_open = false;
                }
            }
            Message::Catalog(msg) => {
                let (task, out) = self.catalog.update(msg, TARGETS_SCROLL, &self.framed, ctx.units);
                let asked = matches!(out, Some(owned::Message::Ask(..)));

                if let (Some(owned::Message::Ask(id, more)), Some(plan)) = (out, self.plan_mut()) {
                    let cap = ctx.units.get(&id).map_or(1, |unit| unit.cap);
                    let count = plan.targets.get(&id).copied().unwrap_or(0);
                    let count = if more { (count + 1).min(cap) } else { count.saturating_sub(1) };

                    if count == 0 {
                        plan.targets.remove(&id);
                    } else {
                        plan.targets.insert(id, count);
                    }
                }

                return (task.map(Message::Catalog), if asked { Change::Standing } else { Change::None });
            }
            Message::Search => {
                let replacing = self.plan().and_then(|plan| plan.result.as_ref()).is_some_and(|result| !result.steps.is_empty());

                if replacing && !self.overwrite.take(&()) {
                    return (self.overwrite.set((), Message::OverwriteExpired), Change::None);
                }

                return (self.search(ctx), Change::None);
            }
            Message::OverwriteExpired => self.overwrite.expire(),
            Message::Searched(id, found, result) => {
                if self.job.as_ref().is_none_or(|job| job.id != id) {
                    return (Task::none(), Change::None);
                }

                self.job = None;

                let Some(result) = *result else {
                    return (Task::none(), Change::None);
                };

                let Some(plan) = self.plans.iter_mut().find(|plan| plan.id == id) else {
                    return (Task::none(), Change::None);
                };

                if let Some(held) = plan.result.as_mut().filter(|held| same_course(&held.steps, &result.steps)) {
                    held.shortfall = result.shortfall;
                    held.rows = result.rows;
                    held.limit = result.limit;

                    return (self.feedback.set(Outcome::Identical, Message::FeedbackExpired), Change::Standing);
                }

                plan.result = Some(result);

                return (self.feedback.set(if found { Outcome::Ready } else { Outcome::Failed }, Message::FeedbackExpired), Change::Track);
            }
            Message::FeedbackExpired => self.feedback.expire(),
        }

        (Task::none(), Change::None)
    }

    fn search(&mut self, ctx: &Context<'_>) -> Task<Message> {
        let (Some(plan), Some(seed)) = (self.plan(), ctx.seed) else {
            return Task::none();
        };

        if self.job.is_some() || plan.mode != PlanMode::Automatic {
            return Task::none();
        }

        let targets = targets(plan);

        if targets.is_empty() {
            return Task::none();
        }

        let (worth, owned, rarity) = worth(ctx.units, ctx.owned);
        let owned = if plan.new_units == NewUnits::Pursue { owned } else { Vec::new() };
        let goal = Goal {
            seed,
            last: ctx.last,
            rows: plan.range.parse::<usize>().map_or(DEFAULT_RANGE, |rows| rows.clamp(1, MAX_ROWS)),
            from: self.stamps(plan).0,
            until: self.stamps(plan).1,
            targets,
            priority: plan.priority,
            reserve: plan.reserve,
            aim: plan.aim,
            limit: plan.limit.parse().unwrap_or(DEFAULT_LIMIT),
            budget: budget(plan),
            worth,
            owned,
            rarity,
        };

        let stalls: Vec<Stall> =
            ctx.listings.iter().map(|listing| (listing.banner.clone(), listing.starts, listing.ends, venue(listing), (listing.set, listing.starts))).collect();

        let id = plan.id;
        let abort = Arc::new(AtomicBool::new(false));
        let worker_abort = abort.clone();

        self.job = Some(Job { id, abort });
        self.feedback.clear();

        Task::perform(
            smol::unblock(move || {
                let markets: Vec<Market> = stalls.iter().map(|(banner, starts, ends, venue, _)| Market { banner, starts: *starts, ends: *ends, venue: *venue }).collect();
                let planned = seedtrack::plan(&goal, &markets, &worker_abort);

                if planned.aborted {
                    return (id, false, None);
                }

                let steps = planned
                    .steps
                    .iter()
                    .filter_map(|step| Some(PlanStep { banner: stalls.get(step.market)?.4, pull: step.pull, at: step.at, rolls: step.rolls.clone(), next: step.next, paid: None }))
                    .collect();

                let found = planned.complete && exceeded(&planned.bill, &goal.budget).is_none();

                (id, found, Some(PlanResult { seed: goal.seed, last: goal.last, steps, shortfall: planned.shortfall, rows: goal.rows, limit: goal.limit }))
            }),
            |(id, found, result)| Message::Searched(id, found, Box::new(result)),
        )
    }

    pub(super) fn automatic(&self) -> bool {
        self.plan().is_some_and(|plan| plan.mode == PlanMode::Automatic)
    }

    fn moment(&self, plan: &SeedPlan) -> i64 {
        plan.result.as_ref().and_then(|result| result.steps.last()).map_or_else(|| self.stamps(plan).0, |step| step.at)
    }

    pub(super) fn stuck(&self, listing: Option<&Listing>) -> bool {
        let Some(plan) = self.plan().filter(|plan| plan.mode == PlanMode::Manual) else {
            return false;
        };

        listing.is_some_and(|listing| listing.ends <= self.moment(plan))
    }

    pub(super) fn settle(&mut self, listings: &[Listing], stuck: bool) {
        let Some(plan) = self.plan() else {
            self.standing = Standing::default();
            return;
        };

        let keyed = keyed(listings);
        let steps = plan.result.as_ref().map_or(&[][..], |result| result.steps.as_slice());
        let seed = plan.result.as_ref().map_or(0, |result| result.seed);
        let markets: Vec<Market<'_>> = listings.iter().map(|listing| Market { banner: &listing.banner, starts: listing.starts, ends: listing.ends, venue: venue(listing) }).collect();
        let mut last = plan.result.as_ref().and_then(|result| result.last);
        let charges: Vec<Charge<'_>> = steps
            .iter()
            .map(|step| {
                let rolled = rolled_on(step, &keyed, listings);
                let pull = rolled.map_or(step.pull, |(_, kind)| kind);
                let home = keyed.get(&step.banner).filter(|home| home.special.is_none());
                let switch = matches!(pull, Pull::Platinum | Pull::Legend)
                    && step.rolls.first().is_some_and(|(spot, _)| {
                        let state = seed_at(seed, Spot(*spot));

                        home.map_or_else(|| seedtrack::switches(&markets, state, last, step.at), |home| seedtrack::doubles(&home.banner, state, last))
                    });

                last = step.rolls.last().map(|(_, unit)| *unit).or(last);

                Charge {
                    venue: rolled.map_or(Venue::Rare { tickets: false }, |(listing, _)| venue(listing)),
                    guaranteed: rolled.is_some_and(|(listing, _)| listing.banner.guaranteed.is_some()),
                    pull,
                    rolls: &step.rolls,
                    paid: step.paid,
                    switch,
                }
            })
            .collect();

        let budget = budget(plan);
        let tally = seedtrack::tally(&charges, &targets(plan), &budget, plan.priority);
        let verdict = judged(plan, &tally, &budget, stuck);

        self.standing = Standing { tally, budget, verdict };
    }

    fn locate(result: &PlanResult, seed: u32, manual: bool) -> Option<(usize, usize)> {
        let mut state = result.seed;
        let mut at = 0;

        for (index, step) in result.steps.iter().enumerate() {
            let Some(&(spot, _)) = step.rolls.first() else {
                continue;
            };

            state = seed_at(state, Spot(spot.saturating_sub(at)));
            at = spot;

            if state == seed {
                return Some((index, spot));
            }
        }

        let end = result.steps.last().map(|step| step.next)?;

        (manual && seed_at(state, Spot(end.saturating_sub(at))) == seed).then_some((result.steps.len(), end))
    }

    pub(super) fn overlay(&self, scene: &Scene<'_>) -> Overlay {
        let Some(plan) = self.plan() else {
            return Overlay::default();
        };

        let manual = plan.mode == PlanMode::Manual;
        let targeted = targets(plan);
        let met = targeted.iter().enumerate().map(|(slot, (unit, wanted))| (*unit, self.standing.tally.got.get(slot).is_some_and(|got| got >= wanted))).collect();
        let mut view = grid::PlanView { active: true, verdict: self.standing.verdict.clone(), targets: met, ..grid::PlanView::default() };

        let Some(seed) = scene.seed else {
            return Overlay { view, ..Overlay::default() };
        };

        let steps = plan.result.as_ref().map_or(&[][..], |result| result.steps.as_slice());
        let located = match plan.result.as_ref().filter(|result| !result.steps.is_empty()) {
            Some(result) => Self::locate(result, seed, manual),
            None => manual.then_some((0, 0)),
        };

        let Some((first, offset)) = located else {
            return Overlay { view, ..Overlay::default() };
        };

        let shift = |spot: usize| Spot(spot.saturating_sub(offset));
        let wanted_counts: HashMap<u32, u32> = targeted.into_iter().collect();
        let mut counted: HashMap<u32, u32> = HashMap::new();
        let mut fill = |unit: u32| {
            let Some(wanted) = wanted_counts.get(&unit) else {
                return false;
            };

            let held = counted.entry(unit).or_insert(0);
            let filling = *held < *wanted;

            *held += 1;
            filling
        };

        for (_, unit) in steps[..first].iter().flat_map(|step| &step.rolls) {
            fill(*unit);
        }

        let mut wanted = Vec::new();
        let keyed = keyed(scene.listings);
        let rolled = |step: &PlanStep| rolled_on(step, &keyed, scene.listings).map_or(step.banner, |(listing, _)| (listing.set, listing.starts));
        let opening = steps.get(first).map(rolled);
        let mut previous = opening;
        let mut segments: Vec<(usize, (u32, i64))> = opening.map(|banner| (0, banner)).into_iter().collect();
        let paid = &self.standing.tally.paid;
        let mut mirrors: Vec<grid::Callout> = Vec::new();

        for (index, step) in steps.iter().enumerate().skip(first) {
            let Some(&(begin, _)) = step.rolls.first() else {
                continue;
            };

            let key = rolled(step);
            let listing = scene.listings.iter().enumerate().find(|(_, listing)| (listing.set, listing.starts) == key);
            let tier = |unit: u32| listing.and_then(|(_, listing)| listing.banner.holds(unit)).unwrap_or(1);
            let resource = paid.get(index).copied().unwrap_or(Resource::CatFood);
            let multi = matches!(step.pull, Pull::Eleven | Pull::Fifteen);
            let options = choices(step, &keyed, scene.listings);

            if previous != Some(key) {
                segments.push((shift(begin).0, key));
            }

            if previous != Some(key)
                && let Some((_, listing)) = listing
            {
                let arts = listing.image.as_ref().and_then(|path| {
                    let held = scene.arts.get(path).cloned();

                    if held.is_none() {
                        wanted.push(path.clone());
                    }

                    held
                });

                let spot = shift(begin);
                let (art, shaded) = arts.map_or((None, None), |(art, shaded)| (Some(art), shaded));
                let across = match spot.track() {
                    Track::A => Spot::at(spot.row(), Track::B),
                    Track::B => Spot::at(spot.row() + 1, Track::A),
                };

                mirrors.push(grid::Callout { spot: across, name: listing.name(), range: listing.range(), art: shaded, dimmed: true });
                view.callouts.push(grid::Callout { spot, name: listing.name(), range: listing.range(), art, dimmed: false });
            }

            previous = Some(key);

            let forced = multi && listing.is_some_and(|(_, listing)| listing.banner.guaranteed.is_some());
            let draws = if step.pull == Pull::Fifteen { STEP_UP_DRAW } else { GUARANTEED_DRAW };
            let walked = if forced { &step.rolls[..step.rolls.len().saturating_sub(1)] } else { &step.rolls[..] };
            let at = listing.map(|(index, _)| index);

            for (position, (spot, unit)) in walked.iter().enumerate() {
                let next = walked.get(position + 1).map_or(step.next, |(spot, _)| *spot);

                view.cells.insert(
                    shift(*spot),
                    grid::PlanCell { unit: *unit, tier: tier(*unit), next: shift(next), entry: !forced, draws, listing: at, paid: resource, choices: options, filling: fill(*unit) },
                );
            }

            view.links.extend(walked.windows(2).map(|pair| (shift(pair[0].0), shift(pair[1].0))));

            match (forced, step.rolls.last(), walked.last()) {
                (true, Some(&(before, unit)), _) => {
                    let cell = grid::PlanCell { unit, tier: tier(unit), next: shift(step.next), entry: true, draws, listing: at, paid: resource, choices: [false; 4], filling: fill(unit) };

                    view.promises.insert(shift(begin), cell);
                    view.jumps.push(grid::Jump { lead: walked.last().map(|(spot, _)| shift(*spot)), before: shift(before), next: shift(step.next), unit });
                }
                (false, _, Some(&(last, _))) => view.links.push((shift(last), shift(step.next))),
                _ => (),
            }

            view.end = Some(shift(step.next));
        }

        let mut walking = None;

        if manual {
            let head = Spot(steps.last().map_or(0, |step| step.next).saturating_sub(offset));
            let listing = scene.selected.and_then(|index| scene.listings.get(index));

            view.head = Some(grid::Head { spot: head, open: !scene.stuck && listing.is_some() });
            view.end = Some(head);
            view.behind = steps.get(first..).and_then(<[PlanStep]>::last).and_then(|step| {
                let forced = matches!(step.pull, Pull::Eleven | Pull::Fifteen) && keyed.get(&step.banner).is_some_and(|listing| listing.banner.guaranteed.is_some());

                match (forced, step.rolls.first(), step.rolls.last()) {
                    (true, Some(&(begin, _)), _) => Some(grid::Target::Promise(shift(begin))),
                    (false, _, Some(&(spot, _))) => Some(grid::Target::Track(shift(spot))),
                    _ => None,
                }
            });

            if let Some(listing) = listing.filter(|_| !scene.stuck) {
                let key = (listing.set, listing.starts);

                if segments.last().is_none_or(|(_, held)| *held != key) {
                    segments.push((head.0, key));
                }

                let last = steps.last().and_then(|step| step.rolls.last()).map(|(_, unit)| *unit).or(scene.last);
                let strides = walk(&listing.banner, seed, head, last, Spot(scene.rows * 2));
                let venue = venue(listing);
                let guaranteed = matches!(venue, Venue::Rare { .. }) && listing.banner.guaranteed.is_some();
                let offers: HashMap<Spot, Pulled> = if guaranteed {
                    strides.iter().filter_map(|stride| pull(&listing.banner, stride.state, stride.spot, stride.last).map(|pulled| (stride.spot, pulled))).collect()
                } else {
                    HashMap::new()
                };

                view.reach = strides.iter().map(|stride| (stride.spot, grid::Reached { unit: stride.unit, tier: stride.tier, next: stride.next })).collect();
                view.offers = offers.iter().filter_map(|(spot, pulled)| pulled.rolls.last().map(|(_, unit)| (*spot, grid::Offer { unit: *unit, tier: pulled.tier }))).collect();

                walking = Some(Walk {
                    head,
                    last,
                    offset,
                    banner: key,
                    pull: single(venue),
                    multi: if listing.banner.step_up { Pull::Fifteen } else { Pull::Eleven },
                    at: self.moment(plan).max(listing.starts),
                    strides,
                    offers,
                });
            }
        }

        view.callouts.extend(mirrors.into_iter().filter(|mirror| segments.iter().all(|(start, _)| *start != mirror.spot.0)));

        Overlay { view, wanted, segments, opening, offset, walk: walking }
    }

    fn course(&mut self, seed: u32, last: Option<u32>) -> Option<&mut PlanResult> {
        let result = self.plan_mut()?.result.get_or_insert_with(PlanResult::default);

        if result.steps.is_empty() {
            result.seed = seed;
            result.last = last;
        }

        result.shortfall = None;
        Some(result)
    }

    pub(super) fn cut(&mut self, at: Spot, walk: &Walk, seed: u32) -> bool {
        if at >= walk.head {
            return false;
        }

        let cut = at.0 + walk.offset;
        let Some(result) = self.course(seed, walk.last) else {
            return false;
        };

        let kept = result.steps.iter().position(|step| step.rolls.iter().any(|(spot, _)| *spot >= cut)).unwrap_or(result.steps.len());
        let moved = kept < result.steps.len();

        result.steps.truncate(kept);
        moved
    }

    pub(super) fn roll(&mut self, to: Spot, through: bool, walk: &Walk, seed: u32) -> bool {
        let Some(index) = walk.strides.iter().position(|stride| stride.spot == to) else {
            return false;
        };

        let end = if through { index + 1 } else { index };

        if end == 0 {
            return false;
        }

        let Some(result) = self.course(seed, walk.last) else {
            return false;
        };

        result.steps.extend(walk.strides[..end].iter().map(|stride| walk.single(stride)));
        true
    }

    pub(super) fn guarantee(&mut self, at: Spot, walk: &Walk, seed: u32) -> bool {
        let (Some(reach), Some(pulled)) = (walk.strides.iter().position(|stride| stride.spot == at), walk.offers.get(&at)) else {
            return false;
        };

        let rolls = pulled.rolls.iter().map(|(spot, unit)| (spot.0 + walk.offset, *unit)).collect();
        let drawn = PlanStep { banner: walk.banner, pull: walk.multi, at: walk.at, rolls, next: pulled.next.0 + walk.offset, paid: None };

        let Some(result) = self.course(seed, walk.last) else {
            return false;
        };

        result.steps.extend(walk.strides[..reach].iter().map(|stride| walk.single(stride)));
        result.steps.push(drawn);
        true
    }

    pub(super) fn pay(&mut self, spot: usize, resource: Resource, listings: &[Listing]) -> bool {
        let keyed = keyed(listings);
        let Some(result) = self.plan_mut().filter(|plan| plan.mode == PlanMode::Manual).and_then(|plan| plan.result.as_mut()) else {
            return false;
        };

        let Some(index) = result.steps.iter().position(|step| step.rolls.iter().any(|(at, _)| *at == spot)) else {
            return false;
        };

        let allowed = result.steps.get(index).is_some_and(|step| Resource::CHOICES.into_iter().zip(choices(step, &keyed, listings)).any(|(held, allowed)| held == resource && allowed));

        if !allowed {
            return false;
        }

        let before: Vec<(Vec<(usize, u32)>, usize)> = result.steps[index..].iter().map(|step| (step.rolls.clone(), step.next)).collect();

        if let Some(step) = result.steps.get_mut(index) {
            step.paid = Some(resource);
        }

        replay(result, index, listings);

        if result.steps[index..].iter().map(|step| (&step.rolls, step.next)).ne(before.iter().map(|(rolls, next)| (rolls, *next))) {
            result.shortfall = None;
        }

        true
    }

    pub(super) fn view<'a>(&'a self, window: Size, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        self.popup.view("Seedtrack Plan", POPUP, window, Message::Popup, move || self.content(units), None)
    }

    pub(super) fn targets_view<'a>(&'a self, window: Size, units: &'a HashMap<u32, Unit>) -> Option<Element<'a, Message>> {
        let plan = self.plan().filter(|_| self.targets_open)?;

        Some(self.targets.view("Targets", TARGETS, window, Message::Targets, move || self.catalog.view(TARGETS_SCROLL, units, Decor::Asking(&plan.targets)).map(Message::Catalog), None))
    }

    fn picker(&self) -> Element<'_, Message> {
        let label = self.plan().map_or(UNSELECTED, |plan| plan.name.as_str());

        let closed = button(row![text(label).size(NAME_SIZE).width(Length::Fill), text(ARROW).size(NAME_SIZE)].spacing(8).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding(ROW_PADDING)
            .style(closed_style)
            .on_press_maybe((!self.plans.is_empty()).then_some(Message::Toggle));

        let mut menu = None;

        if self.menu {
            let mut list = Column::new().spacing(LIST_SPACING).padding(LIST_PADDING).width(Length::Fill);

            list = list.push(button(text(UNSELECTED).size(NAME_SIZE).style(weak)).width(Length::Fill).padding(ROW_PADDING).style(row_style(self.current.is_none())).on_press(Message::Clear));

            for (index, plan) in self.plans.iter().enumerate() {
                list = list.push(button(text(plan.name.as_str()).size(NAME_SIZE)).width(Length::Fill).padding(ROW_PADDING).style(row_style(self.current == Some(index))).on_press(Message::Pick(index)));
            }

            menu = Some(scroll_menu(list, MENU_ID));
        }

        dropdown(closed, menu).into()
    }

    fn targeted<'a>(plan: &'a SeedPlan, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        Self::shelf(plan.targets.iter().map(|(id, count)| (*id, *count)).collect(), units, true, NO_TARGETS)
    }

    fn shelf<'a>(entries: Vec<(u32, u32)>, units: &'a HashMap<u32, Unit>, removable: bool, empty: &'a str) -> Element<'a, Message> {
        let (width, height) = (Length::Fixed(ICON_WIDTH), Length::Fixed(ICON_HEIGHT));

        if entries.is_empty() {
            return container(text(empty).size(NOTE_SIZE).style(weak)).padding(AREA_PADDING).width(Length::Fill).style(theme::outlined_card_container).into();
        }

        let tiles = entries.into_iter().map(|(id, count)| {
            let unit = units.get(&id);
            let face: Element<'a, Message> = match unit.and_then(|unit| unit.icon.clone()) {
                Some(handle) => iced_image(handle).width(width).height(height).into(),
                None => container(text(unit.map_or_else(|| id_label(units, id), |unit| unit.label.clone())).size(COUNT_SIZE).center()).center_x(width).center_y(height).into(),
            };

            let color = grid::tier_color(unit.map_or(0, |unit| unit.tier));
            let outline = container(Space::new()).width(width).height(height).style(move |_: &Theme| container::Style { border: Border { color, width: 2.0, radius: 4.0.into() }, ..container::Style::default() });
            let framed = stack![face, outline].width(width).height(height);

            let badge = container(theme::bold_text(format!("\u{00d7}{count}")).size(COUNT_SIZE).color(Color::WHITE)).padding([0, 4]).style(|_: &Theme| container::Style {
                background: Some(Color { a: COUNT_FILL, ..Color::BLACK }.into()),
                border: Border::default().rounded(4.0),
                ..container::Style::default()
            });

            let mut layers = stack![framed, container(badge).width(width).height(height).align_x(Horizontal::Right).align_y(Vertical::Top).padding(2)];

            if removable {
                let minus = button(theme::bold_text("-").size(MINUS_SIZE).center().width(Length::Fill).height(Length::Fill))
                    .width(Length::Fixed(MINUS))
                    .height(Length::Fixed(MINUS))
                    .padding(0)
                    .style(theme::neutral_button)
                    .on_press(Message::Unask(id));

                layers = layers.push(container(minus).width(width).height(height).align_x(Horizontal::Right).align_y(Vertical::Bottom).padding(2));
            }

            Element::from(layers)
        });

        container(Row::with_children(tiles).spacing(6).wrap()).padding(AREA_PADDING).width(Length::Fill).style(theme::outlined_card_container).into()
    }

    fn date_row<'a>(&self, label: &'a str, edge: Edge, day: Day) -> Element<'a, Message> {
        let Some((low, high)) = self.span else {
            return row![text(label).width(Length::Fixed(LABEL_WIDTH))].into();
        };

        let years: Vec<i32> = (low.0..=high.0).collect();
        let first_month = if day.0 == low.0 { low.1 } else { 1 };
        let last_month = if day.0 == high.0 { high.1 } else { 12 };
        let months: Vec<Month> = (first_month..=last_month).map(Month).collect();
        let first_day = if (day.0, day.1) == (low.0, low.1) { low.2 } else { 1 };
        let last_day = if (day.0, day.1) == (high.0, high.1) { high.2 } else { seedtrack::days_in(day.0, day.1) };
        let days: Vec<u32> = (first_day..=last_day).collect();

        row![
            text(label).width(Length::Fixed(LABEL_WIDTH)),
            row![
                pick_list(years, Some(day.0), move |year: i32| Message::Date(edge, Part::Year, year))
                    .width(Length::Fixed(YEAR_WIDTH))
                    .style(theme::combo_box)
                    .menu_style(theme::combo_box_menu),
                pick_list(months, Some(Month(day.1)), move |month: Month| Message::Date(edge, Part::Month, i32::try_from(month.0).unwrap_or(1)))
                    .width(Length::Fixed(MONTH_WIDTH))
                    .style(theme::combo_box)
                    .menu_style(theme::combo_box_menu),
                pick_list(days, Some(day.2), move |held: u32| Message::Date(edge, Part::Day, i32::try_from(held).unwrap_or(1)))
                    .width(Length::Fixed(DAY_WIDTH))
                    .style(theme::combo_box)
                    .menu_style(theme::combo_box_menu),
            ]
            .spacing(DATE_GAP),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    }

    fn summary<'a>(&'a self, plan: &'a SeedPlan, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let Standing { tally, budget, verdict } = &self.standing;
        let got: u32 = tally.got.iter().sum();
        let wanted: u32 = targets(plan).iter().map(|(_, count)| *count).sum();

        let line = |label: &'a str, value: Element<'a, Message>| -> Element<'a, Message> { row![theme::bold_text(format!("{label}:")).size(NOTE_SIZE), value].spacing(4).into() };
        let plain = |value: String| -> Element<'a, Message> { text(value).size(NOTE_SIZE).into() };
        let spent = |used: u32, held: u32| -> Element<'a, Message> {
            let shown = text(used.to_string()).size(NOTE_SIZE);
            let shown = if used > held { shown.style(short) } else { shown };

            row![shown, text(format!("/{held}")).size(NOTE_SIZE)].into()
        };

        let mut lines = Column::new().spacing(4);

        if let Some((said, tone)) = verdict {
            lines = lines.push(theme::bold_text(said.as_str()).size(VERDICT_SIZE).style(toned(*tone)));
        }

        lines = lines.push(line("Targets", plain(format!("{got}/{wanted}"))));

        for (label, used, held) in items(&tally.bill, budget) {
            if held > 0 || used > 0 {
                lines = lines.push(line(label, spent(used, held)));
            }
        }

        lines = lines.push(Space::new().height(Length::Fixed(GAP_SPACE))).push(line("Rolls", plain(tally.bill.rolls.to_string())));

        let steps = plan.result.as_ref().map_or(&[][..], |result| result.steps.as_slice());

        if let (Some(first), Some(last)) = (steps.first(), steps.last()) {
            lines = lines.push(line("Start", plain(seedtrack::moment(first.at)))).push(line("End", plain(seedtrack::moment(last.at))));
        }

        let yielded: Vec<(u32, u32)> = targets(plan).iter().zip(&tally.got).filter(|(_, got)| **got > 0).map(|((unit, _), got)| (*unit, *got)).collect();

        lines = lines
            .push(Space::new().height(Length::Fixed(GAP_SPACE)))
            .push(theme::bold_text("Yield").size(NOTE_SIZE))
            .push(Self::shelf(yielded, units, false, NO_YIELD));

        lines.into()
    }

    fn body<'a>(&'a self, plan: &'a SeedPlan, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let field = |label: &'a str, value: &'a str, kind: Field| entry_row(label, NUMBER_HINT, value, move |typed| Message::Field(kind, typed));

        let budget = column![
            field("Cat Food", &plan.cat_food, Field::CatFood),
            field("Rare Tickets", &plan.tickets, Field::Tickets),
            entry_combo_row("Half-Off 11-Draws", "", &Count::ALL[..], Some(Count::of(plan.half_elevens)), Some(Message::HalfElevens)),
            entry_combo_row("Half-Off Single Draws", "", &Count::ALL[..], Some(Count::of(plan.half_singles)), Some(Message::HalfSingles)),
            field("Platinum Tickets", &plan.platinum, Field::Platinum),
            field("Legend Tickets", &plan.legend, Field::Legend),
            field("Platinum Dodges", &plan.platinum_dodges, Field::PlatinumDodges),
            field("Legend Dodges", &plan.legend_dodges, Field::LegendDodges),
        ]
        .spacing(8);

        let (start, end) = self.frame(plan).unwrap_or_default();
        let automatic = plan.mode == PlanMode::Automatic;

        let mut blueprint = column![
            entry_combo_row("Mode", "", &MODES[..], Some(plan.mode), Some(Message::Mode)),
            entry_combo_row("Priority", "", &PREFERENCES[..], Some(Preference(plan.priority)), Some(Message::Prefer)),
        ]
        .spacing(8);

        if automatic {
            blueprint = blueprint
                .push(entry_combo_row("Goal", "", &AIMS[..], Some(Aiming(plan.aim)), Some(Message::Aim)))
                .push(entry_combo_row("Legend Priority", "", &HOARDS[..], Some(Hoard(plan.reserve)), Some(Message::Hoard)))
                .push(entry_combo_row("New", "", &NOVELTIES[..], Some(plan.new_units), Some(Message::Novelty)));
        }

        blueprint = blueprint.push(self.date_row("Start", Edge::Start, start)).push(self.date_row("End", Edge::End, end));

        if automatic {
            blueprint = blueprint
                .push(entry_row("Range", RANGE_HINT, &plan.range, |typed| Message::Field(Field::Range, typed)))
                .push(entry_row("Limit", LIMIT_HINT, &plan.limit, |typed| Message::Field(Field::Limit, typed)));
        }

        blueprint = blueprint
            .push(
                row![text("Targets").width(Length::Fixed(LABEL_WIDTH)), theme::sized_button("Edit Targets", theme::POPUP_ACTION_BUTTON_WIDTH, theme::primary_button).on_press(Message::OpenTargets)]
                    .spacing(10)
                    .align_y(Alignment::Center),
            )
            .push(Self::targeted(plan, units));

        if automatic {
            let running = self.job.as_ref().is_some_and(|job| job.id == plan.id);
            let funds = self::budget(plan);
            let funded = funds.cat_food > 0 || funds.tickets > 0 || funds.platinum > 0 || funds.legend > 0;
            let ready = funded && !plan.targets.is_empty() && self.job.is_none();

            let action = match (running, self.feedback.get().copied()) {
                (true, _) => theme::sized_button("Searching...", ACTION_WIDTH, theme::warning_status),
                (false, _) if self.overwrite.is_set() => theme::sized_button(CONFIRM_LABEL, ACTION_WIDTH, theme::danger_button).on_press_maybe(ready.then_some(Message::Search)),
                (false, Some(Outcome::Ready)) => theme::sized_button("Plan Ready!", ACTION_WIDTH, theme::success_status).on_press_maybe(ready.then_some(Message::Search)),
                (false, Some(Outcome::Failed)) => theme::sized_button("Plan Failed!", ACTION_WIDTH, theme::danger_status).on_press_maybe(ready.then_some(Message::Search)),
                (false, Some(Outcome::Identical)) => theme::sized_button("Plan Identical!", ACTION_WIDTH, theme::warning_status).on_press_maybe(ready.then_some(Message::Search)),
                (false, None) => theme::sized_button("Start Search", ACTION_WIDTH, theme::primary_button).on_press_maybe(ready.then_some(Message::Search)),
            };

            let action: Element<'a, Message> = if funded || running { action.into() } else { hover_hint(action, NO_BUDGET) };

            blueprint = blueprint.push(container(action).width(Length::Fill).align_x(Horizontal::Center));
        }

        column![section("Budget", Length::Fill, budget), section("Blueprint", Length::Fill, blueprint), section("Summary", Length::Fill, self.summary(plan, units))].spacing(SPACING).into()
    }

    fn content<'a>(&'a self, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let wide = |label: &'a str| button(theme::centered_text(label).size(13).width(Length::Fill)).width(Length::Fill).padding([8, 10]);
        let delete = wide(if self.armed.is_set() { "Continue?" } else { "Delete Plan" }).style(theme::danger_button);

        let top = row![wide("New Plan").style(theme::primary_button).on_press(Message::New), delete.on_press_maybe(self.current.map(|_| Message::Delete))]
        .spacing(10)
        .align_y(Alignment::Center);

        let name = text_input("Plan Name...", self.plan().map_or("", |plan| plan.name.as_str())).on_input_maybe(self.current.map(|_| Message::Name)).style(theme::rounded_input);

        let body: Element<'a, Message> = match self.plan() {
            Some(plan) => self.body(plan, units),
            None => container(text(EMPTY_NOTE).size(NAME_SIZE).style(weak)).center_x(Length::Fill).padding(24).into(),
        };

        let rail = scrollable::Direction::Vertical(scrollable::Scrollbar::new().spacing(SCROLLBAR_SPACING));
        let page = column![top, self.picker(), name, smooth_scroll(scrollable(column![body, Space::new().height(Length::Fixed(SPACING))]).direction(rail).height(Length::Fill).width(Length::Fill))]
            .spacing(10)
            .padding(16)
            .width(Length::Fill)
            .height(Length::Fill);

        let area = mouse_area(page);

        if self.menu { area.on_press(Message::Fold).into() } else { area.into() }
    }
}

fn edit(plan: &mut SeedPlan, field: Field, typed: &str) {
    let digits = || typed.chars().filter(char::is_ascii_digit).take(NUMBER_LENGTH).collect::<String>();

    match field {
        Field::CatFood => plan.cat_food = digits(),
        Field::Tickets => plan.tickets = digits(),
        Field::Platinum => plan.platinum = digits(),
        Field::Legend => plan.legend = digits(),
        Field::PlatinumDodges => plan.platinum_dodges = digits(),
        Field::LegendDodges => plan.legend_dodges = digits(),
        Field::Range => {
            let held = digits();

            plan.range = if held.is_empty() { held } else { held.parse::<usize>().unwrap_or(MAX_ROWS).clamp(1, MAX_ROWS).to_string() };
        }
        Field::Limit => {
            let held = digits();

            plan.limit = if held.is_empty() { held } else { held.parse::<usize>().unwrap_or(MAX_ROWS).clamp(1, MAX_ROWS).to_string() };
        }
    }
}

#[cfg(test)]
mod tests {
    use codex::gacha::{walk, Banner, Spot};
    use foundry::domains::seedtrack::{Listing, Pull, Resource, Section, Special};

    use super::{replay, PlanResult, PlanStep};

    fn listing(set: u32, special: Option<Special>, banner: Banner) -> Listing {
        Listing { set, message: String::new(), starts: 0, ends: i64::MAX, section: Section::Present, special, tickets: true, banner, image: None }
    }

    fn singles(seed: u32, banner: &Banner, count: usize) -> Vec<PlanStep> {
        walk(banner, seed, Spot(0), None, Spot(200))
            .into_iter()
            .take(count)
            .map(|stride| PlanStep { banner: (1, 0), pull: Pull::Single, at: 0, rolls: vec![(stride.spot.0, stride.unit)], next: stride.next.0, paid: None })
            .collect()
    }

    // Switching a roll between cat food and a Rare Ticket rolls the same banner, so nothing moves.
    #[test]
    fn a_ticket_swap_leaves_the_plan_alone() {
        let rare = Banner::new([0, 10_000, 0, 0, 0], None, [1, 2, 3], |_| Some(1));
        let listings = [listing(1, None, rare.clone())];
        let steps = singles(4_242, &rare, 12);
        let mut result = PlanResult { seed: 4_242, steps: steps.clone(), ..PlanResult::default() };

        if let Some(step) = result.steps.get_mut(3) {
            step.paid = Some(Resource::RareTicket);
        }

        replay(&mut result, 3, &listings);

        assert_eq!(result.steps.iter().map(|step| (&step.rolls, step.next)).collect::<Vec<_>>(), steps.iter().map(|step| (&step.rolls, step.next)).collect::<Vec<_>>());
    }

    // A roll moved onto the Platinum banner takes its unit from there and the rolls after it follow on.
    #[test]
    fn a_platinum_swap_rerolls_what_follows() {
        let rare = Banner::new([0, 10_000, 0, 0, 0], None, [1, 2, 3], |_| Some(1));
        let platinum = Banner::new([0, 0, 0, 10_000, 0], None, [50, 51], |_| Some(3));
        let listings = [listing(1, None, rare.clone()), listing(2, Some(Special::Platinum), platinum)];
        let mut result = PlanResult { seed: 4_242, steps: singles(4_242, &rare, 12), ..PlanResult::default() };

        if let Some(step) = result.steps.get_mut(2) {
            step.paid = Some(Resource::Platinum);
        }

        replay(&mut result, 2, &listings);

        assert!(matches!(result.steps[2].rolls[0].1, 50 | 51));
        assert!(result.steps.windows(2).all(|pair| pair[0].next == pair[1].rolls[0].0));
    }

    // Paying one roll with a Platinum Ticket rolls exactly what switching to the Platinum banner for one roll would.
    #[test]
    fn a_platinum_swap_matches_switching_banners_by_hand() {
        let rare = Banner::new([0, 10_000, 0, 0, 0], None, [1, 2, 3], |_| Some(1));
        let platinum = Banner::new([0, 0, 0, 10_000, 0], None, [50, 51], |_| Some(3));
        let listings = [listing(1, None, rare.clone()), listing(2, Some(Special::Platinum), platinum.clone())];
        let mut swapped = PlanResult { seed: 4_242, steps: singles(4_242, &rare, 8), ..PlanResult::default() };

        if let Some(step) = swapped.steps.get_mut(2) {
            step.paid = Some(Resource::Platinum);
        }

        replay(&mut swapped, 2, &listings);

        let before = &swapped.steps[..2];
        let last = before.last().map(|step| step.rolls[0].1);
        let switched = walk(&platinum, 4_242, Spot(before[1].next), last, Spot(200))[0];
        let back = walk(&rare, 4_242, switched.next, Some(switched.unit), Spot(200));
        let by_hand: Vec<(usize, u32)> = before.iter().map(|step| step.rolls[0]).chain([(switched.spot.0, switched.unit)]).chain(back.iter().take(5).map(|stride| (stride.spot.0, stride.unit))).collect();

        assert_eq!(swapped.steps.iter().map(|step| step.rolls[0]).collect::<Vec<_>>(), by_hand);
    }
}
