use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::image::Handle;
use iced::widget::{button, column, container, image as iced_image, mouse_area, pick_list, row, scrollable, stack, text, text_input, Column, Id, Row, Space};
use iced::{Alignment, Border, Color, Element, Length, Size, Task, Theme};

use codex::gacha::{seed_at, Banner, Spot, GUARANTEED_DRAW, STEP_UP_DRAW};
use foundry::domains::seedtrack::{self, Budget, Goal, Listing, Market, Priority, Pull, Reserve, Shortfall, Special, Venue};

use crate::app::state::{PlanMode, PlanResult, PlanStep, SeedPlan};
use crate::app::theme;
use crate::common::feedback::Slot;
use crate::widget::{dropdown, entry_combo_row, entry_row, hover_hint, popup, section, smooth_scroll};

use super::owned::{self, Decor};
use super::{closed_style, grid, menu_style, row_style, Unit, ARROW, FUTURE_BASE, LIST_PADDING, LIST_SPACING, MAX_ROWS, MENU_HEIGHT, ROW_PADDING};

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::SeedtrackPlan, Size::new(560.0, 640.0));
const REQUESTS: popup::Spec = popup::Spec::new(popup::Kind::SeedtrackRequests, Size::new(680.0, 560.0));
pub(super) const REQUESTS_SCROLL: &str = "seedtrack-requests";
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
const NO_REQUESTS: &str = "No requests yet";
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
const MODE_NOTE: &str = "Only Automatic plans can search for now";
const IDLE_SUMMARY: &str = "Start a search to see how this plan fares";
const UNOFFERED: &str = "No banner in the frame offers every request";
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
    Date(Edge, Part, i32),
    Unask(u32),
    OpenRequests,
    Requests(popup::Message),
    Catalog(owned::Message),
    Search,
    Searched(u32, Box<Option<PlanResult>>),
    FeedbackExpired,
}

#[derive(Default)]
pub(super) struct Overlay {
    pub(super) view: grid::PlanView,
    pub(super) wanted: Vec<PathBuf>,
    pub(super) segments: Vec<(usize, (u32, i64))>,
}

pub(super) struct Context<'a> {
    pub(super) seed: Option<u32>,
    pub(super) last: Option<u32>,
    pub(super) listings: &'a [Listing],
    pub(super) units: &'a HashMap<u32, Unit>,
    pub(super) rarities: &'a [Vec<u32>; 4],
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
    pub(super) requests_open: bool,
    popup: popup::State,
    requests: popup::State,
    catalog: owned::State,
    menu: bool,
    armed: Slot<()>,
    job: Option<Job>,
    feedback: Slot<bool>,
    span: Option<(Day, Day)>,
    framed: [Vec<u32>; 4],
}

impl fmt::Display for PlanMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Manual => "Manual",
            Self::Assisted => "Assisted",
            Self::Automatic => "Automatic",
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

const MODES: [PlanMode; 3] = [PlanMode::Manual, PlanMode::Assisted, PlanMode::Automatic];
const PREFERENCES: [Preference; 2] = [Preference(Priority::Tickets), Preference(Priority::CatFood)];
const HOARDS: [Hoard; 2] = [Hoard(Reserve::Legend), Hoard(Reserve::Uber)];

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

fn worth(units: &HashMap<u32, Unit>) -> Vec<u32> {
    let real = || units.iter().filter(|(id, _)| **id < FUTURE_BASE);
    let mut worth = vec![0; real().map(|(id, _)| *id as usize + 1).max().unwrap_or(0)];

    for (id, unit) in real() {
        worth[*id as usize] = unit.np;
    }

    worth
}

fn items(result: &PlanResult) -> [(&'static str, u32, u32); 8] {
    let (bill, budget) = (&result.bill, &result.budget);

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

fn verdict(result: &PlanResult) -> Option<String> {
    if !result.complete {
        return Some(match result.shortfall {
            Some(Shortfall::Range) => format!("Exceeded defined range {}", result.rows),
            Some(Shortfall::Limit) => format!("Could not find a request within {} cells of another", result.limit),
            Some(Shortfall::Unoffered) | None => UNOFFERED.to_owned(),
        });
    }

    items(result).into_iter().find(|(_, used, held)| used > held).map(|(label, _, _)| format!("Exceeded {label} budget"))
}

fn succeeded(result: &PlanResult) -> bool {
    verdict(result).is_none()
}

fn good(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style { color: Some(theme.palette().success) }
}

fn tier_of(rarities: &[Vec<u32>; 4], id: u32) -> usize {
    rarities.iter().position(|list| list.binary_search(&id).is_ok()).map_or(1, |slot| slot + 1)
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

    pub(super) fn open(&mut self) {
        self.is_open = true;
        self.menu = false;
    }

    fn fresh_name(&self) -> String {
        let taken: HashSet<&str> = self.plans.iter().map(|plan| plan.name.as_str()).collect();

        (1..).map(|count| format!("Plan{count}")).find(|name| !taken.contains(name.as_str())).unwrap_or_default()
    }

    pub(super) fn update(&mut self, message: Message, ctx: &Context<'_>) -> (Task<Message>, bool) {
        match message {
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                    self.requests_open = false;
                }
            }
            Message::Toggle => self.menu = !self.menu,
            Message::Fold => self.menu = false,
            Message::Pick(index) => {
                self.menu = false;
                self.current = (index < self.plans.len()).then_some(index);
                self.armed.clear();
                self.reframe(ctx);

                return (Task::none(), true);
            }
            Message::Clear => {
                self.menu = false;
                self.current = None;
                self.armed.clear();
                self.requests_open = false;

                return (Task::none(), true);
            }
            Message::New => {
                let id = self.plans.iter().map(|plan| plan.id).max().map_or(1, |top| top + 1);

                self.plans.push(SeedPlan { id, name: self.fresh_name(), ..SeedPlan::default() });
                self.current = self.plans.len().checked_sub(1);
                self.armed.clear();
                self.reframe(ctx);

                return (Task::none(), true);
            }
            Message::Delete => {
                let Some(index) = self.current else {
                    return (Task::none(), false);
                };

                if !self.armed.take(&()) {
                    return (self.armed.set((), Message::DeleteExpired), false);
                }

                let removed = self.plans.remove(index);

                if let Some(job) = self.job.as_ref().filter(|job| job.id == removed.id) {
                    job.abort.store(true, Ordering::Relaxed);
                }

                self.current = None;
                self.requests_open = false;

                return (Task::none(), true);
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
            }
            Message::HalfElevens(count) => {
                if let Some(plan) = self.plan_mut() {
                    plan.half_elevens = count.value();
                }
            }
            Message::HalfSingles(count) => {
                if let Some(plan) = self.plan_mut() {
                    plan.half_singles = count.value();
                }
            }
            Message::Mode(mode) => {
                if let Some(plan) = self.plan_mut() {
                    plan.mode = mode;
                }
            }
            Message::Prefer(preference) => {
                if let Some(plan) = self.plan_mut() {
                    plan.priority = preference.0;
                }
            }
            Message::Hoard(hoard) => {
                if let Some(plan) = self.plan_mut() {
                    plan.reserve = hoard.0;
                }
            }
            Message::OpenRequests => {
                if self.current.is_some() {
                    self.requests_open = true;
                    self.reframe(ctx);
                }
            }
            Message::Date(edge, part, value) => {
                let Some((start, end)) = self.plan().and_then(|plan| self.frame(plan)) else {
                    return (Task::none(), false);
                };

                let Some(span) = self.span else {
                    return (Task::none(), false);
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
            }
            Message::Unask(id) => {
                if let Some(plan) = self.plan_mut() {
                    let count = plan.requests.get(&id).copied().unwrap_or(0).saturating_sub(1);

                    if count == 0 {
                        plan.requests.remove(&id);
                    } else {
                        plan.requests.insert(id, count);
                    }
                }
            }
            Message::Requests(msg) => {
                if self.requests.update(msg, REQUESTS) {
                    self.requests_open = false;
                }
            }
            Message::Catalog(msg) => {
                let (task, out) = self.catalog.update(msg, REQUESTS_SCROLL, &self.framed, ctx.units);

                if let (Some(owned::Message::Ask(id, more)), Some(plan)) = (out, self.plan_mut()) {
                    let cap = ctx.units.get(&id).map_or(1, |unit| unit.cap);
                    let count = plan.requests.get(&id).copied().unwrap_or(0);
                    let count = if more { (count + 1).min(cap) } else { count.saturating_sub(1) };

                    if count == 0 {
                        plan.requests.remove(&id);
                    } else {
                        plan.requests.insert(id, count);
                    }
                }

                return (task.map(Message::Catalog), false);
            }
            Message::Search => return (self.search(ctx), false),
            Message::Searched(id, result) => {
                if self.job.as_ref().is_none_or(|job| job.id != id) {
                    return (Task::none(), false);
                }

                self.job = None;

                let Some(result) = *result else {
                    return (Task::none(), false);
                };

                let found = succeeded(&result);

                if let Some(plan) = self.plans.iter_mut().find(|plan| plan.id == id) {
                    plan.result = Some(result);
                }

                return (self.feedback.set(found, Message::FeedbackExpired), true);
            }
            Message::FeedbackExpired => self.feedback.expire(),
        }

        (Task::none(), false)
    }

    fn search(&mut self, ctx: &Context<'_>) -> Task<Message> {
        let (Some(plan), Some(seed)) = (self.plan(), ctx.seed) else {
            return Task::none();
        };

        if self.job.is_some() || plan.mode != PlanMode::Automatic {
            return Task::none();
        }

        let requests: Vec<(u32, u32)> = plan.requests.iter().filter(|(_, count)| **count > 0).map(|(unit, count)| (*unit, *count)).collect();

        if requests.is_empty() {
            return Task::none();
        }

        let goal = Goal {
            seed,
            last: ctx.last,
            rows: plan.range.parse::<usize>().map_or(DEFAULT_RANGE, |rows| rows.clamp(1, MAX_ROWS)),
            from: self.stamps(plan).0,
            until: self.stamps(plan).1,
            requests,
            priority: plan.priority,
            reserve: plan.reserve,
            limit: plan.limit.parse().unwrap_or(DEFAULT_LIMIT),
            budget: budget(plan),
            worth: worth(ctx.units),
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
                    return (id, None);
                }

                let steps = planned
                    .steps
                    .iter()
                    .filter_map(|step| Some(PlanStep { banner: stalls.get(step.market)?.4, pull: step.pull, at: step.at, rolls: step.rolls.clone(), next: step.next }))
                    .collect();

                let got = goal.requests.iter().zip(&planned.got).map(|((unit, wanted), got)| (*unit, *got, *wanted)).collect();

                (
                    id,
                    Some(PlanResult {
                        seed: goal.seed,
                        steps,
                        got,
                        bill: planned.bill,
                        budget: goal.budget,
                        complete: planned.complete,
                        shortfall: planned.shortfall,
                        rows: goal.rows,
                        limit: goal.limit,
                    }),
                )
            }),
            |(id, result)| Message::Searched(id, Box::new(result)),
        )
    }

    pub(super) fn automatic(&self) -> bool {
        self.plan().is_some_and(|plan| plan.mode == PlanMode::Automatic)
    }

    pub(super) fn overlay(&self, seed: Option<u32>, listings: &[Listing], arts: &HashMap<PathBuf, Handle>) -> Overlay {
        let mut view = grid::PlanView::default();
        let mut wanted = Vec::new();
        let mut segments = Vec::new();

        let (Some(result), Some(seed)) = (self.plan().and_then(|plan| plan.result.as_ref()), seed) else {
            return Overlay::default();
        };

        let mut state = result.seed;
        let mut at = 0;
        let mut start = None;

        for (index, step) in result.steps.iter().enumerate() {
            let Some(&(spot, _)) = step.rolls.first() else {
                continue;
            };

            state = seed_at(state, Spot(spot.saturating_sub(at)));
            at = spot;

            if state == seed {
                start = Some((index, spot));
                break;
            }
        }

        let Some((first, offset)) = start else {
            return Overlay::default();
        };

        let shift = |spot: usize| Spot(spot.saturating_sub(offset));
        let opening = result.steps.get(first).map(|step| step.banner);
        let mut previous = opening;

        segments.extend(opening.map(|banner| (0, banner)));

        for step in &result.steps[first..] {
            let Some(&(begin, _)) = step.rolls.first() else {
                continue;
            };

            let listing = listings.iter().enumerate().find(|(_, listing)| (listing.set, listing.starts) == step.banner);
            let tier = |unit: u32| listing.and_then(|(_, listing)| listing.banner.holds(unit)).unwrap_or(1);

            if previous != Some(step.banner) {
                segments.push((shift(begin).0, step.banner));
            }

            if previous != Some(step.banner)
                && let Some((_, listing)) = listing
            {
                let art = listing.image.as_ref().and_then(|path| {
                    let held = arts.get(path).cloned();

                    if held.is_none() {
                        wanted.push(path.clone());
                    }

                    held
                });

                view.callouts.push(grid::Callout { spot: shift(begin), name: listing.name(), range: listing.range(), art });
            }

            previous = Some(step.banner);

            let multi = matches!(step.pull, Pull::Eleven | Pull::Fifteen);
            let forced = multi && listing.is_some_and(|(_, listing)| listing.banner.guaranteed.is_some());
            let draws = if step.pull == Pull::Fifteen { STEP_UP_DRAW } else { GUARANTEED_DRAW };
            let walked = if forced { &step.rolls[..step.rolls.len().saturating_sub(1)] } else { &step.rolls[..] };

            for (index, (spot, unit)) in walked.iter().enumerate() {
                let next = walked.get(index + 1).map_or(step.next, |(spot, _)| *spot);

                view.cells.insert(shift(*spot), grid::PlanCell { unit: *unit, tier: tier(*unit), next: shift(next), entry: !forced, draws, listing: listing.map(|(index, _)| index) });
            }

            view.links.extend(walked.windows(2).map(|pair| (shift(pair[0].0), shift(pair[1].0))));

            match (forced, step.rolls.last(), walked.last()) {
                (true, Some(&(before, unit)), _) => {
                    view.promises.insert(shift(begin), grid::PlanCell { unit, tier: tier(unit), next: shift(step.next), entry: true, draws, listing: listing.map(|(index, _)| index) });
                    view.jumps.push(grid::Jump { lead: walked.last().map(|(spot, _)| shift(*spot)), before: shift(before), next: shift(step.next), unit });
                }
                (false, _, Some(&(last, _))) => view.links.push((shift(last), shift(step.next))),
                _ => (),
            }

            view.end = Some(shift(step.next));
        }

        Overlay { view, wanted, segments }
    }

    pub(super) fn view<'a>(&'a self, window: Size, units: &'a HashMap<u32, Unit>, rarities: &'a [Vec<u32>; 4]) -> Element<'a, Message> {
        self.popup.view("Seedtrack Plan", POPUP, window, Message::Popup, move || self.content(units, rarities), None)
    }

    pub(super) fn requests_view<'a>(&'a self, window: Size, units: &'a HashMap<u32, Unit>) -> Option<Element<'a, Message>> {
        let plan = self.plan().filter(|_| self.requests_open)?;

        Some(self.requests.view("Requests", REQUESTS, window, Message::Requests, move || self.catalog.view(REQUESTS_SCROLL, units, Decor::Asking(&plan.requests)).map(Message::Catalog), None))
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

            menu = Some(container(smooth_scroll(scrollable(list).id(Id::new(MENU_ID)))).width(Length::Fill).max_height(MENU_HEIGHT).style(menu_style).into());
        }

        dropdown(closed, menu).into()
    }

    fn requested<'a>(plan: &'a SeedPlan, units: &'a HashMap<u32, Unit>, rarities: &'a [Vec<u32>; 4]) -> Element<'a, Message> {
        let (width, height) = (Length::Fixed(ICON_WIDTH), Length::Fixed(ICON_HEIGHT));

        let tiles = plan.requests.iter().map(|(id, count)| {
            let unit = units.get(id);
            let face: Element<'a, Message> = match unit.and_then(|unit| unit.icon.clone()) {
                Some(handle) => iced_image(handle).width(width).height(height).into(),
                None => container(text(unit.map_or_else(|| format!("{id:03}"), |unit| unit.label.clone())).size(COUNT_SIZE).center()).center_x(width).center_y(height).into(),
            };

            let color = grid::tier_color(tier_of(rarities, *id));
            let outline = container(Space::new()).width(width).height(height).style(move |_: &Theme| container::Style { border: Border { color, width: 2.0, radius: 4.0.into() }, ..container::Style::default() });
            let framed = stack![face, outline].width(width).height(height);

            let badge = container(theme::bold_text(format!("\u{00d7}{count}")).size(COUNT_SIZE).color(Color::WHITE)).padding([0, 4]).style(|_: &Theme| container::Style {
                background: Some(Color { a: COUNT_FILL, ..Color::BLACK }.into()),
                border: Border::default().rounded(4.0),
                ..container::Style::default()
            });

            let minus = button(theme::bold_text("-").size(MINUS_SIZE).center().width(Length::Fill).height(Length::Fill))
                .width(Length::Fixed(MINUS))
                .height(Length::Fixed(MINUS))
                .padding(0)
                .style(theme::neutral_button)
                .on_press(Message::Unask(*id));

            Element::from(stack![
                framed,
                container(badge).width(width).height(height).align_x(Horizontal::Right).align_y(Vertical::Top).padding(2),
                container(minus).width(width).height(height).align_x(Horizontal::Right).align_y(Vertical::Bottom).padding(2),
            ])
        });

        let held: Element<'a, Message> = if plan.requests.is_empty() { text(NO_REQUESTS).size(NOTE_SIZE).style(weak).into() } else { Row::with_children(tiles).spacing(6).wrap().into() };

        container(held).padding(AREA_PADDING).width(Length::Fill).style(theme::outlined_card_container).into()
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

    fn summary<'a>(result: Option<&'a PlanResult>) -> Element<'a, Message> {
        let Some(result) = result else {
            return text(IDLE_SUMMARY).size(NOTE_SIZE).style(weak).into();
        };

        let bill = &result.bill;
        let got: u32 = result.got.iter().map(|(_, got, _)| *got).sum();
        let wanted: u32 = result.got.iter().map(|(_, _, wanted)| *wanted).sum();

        let verdict: Element<'a, Message> = match verdict(result) {
            None => theme::bold_text("SUCCESS: Found plan to obtain requests within budget").size(VERDICT_SIZE).style(good).into(),
            Some(reason) => theme::bold_text(format!("FAILURE: {reason}")).size(VERDICT_SIZE).style(short).into(),
        };

        let line = |label: &'a str, value: Element<'a, Message>| -> Element<'a, Message> { row![theme::bold_text(format!("{label}:")).size(NOTE_SIZE), value].spacing(4).into() };
        let plain = |value: String| -> Element<'a, Message> { text(value).size(NOTE_SIZE).into() };
        let spent = |used: u32, held: u32| -> Element<'a, Message> {
            let shown = text(used.to_string()).size(NOTE_SIZE);
            let shown = if used > held { shown.style(short) } else { shown };

            row![shown, text(format!("/{held}")).size(NOTE_SIZE)].into()
        };

        let mut lines = column![verdict, line("Requests", plain(format!("{got}/{wanted}")))].spacing(4);

        for (label, used, held) in items(result) {
            if held > 0 {
                lines = lines.push(line(label, spent(used, held)));
            }
        }

        lines = lines.push(Space::new().height(Length::Fixed(GAP_SPACE))).push(line("Rolls", plain(bill.rolls.to_string())));

        if let (Some(first), Some(last)) = (result.steps.first(), result.steps.last()) {
            lines = lines.push(line("Start", plain(seedtrack::moment(first.at)))).push(line("End", plain(seedtrack::moment(last.at))));
        }

        lines.into()
    }

    fn body<'a>(&'a self, plan: &'a SeedPlan, units: &'a HashMap<u32, Unit>, rarities: &'a [Vec<u32>; 4]) -> Element<'a, Message> {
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
        let running = self.job.as_ref().is_some_and(|job| job.id == plan.id);
        let funds = self::budget(plan);
        let funded = funds.cat_food > 0 || funds.tickets > 0 || funds.platinum > 0 || funds.legend > 0;
        let ready = automatic && funded && !plan.requests.is_empty() && self.job.is_none();

        let action = match (running, self.feedback.get().copied()) {
            (true, _) => theme::sized_button("Searching...", ACTION_WIDTH, theme::warning_status),
            (false, Some(true)) => theme::sized_button("Plan Ready!", ACTION_WIDTH, theme::success_status).on_press_maybe(ready.then_some(Message::Search)),
            (false, Some(false)) => theme::sized_button("Plan Failed!", ACTION_WIDTH, theme::danger_status).on_press_maybe(ready.then_some(Message::Search)),
            (false, None) => theme::sized_button("Start Search", ACTION_WIDTH, theme::primary_button).on_press_maybe(ready.then_some(Message::Search)),
        };

        let mut blueprint = column![
            entry_combo_row("Mode", "", &MODES[..], Some(plan.mode), Some(Message::Mode)),
            entry_combo_row("Priority", "", &PREFERENCES[..], Some(Preference(plan.priority)), Some(Message::Prefer)),
            entry_combo_row("Legend Priority", "", &HOARDS[..], Some(Hoard(plan.reserve)), Some(Message::Hoard)),
            self.date_row("Start", Edge::Start, start),
            self.date_row("End", Edge::End, end),
            entry_row("Range", RANGE_HINT, &plan.range, |typed| Message::Field(Field::Range, typed)),
            entry_row("Limit", LIMIT_HINT, &plan.limit, |typed| Message::Field(Field::Limit, typed)),
            row![text("Requests").width(Length::Fixed(LABEL_WIDTH)), theme::sized_button("Edit Requests", theme::POPUP_ACTION_BUTTON_WIDTH, theme::primary_button).on_press(Message::OpenRequests)]
                .spacing(10)
                .align_y(Alignment::Center),
            Self::requested(plan, units, rarities),
        ]
        .spacing(8);

        if !automatic {
            blueprint = blueprint.push(text(MODE_NOTE).size(NOTE_SIZE).style(weak));
        }

        let action: Element<'a, Message> = if funded || running { action.into() } else { hover_hint(action, NO_BUDGET) };

        blueprint = blueprint.push(container(action).width(Length::Fill).align_x(Horizontal::Center));

        column![
            section("Budget", Length::Fill, budget),
            section("Blueprint", Length::Fill, blueprint),
            section("Summary", Length::Fill, Self::summary(plan.result.as_ref())),
        ]
        .spacing(SPACING)
        .into()
    }

    fn content<'a>(&'a self, units: &'a HashMap<u32, Unit>, rarities: &'a [Vec<u32>; 4]) -> Element<'a, Message> {
        let wide = |label: &'a str| button(theme::centered_text(label).size(13).width(Length::Fill)).width(Length::Fill).padding([8, 10]);
        let delete = wide(if self.armed.is_set() { "Continue?" } else { "Delete Plan" }).style(theme::danger_button);

        let top = row![wide("New Plan").style(theme::primary_button).on_press(Message::New), delete.on_press_maybe(self.current.map(|_| Message::Delete))]
        .spacing(10)
        .align_y(Alignment::Center);

        let name = text_input("Plan Name...", self.plan().map_or("", |plan| plan.name.as_str())).on_input_maybe(self.current.map(|_| Message::Name)).style(theme::rounded_input);

        let body: Element<'a, Message> = match self.plan() {
            Some(plan) => self.body(plan, units, rarities),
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
