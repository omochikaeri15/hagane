use std::cmp::Reverse;
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::rc::Rc;

use codex::gacha::{draw, pull, seed_at, Banner, Spot, LEGEND};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tracing::info;


const BEAM: usize = 256;
const BLOCK: usize = 256;
const REACH: usize = 96;
const SINGLE: u32 = 150;
const HALF_SINGLE: u32 = 75;
const ELEVEN: u32 = 1500;
const HALF_ELEVEN: u32 = 750;
const FIFTEEN: u32 = 2100;
const PLATINUM_WORTH: u32 = 3000;
const LEGEND_WORTH: u32 = 6000;
const LEGEND_STRETCH: u32 = 3000;
const ELEVEN_ROLLS: usize = 11;
const UNSLOTTED: u16 = u16::MAX;
const MIX: u64 = 0x517c_c1b7_2722_0a95;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Venue {
    Rare { tickets: bool },
    Platinum,
    Legend,
}

pub struct Market<'a> {
    pub banner: &'a Banner,
    pub starts: i64,
    pub ends: i64,
    pub venue: Venue,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Priority {
    #[default]
    Tickets,
    CatFood,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reserve {
    #[default]
    Legend,
    Uber,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Budget {
    pub cat_food: u32,
    pub tickets: u32,
    pub half_elevens: u32,
    pub half_singles: u32,
    pub platinum: u32,
    pub legend: u32,
    pub platinum_dodges: u32,
    pub legend_dodges: u32,
}

pub struct Goal {
    pub seed: u32,
    pub last: Option<u32>,
    pub rows: usize,
    pub from: i64,
    pub until: i64,
    pub requests: Vec<(u32, u32)>,
    pub priority: Priority,
    pub reserve: Reserve,
    pub limit: u32,
    pub budget: Budget,
    pub worth: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pull {
    Single,
    Eleven,
    Fifteen,
    Platinum,
    Legend,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub market: usize,
    pub pull: Pull,
    pub at: i64,
    pub rolls: Vec<(usize, u32)>,
    pub next: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bill {
    pub cat_food: u32,
    pub tickets: u32,
    pub half_elevens: u32,
    pub half_singles: u32,
    pub platinum: u32,
    pub legend: u32,
    pub platinum_dodges: u32,
    pub legend_dodges: u32,
    pub rolls: u32,
    pub np: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shortfall {
    Range,
    Limit,
    Unoffered,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Planned {
    pub steps: Vec<Step>,
    pub got: Vec<u32>,
    pub bill: Bill,
    pub complete: bool,
    pub shortfall: Option<Shortfall>,
    pub aborted: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Spend {
    singles: u32,
    food_singles: u32,
    elevens: u32,
    fifteens: u32,
    platinum: u32,
    legend: u32,
    platinum_dodges: u32,
    legend_dodges: u32,
    rolls: u32,
    stretched: u32,
    switches: u32,
    idle: u32,
    np: u32,
}

impl Spend {
    const fn scarce(&self) -> (u32, u32, u32, u32) {
        (self.platinum, self.legend, self.platinum_dodges, self.legend_dodges)
    }
}

#[derive(Clone, Copy, Debug)]
struct Action {
    market: usize,
    pull: Pull,
    from: usize,
    time: usize,
    last: Option<u32>,
}

#[derive(Clone, Copy)]
struct Hit {
    unit: u32,
    tier: usize,
    next: usize,
}

struct Pulled {
    units: Box<[u32]>,
    next: usize,
}

#[derive(Default)]
struct Outcome {
    first: Option<u32>,
    plain: Option<Hit>,
    dupe: Option<Hit>,
    pulled: Option<Pulled>,
    pulled_dupe: Option<Pulled>,
}

struct Table {
    outcomes: Vec<Outcome>,
    risky: Vec<u32>,
}

#[derive(Clone)]
struct Cand {
    last: Option<u32>,
    time: usize,
    got: Rc<[u8]>,
    mark: u64,
    obtained: u32,
    since: u32,
    spend: Spend,
    cost: Cost,
    parent: Option<usize>,
    action: Option<Action>,
    fresh: bool,
}

struct Kept {
    parent: Option<usize>,
    action: Option<Action>,
}

#[derive(Default)]
struct Fx(u64);

impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_u64(u64::from(*byte));
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(MIX);
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }
}

type Fast = BuildHasherDefault<Fx>;

struct Key {
    last: Option<u32>,
    time: usize,
    mark: u64,
    scarce: (u32, u32, u32, u32),
    got: Rc<[u8]>,
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u32(self.last.unwrap_or(u32::MAX));
        state.write_usize(self.time);
        state.write_u64(self.mark);
        state.write_u32(self.scarce.0);
        state.write_u32(self.scarce.1);
        state.write_u32(self.scarce.2);
        state.write_u32(self.scarce.3);
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.last == other.last && self.time == other.time && self.mark == other.mark && self.scarce == other.scarce && self.got == other.got
    }
}

impl Eq for Key {}

type Cost = (u32, u32, u32, u32, u32);
type Fit = (usize, bool, bool, bool);
type Bucket = HashMap<Key, Cand, Fast>;

struct Search<'a> {
    goal: &'a Goal,
    markets: &'a [Market<'a>],
    seeds: Vec<u32>,
    moments: Vec<i64>,
    windows: Vec<Option<(usize, usize)>>,
    wanted: Vec<u8>,
    slots: Vec<u16>,
    closes: Vec<Option<usize>>,
    relevant: Vec<bool>,
    limited: AtomicBool,
    prize: bool,
}

fn pay(count: u32, halves: &mut u32) -> u32 {
    let half = count.min(*halves);

    *halves -= half;
    half.saturating_mul(HALF_SINGLE).saturating_add((count - half).saturating_mul(SINGLE))
}

fn bill(spend: &Spend, budget: &Budget, priority: Priority) -> Bill {
    let half_elevens = spend.elevens.min(budget.half_elevens);
    let mut halves = budget.half_singles;

    let mut cat_food = spend
        .elevens
        .saturating_mul(ELEVEN)
        .saturating_sub(half_elevens.saturating_mul(ELEVEN - HALF_ELEVEN))
        .saturating_add(spend.fifteens.saturating_mul(FIFTEEN));

    cat_food = cat_food.saturating_add(pay(spend.food_singles, &mut halves));

    let tickets = match priority {
        Priority::Tickets => spend.singles.min(budget.tickets),
        Priority::CatFood => {
            let affordable = budget.cat_food.saturating_sub(cat_food) / SINGLE;

            spend.singles.saturating_sub(affordable).min(budget.tickets)
        }
    };

    cat_food = cat_food.saturating_add(pay(spend.singles - tickets, &mut halves));

    Bill {
        cat_food,
        tickets,
        half_elevens,
        half_singles: budget.half_singles - halves,
        platinum: spend.platinum,
        legend: spend.legend,
        platinum_dodges: spend.platinum_dodges,
        legend_dodges: spend.legend_dodges,
        rolls: spend.rolls,
        np: spend.np,
    }
}

fn cost(bill: &Bill, budget: &Budget) -> (u32, u32) {
    let total = bill
        .cat_food
        .saturating_add(bill.tickets.saturating_mul(SINGLE))
        .saturating_add(bill.platinum.saturating_mul(PLATINUM_WORTH))
        .saturating_add(bill.legend.saturating_mul(LEGEND_WORTH));

    (total.saturating_add(bill.cat_food.saturating_sub(budget.cat_food)), total)
}

fn marked(got: &[u8]) -> u64 {
    let mut hasher = Fx::default();

    hasher.write(got);
    hasher.finish()
}

impl Search<'_> {
    fn cost(&self, spend: &Spend) -> Cost {
        let (weighted, total) = cost(&bill(spend, &self.goal.budget, self.goal.priority), &self.goal.budget);

        (weighted.saturating_add(spend.stretched.saturating_mul(LEGEND_STRETCH)), if self.prize { u32::MAX - spend.np } else { 0 }, spend.idle, spend.switches, total)
    }

    fn worth(&self, unit: u32) -> u32 {
        self.goal.worth.get(unit as usize).copied().unwrap_or(0)
    }

    fn slot(&self, unit: u32) -> Option<usize> {
        let slot = *self.slots.get(unit as usize)?;

        (slot != UNSLOTTED).then_some(usize::from(slot))
    }

    fn wants(&self, got: &[u8], unit: u32) -> bool {
        self.slot(unit).is_some_and(|slot| got[slot] < self.wanted[slot])
    }

    fn alive(&self, cand: &Cand) -> bool {
        cand.got.iter().zip(&self.wanted).zip(&self.closes).any(|((got, wanted), closes)| got < wanted && closes.is_some_and(|closes| closes >= cand.time))
    }

    fn complete(&self, got: &[u8]) -> bool {
        got.iter().zip(&self.wanted).zip(&self.closes).all(|((got, wanted), closes)| got >= wanted || closes.is_none())
    }

    fn table(&self, spot: usize) -> Table {
        let start = self.seeds[spot];

        let outcomes: Vec<Outcome> = self
            .markets
            .iter()
            .zip(&self.windows)
            .map(|(market, window)| {
                if window.is_none() {
                    return Outcome::default();
                }

                let Some(plain) = draw(market.banner, start, None, None) else {
                    return Outcome::default();
                };

                let dupe = draw(market.banner, start, Some(plain.unit), None).filter(|rolled| rolled.rerolls > 0);
                let guaranteed = matches!(market.venue, Venue::Rare { .. }) && market.banner.guaranteed.is_some();
                let pulled = |last: Option<u32>| {
                    pull(market.banner, start, Spot(spot), last).map(|pulled| Pulled { units: pulled.rolls.iter().map(|(_, unit)| *unit).collect(), next: pulled.next.0 })
                };

                Outcome {
                    first: Some(plain.unit),
                    plain: Some(Hit { unit: plain.unit, tier: plain.tier, next: spot + plain.spent }),
                    dupe: dupe.map(|rolled| Hit { unit: rolled.unit, tier: rolled.tier, next: spot + rolled.spent }),
                    pulled: if guaranteed { pulled(None) } else { None },
                    pulled_dupe: if guaranteed && dupe.is_some() { pulled(Some(plain.unit)) } else { None },
                }
            })
            .collect();

        let mut risky: Vec<u32> = outcomes.iter().filter(|outcome| outcome.dupe.is_some()).filter_map(|outcome| outcome.first).collect();

        risky.sort_unstable();
        risky.dedup();

        Table { outcomes, risky }
    }

    fn rolls(&self, market: usize, pull_kind: Pull, from: usize, last: Option<u32>) -> Option<(Vec<(usize, u32)>, usize)> {
        let banner = self.markets.get(market)?.banner;
        let start = *self.seeds.get(from)?;

        match pull_kind {
            Pull::Eleven | Pull::Fifteen => {
                let pulled = pull(banner, start, Spot(from), last)?;

                Some((pulled.rolls.iter().map(|(spot, unit)| (spot.0, *unit)).collect(), pulled.next.0))
            }
            Pull::Single | Pull::Platinum | Pull::Legend => {
                let rolled = draw(banner, start, last, None)?;

                Some((vec![(from, rolled.unit)], from + rolled.spent))
            }
        }
    }

    fn steps(&self, chain: &[Action]) -> Vec<Step> {
        chain
            .iter()
            .filter_map(|action| {
                let (rolls, next) = self.rolls(action.market, action.pull, action.from, action.last)?;

                Some(Step { market: action.market, pull: action.pull, at: self.moments.get(action.time).copied().unwrap_or(self.goal.from), rolls, next })
            })
            .collect()
    }
}

struct Member {
    market: usize,
    unit: u32,
    first: usize,
    last: usize,
    tickets: bool,
    dupe: bool,
    relevant: bool,
}

struct Group {
    settled: Option<u32>,
    members: Vec<Member>,
}

#[derive(Default)]
struct Layout {
    groups: Vec<Group>,
    specials: Vec<usize>,
}

struct Sink {
    buckets: Vec<Bucket>,
    pool: Vec<Bucket>,
    pending: usize,
    limit: Option<Cost>,
    beyond: bool,
}

fn settle(tables: &[Table], spot: usize, last: Option<u32>) -> Option<u32> {
    last.filter(|unit| tables.get(spot).is_some_and(|table| table.risky.binary_search(unit).is_ok()))
}

fn child(search: &Search, parent: &Cand, id: usize, action: Action, units: &[u32], spend: Spend) -> Option<Cand> {
    let mut spend = spend;

    spend.switches += u32::from(parent.action.is_some_and(|held| held.market != action.market));
    spend.idle += u32::from(!search.relevant.get(action.market).copied().unwrap_or(false));

    let fresh = units.iter().any(|unit| search.wants(&parent.got, *unit));
    let since = if fresh { 0 } else { parent.since.saturating_add(spend.rolls - parent.spend.rolls) };

    if !fresh && search.goal.limit > 0 && since > search.goal.limit {
        search.limited.store(true, Ordering::Relaxed);
        return None;
    }

    let (got, mark, obtained) = if fresh {
        let mut got = parent.got.to_vec();
        let mut obtained = parent.obtained;

        for unit in units {
            if let Some(slot) = search.slot(*unit)
                && got[slot] < search.wanted[slot]
            {
                got[slot] += 1;
                obtained += 1;
            } else {
                spend.np = spend.np.saturating_add(search.worth(*unit));
            }
        }

        let mark = marked(&got);

        (Rc::from(got), mark, obtained)
    } else {
        spend.np = units.iter().fold(spend.np, |np, unit| np.saturating_add(search.worth(*unit)));

        (parent.got.clone(), parent.mark, parent.obtained)
    };

    Some(Cand { last: units.last().copied(), time: action.time, got, mark, obtained, since, spend, cost: search.cost(&spend), parent: Some(id), action: Some(action), fresh })
}

const fn single(spend: Spend, tickets: bool) -> Spend {
    let mut spend = spend;

    spend.rolls += 1;

    if tickets {
        spend.singles += 1;
    } else {
        spend.food_singles += 1;
    }

    spend
}

impl Sink {
    fn place(&mut self, tables: &[Table], next: usize, cand: Cand) {
        if next >= self.buckets.len() {
            self.beyond = true;
            return;
        }

        if self.limit.is_some_and(|limit| cand.cost >= limit) {
            return;
        }

        let key = Key { last: settle(tables, next, cand.last), time: cand.time, mark: cand.mark, scarce: cand.spend.scarce(), got: cand.got.clone() };
        let bucket = &mut self.buckets[next];

        if bucket.capacity() == 0
            && let Some(reused) = self.pool.pop()
        {
            *bucket = reused;
        }

        match bucket.entry(key) {
            Entry::Vacant(slot) => {
                slot.insert(cand);
                self.pending += 1;
            }
            Entry::Occupied(mut slot) => {
                if cand.cost < slot.get().cost {
                    slot.insert(cand);
                }
            }
        }
    }

    fn take(&mut self, spot: usize) -> Vec<Cand> {
        let mut bucket = std::mem::take(&mut self.buckets[spot]);

        self.pending -= bucket.len();

        let taken = bucket.drain().map(|(_, cand)| cand).collect();

        self.pool.push(bucket);
        taken
    }
}

struct Frontier<'a> {
    search: &'a Search<'a>,
    tables: Vec<Table>,
    sink: Sink,
}

impl Frontier<'_> {
    fn ensure(&mut self, spot: usize) {
        let spots = self.search.seeds.len();

        while self.tables.len() <= spot.min(spots.saturating_sub(1)) {
            let from = self.tables.len();
            let until = (from + BLOCK).min(spots);
            let block: Vec<Table> = (from..until).into_par_iter().map(|at| self.search.table(at)).collect();

            self.tables.extend(block);
        }
    }

    fn layout(&self, spot: usize) -> Layout {
        let search = self.search;
        let Some(table) = self.tables.get(spot) else {
            return Layout::default();
        };

        let mut layout = Layout::default();

        for (market, held) in search.markets.iter().enumerate() {
            let Some((first, last)) = search.windows[market] else {
                continue;
            };

            let Some(outcome) = table.outcomes.get(market) else {
                continue;
            };

            let Venue::Rare { tickets } = held.venue else {
                layout.specials.push(market);
                continue;
            };

            let guaranteed = outcome.pulled.is_some();
            let dupe = outcome.dupe.is_some();

            let Some(hit) = outcome.plain else {
                continue;
            };

            let requested = search.slot(hit.unit).is_some();

            if guaranteed || dupe || requested {
                layout.specials.push(market);
            }

            if requested {
                continue;
            }

            let settled = settle(&self.tables, hit.next, Some(hit.unit));
            let member = Member { market, unit: hit.unit, first, last, tickets, dupe, relevant: search.relevant.get(market).copied().unwrap_or(false) };

            match layout.groups.iter_mut().find(|group| group.settled == settled) {
                Some(group) => group.members.push(member),
                None => layout.groups.push(Group { settled, members: vec![member] }),
            }
        }

        layout
    }

    fn expand(&mut self, spot: usize, id: usize, cand: &Cand, layout: &Layout) {
        let Self { search, tables, sink } = self;
        let search: &Search = search;
        let budget = &search.goal.budget;
        let fed = budget.cat_food > 0;
        let payable = |tickets: bool| fed || (tickets && cand.spend.singles < budget.tickets);
        let Some(table) = tables.get(spot) else {
            return;
        };

        for group in &layout.groups {
            let current = cand.action.map(|held| held.market);
            let mut best: Option<(Fit, &Member)> = None;
            let mut ticketed: Option<((usize, bool, bool), &Member)> = None;
            let mut staying: Option<(usize, &Member)> = None;
            let mut richest: Option<((Reverse<u32>, usize), &Member)> = None;

            for member in &group.members {
                if (member.dupe && cand.last == Some(member.unit)) || !payable(member.tickets) {
                    continue;
                }

                let time = cand.time.max(member.first);

                if time > member.last {
                    continue;
                }

                let moved = current != Some(member.market);
                let rank = (time, !member.relevant, moved, !member.tickets);

                if best.is_none_or(|(held, _)| rank < held) {
                    best = Some((rank, member));
                }

                if member.tickets && ticketed.is_none_or(|(held, _)| (time, !member.relevant, moved) < held) {
                    ticketed = Some(((time, !member.relevant, moved), member));
                }

                if !moved {
                    staying = Some((time, member));
                }

                let rich = (Reverse(search.worth(member.unit)), time);

                if richest.is_none_or(|(held, _)| rich < held) {
                    richest = Some((rich, member));
                }
            }

            let mut picks: Vec<(usize, &Member)> = Vec::with_capacity(4);
            let candidates = best
                .map(|((time, _, _, _), member)| (time, member))
                .into_iter()
                .chain(ticketed.map(|((time, _, _), member)| (time, member)))
                .chain(staying)
                .chain(richest.map(|((_, time), member)| (time, member)));

            for (time, member) in candidates {
                if !picks.iter().any(|(_, held)| held.market == member.market) {
                    picks.push((time, member));
                }
            }

            for (time, member) in picks {
                let action = Action { market: member.market, pull: Pull::Single, from: spot, time, last: cand.last };

                if let Some(born) = child(search, cand, id, action, &[member.unit], single(cand.spend, member.tickets)) {
                    sink.place(tables, spot + 2, born);
                }
            }
        }

        for market in layout.specials.iter().copied() {
            let (Some(held), Some(Some((first, last))), Some(outcome)) = (search.markets.get(market), search.windows.get(market).copied(), table.outcomes.get(market)) else {
                continue;
            };

            let time = cand.time.max(first);

            if time > last {
                continue;
            }

            let action = |pull_kind: Pull| Action { market, pull: pull_kind, from: spot, time, last: cand.last };

            match held.venue {
                Venue::Rare { tickets } => {
                    let rerolled = outcome.dupe.is_some() && cand.last.is_some() && cand.last == outcome.first;
                    let hit = if rerolled { outcome.dupe } else { outcome.plain.filter(|hit| search.slot(hit.unit).is_some()) };

                    if let Some(hit) = hit.filter(|_| payable(tickets))
                        && let Some(born) = child(search, cand, id, action(Pull::Single), &[hit.unit], single(cand.spend, tickets))
                    {
                        sink.place(tables, hit.next, born);
                    }

                    if let Some(pulled) = if rerolled { &outcome.pulled_dupe } else { &outcome.pulled }.as_ref().filter(|_| fed) {
                        let mut spend = cand.spend;
                        let kind = if held.banner.step_up { Pull::Fifteen } else { Pull::Eleven };

                        spend.rolls += u32::try_from(pulled.units.len()).unwrap_or(u32::MAX);

                        if held.banner.step_up {
                            spend.fifteens += 1;
                        } else {
                            spend.elevens += 1;
                        }

                        if let Some(born) = child(search, cand, id, action(kind), &pulled.units, spend) {
                            sink.place(tables, pulled.next, born);
                        }
                    }
                }
                Venue::Platinum | Venue::Legend => {
                    let platinum = held.venue == Venue::Platinum;
                    let (used, cap, dodged, dodges) = if platinum {
                        (cand.spend.platinum, budget.platinum, cand.spend.platinum_dodges, budget.platinum_dodges)
                    } else {
                        (cand.spend.legend, budget.legend, cand.spend.legend_dodges, budget.legend_dodges)
                    };

                    let Some(hit) = outcome.plain.filter(|_| used < cap) else {
                        continue;
                    };

                    let useful = search.wants(&cand.got, hit.unit);
                    let sniped = useful && hit.tier == LEGEND;

                    if !platinum && search.goal.reserve == Reserve::Legend && !sniped {
                        continue;
                    }

                    if !useful && dodged >= dodges {
                        continue;
                    }

                    let mut spend = cand.spend;

                    spend.rolls += 1;

                    if platinum {
                        spend.platinum += 1;
                        spend.platinum_dodges += u32::from(!useful);
                    } else {
                        spend.legend += 1;
                        spend.legend_dodges += u32::from(!useful);
                        spend.stretched += u32::from(!sniped);
                    }

                    let kind = if platinum { Pull::Platinum } else { Pull::Legend };

                    if let Some(born) = child(search, cand, id, action(kind), &[hit.unit], spend) {
                        sink.place(tables, hit.next, born);
                    }
                }
            }
        }
    }
}

fn merged(steps: Vec<Step>, markets: &[Market]) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::with_capacity(steps.len());
    let mut run: Vec<Step> = Vec::new();

    let flush = |run: &mut Vec<Step>, out: &mut Vec<Step>| {
        let whole = run.len() / ELEVEN_ROLLS * ELEVEN_ROLLS;

        for group in run[..whole].chunks(ELEVEN_ROLLS) {
            let Some((first, rest)) = group.split_first() else {
                continue;
            };

            let mut joined = first.clone();

            joined.pull = Pull::Eleven;

            for step in rest {
                joined.rolls.extend_from_slice(&step.rolls);
                joined.next = step.next;
            }

            out.push(joined);
        }

        out.extend(run.drain(..).skip(whole));
    };

    for step in steps {
        let mergeable = step.pull == Pull::Single && markets.get(step.market).is_some_and(|market| market.banner.guaranteed.is_none());
        let continues = run.last().is_some_and(|held| held.market == step.market);

        if !mergeable || !continues {
            flush(&mut run, &mut out);
        }

        if mergeable {
            run.push(step);
        } else {
            out.push(step);
        }
    }

    flush(&mut run, &mut out);
    out
}

fn spent(steps: &[Step], markets: &[Market], search: &Search) -> (Spend, Vec<u32>) {
    let mut spend = Spend::default();
    let mut got = vec![0u8; search.wanted.len()];

    for step in steps {
        let mut fresh = false;

        for (_, unit) in &step.rolls {
            if let Some(slot) = search.slot(*unit)
                && got[slot] < search.wanted[slot]
            {
                got[slot] += 1;
                fresh = true;
            } else {
                spend.np = spend.np.saturating_add(search.worth(*unit));
            }
        }

        let tickets = markets.get(step.market).is_some_and(|market| market.venue == Venue::Rare { tickets: true });

        spend.rolls += u32::try_from(step.rolls.len()).unwrap_or(u32::MAX);

        match step.pull {
            Pull::Single if tickets => spend.singles += 1,
            Pull::Single => spend.food_singles += 1,
            Pull::Eleven => spend.elevens += 1,
            Pull::Fifteen => spend.fifteens += 1,
            Pull::Platinum => {
                spend.platinum += 1;
                spend.platinum_dodges += u32::from(!fresh);
            }
            Pull::Legend => {
                spend.legend += 1;
                spend.legend_dodges += u32::from(!fresh);
            }
        }
    }

    (spend, got.into_iter().map(u32::from).collect())
}

fn moments(goal: &Goal, markets: &[Market]) -> (Vec<i64>, Vec<Option<(usize, usize)>>) {
    let opens = |market: &Market| market.starts.max(goal.from);
    let closes = |market: &Market| market.ends.min(goal.until);

    let mut moments: Vec<i64> = markets.iter().filter(|market| opens(market) < closes(market)).map(opens).collect();

    moments.sort_unstable();
    moments.dedup();

    let windows = markets
        .iter()
        .map(|market| {
            let first = moments.partition_point(|moment| *moment < opens(market));
            let last = moments.partition_point(|moment| *moment < closes(market)).checked_sub(1)?;

            (first <= last).then_some((first, last))
        })
        .collect();

    (moments, windows)
}

pub fn run(goal: &Goal, markets: &[Market], abort: &AtomicBool) -> Planned {
    let (rich, plain) = rayon::join(|| explore(goal, markets, abort, true), || explore(goal, markets, abort, false));

    if rich.aborted || plain.aborted {
        return Planned { aborted: true, ..Planned::default() };
    }

    let rank = |planned: &Planned| (planned.complete, planned.got.iter().sum::<u32>(), Reverse(cost(&planned.bill, &goal.budget).0), planned.bill.np);

    if rank(&rich) >= rank(&plain) { rich } else { plain }
}

fn explore(goal: &Goal, markets: &[Market], abort: &AtomicBool, prize: bool) -> Planned {
    let spots = goal.rows.saturating_mul(2);
    let mut requests: Vec<(u32, u32)> = goal.requests.iter().copied().filter(|(_, count)| *count > 0).collect();

    requests.sort_unstable();
    requests.dedup_by_key(|(unit, _)| *unit);

    if spots == 0 || requests.is_empty() {
        return Planned::default();
    }

    let (moments, windows) = moments(goal, markets);
    let mut seeds = Vec::with_capacity(spots);
    let mut state = goal.seed;

    for _ in 0..spots {
        seeds.push(state);
        state = seed_at(state, Spot(1));
    }

    let top = requests.iter().map(|(unit, _)| *unit as usize).max().unwrap_or(0);
    let mut slots = vec![UNSLOTTED; top + 1];

    for (slot, (unit, _)) in requests.iter().enumerate() {
        slots[*unit as usize] = u16::try_from(slot).unwrap_or(UNSLOTTED);
    }

    let mut closes = vec![None; requests.len()];

    for (market, window) in markets.iter().zip(&windows) {
        let Some((_, last)) = window else {
            continue;
        };

        for unit in market.banner.pools.iter().flatten() {
            if let Some(slot) = slots.get(*unit as usize).copied().filter(|slot| *slot != UNSLOTTED) {
                let held: &mut Option<usize> = &mut closes[usize::from(slot)];

                *held = Some(held.map_or(*last, |held| held.max(*last)));
            }
        }
    }

    let relevant = markets.iter().map(|market| market.banner.pools.iter().flatten().any(|unit| slots.get(*unit as usize).is_some_and(|slot| *slot != UNSLOTTED))).collect();

    let search = Search {
        goal,
        markets,
        seeds,
        moments,
        windows,
        wanted: requests.iter().map(|(_, count)| u8::try_from(*count).unwrap_or(u8::MAX)).collect(),
        slots,
        closes,
        relevant,
        limited: AtomicBool::new(false),
        prize,
    };

    let mut frontier = Frontier { search: &search, tables: Vec::new(), sink: Sink { buckets: (0..spots).map(|_| Bucket::default()).collect(), pool: Vec::new(), pending: 0, limit: None, beyond: false } };
    let mut arena: Vec<Kept> = Vec::new();
    let mut best_complete: Option<usize> = None;
    let mut deepest: Option<(u32, usize, Reverse<Cost>, usize)> = None;
    let mut aborted = false;

    let none: Rc<[u8]> = Rc::from(vec![0u8; requests.len()]);

    frontier.ensure(REACH);
    frontier.sink.place(&frontier.tables, 0, Cand { last: goal.last, time: 0, mark: marked(&none), got: none, obtained: 0, since: 0, spend: Spend::default(), cost: (0, u32::MAX, 0, 0, 0), parent: None, action: None, fresh: false });

    for spot in 0..spots {
        if abort.load(Ordering::Relaxed) {
            aborted = true;
            break;
        }

        let mut ranked = frontier.sink.take(spot);

        if ranked.is_empty() {
            if frontier.sink.pending == 0 {
                break;
            }

            continue;
        }

        frontier.ensure(spot + REACH);

        ranked.sort_unstable_by(|left, right| {
            (Reverse(left.obtained), left.cost, left.time, left.spend, left.last, &left.got[..]).cmp(&(Reverse(right.obtained), right.cost, right.time, right.spend, right.last, &right.got[..]))
        });
        ranked.truncate(BEAM);

        if let Some(limit) = frontier.sink.limit {
            ranked.retain(|cand| cand.cost < limit);
        }

        let layout = frontier.layout(spot);

        for cand in ranked {
            let id = arena.len();

            arena.push(Kept { parent: cand.parent, action: cand.action });

            let reach = (cand.obtained, spot, Reverse(cand.cost));

            if deepest.is_none_or(|(obtained, at, cost, _)| reach > (obtained, at, cost)) {
                deepest = Some((reach.0, reach.1, reach.2, id));
            }

            if cand.fresh && search.complete(&cand.got) {
                if frontier.sink.limit.is_none_or(|limit| cand.cost < limit) {
                    frontier.sink.limit = Some(cand.cost);
                    best_complete = Some(id);
                }

                continue;
            }

            if search.alive(&cand) {
                frontier.expand(spot, id, &cand, &layout);
            }
        }

        if frontier.sink.pending == 0 {
            break;
        }
    }

    let Some(best) = best_complete.or(deepest.map(|(_, _, _, id)| id)) else {
        info!(aborted, "Seedtrack plan found nothing to roll for");
        return Planned { aborted, ..Planned::default() };
    };

    let mut chain = Vec::new();
    let mut at = Some(best);

    while let Some(id) = at {
        let Some(kept) = arena.get(id) else {
            break;
        };

        chain.extend(kept.action);
        at = kept.parent;
    }

    chain.reverse();

    let steps = search.steps(&chain);
    let steps = if goal.priority == Priority::CatFood && goal.budget.cat_food > 0 {
        let joined = merged(steps.clone(), markets);
        let cheaper = search.cost(&spent(&joined, markets, &search).0).0 <= search.cost(&spent(&steps, markets, &search).0).0;

        if cheaper { joined } else { steps }
    } else {
        steps
    };
    let (spend, got) = spent(&steps, markets, &search);
    let complete = got.iter().zip(&search.wanted).all(|(got, wanted)| *got >= u32::from(*wanted));
    let unoffered = search.closes.iter().zip(&search.wanted).enumerate().any(|(slot, (closes, wanted))| closes.is_none() && got.get(slot).copied().unwrap_or(0) < u32::from(*wanted));
    let got = goal.requests.iter().map(|(unit, _)| search.slot(*unit).and_then(|slot| got.get(slot).copied()).unwrap_or(0)).collect();

    info!(steps = steps.len(), complete, aborted, "Seedtrack plan finished");

    let shortfall = (!complete).then(|| {
        if unoffered {
            Shortfall::Unoffered
        } else if frontier.sink.beyond {
            Shortfall::Range
        } else if search.limited.load(Ordering::Relaxed) {
            Shortfall::Limit
        } else {
            Shortfall::Unoffered
        }
    });

    Planned { bill: bill(&spend, &goal.budget, goal.priority), got, steps, complete, shortfall, aborted }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rare_only(units: &[u32]) -> Banner {
        Banner::new([0, 10_000, 0, 0, 0], None, units.iter().copied(), |_| Some(1))
    }

    fn goal(requests: Vec<(u32, u32)>, budget: Budget, priority: Priority) -> Goal {
        Goal { seed: 12_345, last: None, rows: 200, from: 0, until: i64::MAX, requests, priority, reserve: Reserve::Legend, limit: 0, budget, worth: Vec::new() }
    }

    // Asking for a unit the banner can drop should find it and stop right after it.
    #[test]
    fn a_reachable_request_ends_on_the_roll_that_gets_it() {
        let banner = rare_only(&[1, 2, 3, 4]);
        let markets = [Market { banner: &banner, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } }];
        let planned = run(&goal(vec![(3, 1)], Budget { cat_food: 100_000, ..Budget::default() }, Priority::Tickets), &markets, &AtomicBool::new(false));

        assert!(planned.complete);
        assert_eq!(planned.steps.last().and_then(|step| step.rolls.last()).map(|(_, unit)| *unit), Some(3));
        assert_eq!(planned.bill.rolls as usize, planned.steps.len());
    }

    // Rare Tickets cover rolls first under the ticket priority, and the rest falls on cat food.
    #[test]
    fn tickets_are_spent_before_cat_food_when_preferred() {
        let spend = Spend { singles: 5, ..Spend::default() };
        let budget = Budget { tickets: 3, ..Budget::default() };
        let billed = bill(&spend, &budget, Priority::Tickets);

        assert_eq!((billed.tickets, billed.cat_food), (3, 2 * SINGLE));
    }

    // Eleven singles in a row on one plain banner cost less as one 11-draw.
    #[test]
    fn eleven_singles_on_one_banner_become_an_eleven_draw() {
        let banner = rare_only(&[1, 2]);
        let markets = [Market { banner: &banner, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: false } }];
        let steps: Vec<Step> = (0..12).map(|at| Step { market: 0, pull: Pull::Single, at: 0, rolls: vec![(at * 2, 1)], next: at * 2 + 2 }).collect();
        let joined = merged(steps, &markets);

        assert_eq!(joined.len(), 2);
        assert_eq!(joined[0].pull, Pull::Eleven);
        assert_eq!(joined[0].rolls.len(), ELEVEN_ROLLS);
    }

    // A banner only becomes rollable once its window opens inside the plan's frame.
    #[test]
    fn a_banner_outside_the_frame_is_never_used() {
        let early = rare_only(&[1]);
        let late = rare_only(&[2]);
        let markets = [
            Market { banner: &early, starts: 0, ends: 10, venue: Venue::Rare { tickets: true } },
            Market { banner: &late, starts: 50, ends: 100, venue: Venue::Rare { tickets: true } },
        ];
        let framed = Goal { from: 20, until: 40, ..goal(vec![(2, 1)], Budget::default(), Priority::Tickets) };
        let planned = run(&framed, &markets, &AtomicBool::new(false));

        assert!(planned.steps.is_empty());
    }

    // A Platinum Ticket is worth more than a roll's cat food, so it is never spent just to move along.
    #[test]
    fn a_platinum_ticket_is_kept_when_it_gets_nothing_asked_for() {
        let banner = rare_only(&[1, 2, 3, 4]);
        let platinum = Banner::new([0, 0, 0, 10_000, 0], None, [50, 51], |_| Some(3));
        let markets = [
            Market { banner: &banner, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
            Market { banner: &platinum, starts: 0, ends: i64::MAX, venue: Venue::Platinum },
        ];
        let budget = Budget { cat_food: 100_000, platinum: 3, platinum_dodges: 3, ..Budget::default() };
        let planned = run(&goal(vec![(3, 2)], budget, Priority::Tickets), &markets, &AtomicBool::new(false));

        assert!(planned.complete);
        assert_eq!(planned.bill.platinum, 0);
    }

    // Under the Legend reserve a Legend Ticket only ever goes on a requested Legend Rare.
    #[test]
    fn a_legend_ticket_is_saved_for_legend_rares_by_default() {
        let banner = rare_only(&[1, 2, 3, 4]);
        let legend = Banner::new([0, 0, 0, 5_000, 5_000], None, [60, 70], |unit| Some(if unit == 70 { LEGEND } else { 3 }));
        let markets = [
            Market { banner: &banner, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
            Market { banner: &legend, starts: 0, ends: i64::MAX, venue: Venue::Legend },
        ];
        let budget = Budget { cat_food: 100_000, legend: 5, legend_dodges: 5, ..Budget::default() };
        let saving = run(&goal(vec![(60, 1), (3, 1)], budget, Priority::Tickets), &markets, &AtomicBool::new(false));

        assert!(saving.steps.iter().all(|step| step.pull != Pull::Legend));

        let lenient = Goal { reserve: Reserve::Uber, ..goal(vec![(60, 1), (3, 1)], budget, Priority::Tickets) };

        assert!(run(&lenient, &markets, &AtomicBool::new(false)).complete);
    }

    // A request that would need more rolls than the limit since the last one is given up on.
    #[test]
    fn a_request_past_the_limit_is_given_up() {
        let banner = rare_only(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let markets = [Market { banner: &banner, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } }];
        let tight = Goal { limit: 1, ..goal(vec![(9, 3)], Budget::default(), Priority::Tickets) };
        let planned = run(&tight, &markets, &AtomicBool::new(false));

        assert!(!planned.complete);
    }

    // Two banners that roll the same way give no reason to hop between them.
    #[test]
    fn identical_banners_are_not_hopped_between() {
        let first = rare_only(&[1, 2, 3, 4, 5, 6]);
        let second = rare_only(&[1, 2, 3, 4, 5, 6]);
        let markets = [
            Market { banner: &first, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
            Market { banner: &second, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
        ];
        let planned = run(&goal(vec![(6, 1), (5, 1), (4, 1)], Budget { tickets: 50, ..Budget::default() }, Priority::Tickets), &markets, &AtomicBool::new(false));

        assert!(planned.complete);
        assert!(planned.steps.windows(2).all(|pair| pair[0].market == pair[1].market));
    }

    // Filler rolls go on a banner that holds something asked for, not on one that holds nothing.
    #[test]
    fn filler_rolls_stay_on_a_banner_that_matters() {
        let rates = [0, 9_000, 0, 1_000, 0];
        let tier = |unit: u32| Some(if unit >= 50 { 3 } else { 1 });
        let idle = Banner::new(rates, None, [1, 2, 3, 4, 50], tier);
        let home = Banner::new(rates, None, [1, 2, 3, 4, 60], tier);
        let markets = [
            Market { banner: &idle, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
            Market { banner: &home, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
        ];
        let planned = run(&goal(vec![(60, 1)], Budget { tickets: 50, ..Budget::default() }, Priority::Tickets), &markets, &AtomicBool::new(false));

        assert!(planned.complete);
        assert!(planned.steps.iter().all(|step| step.market == 1));
    }

    // With no cat food at all, nothing that costs cat food is ever planned.
    #[test]
    fn a_zero_cat_food_budget_is_never_spent() {
        let banner = Banner::new([0, 9_000, 0, 1_000, 0], Some(3), [1, 2, 3, 50, 51], |unit| Some(if unit >= 50 { 3 } else { 1 }));
        let markets = [Market { banner: &banner, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } }];

        for priority in [Priority::Tickets, Priority::CatFood] {
            let planned = run(&goal(vec![(51, 1), (3, 1)], Budget { tickets: 12, ..Budget::default() }, priority), &markets, &AtomicBool::new(false));

            assert_eq!(planned.bill.cat_food, 0);
            assert!(planned.bill.tickets <= 12);
            assert!(planned.steps.iter().all(|step| step.pull == Pull::Single));
        }
    }

    // When two banners cost the same to reach a request, the filler rolls go where they are worth more NP.
    #[test]
    fn spare_rolls_lean_toward_the_banner_worth_more_np() {
        let plain = rare_only(&[1, 2, 3, 4]);
        let rich = rare_only(&[1, 20, 30, 40]);
        let markets = [
            Market { banner: &plain, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
            Market { banner: &rich, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
        ];
        let mut worth = vec![5; 41];

        for unit in [20, 30, 40] {
            worth[unit] = 50;
        }

        let planned = run(&Goal { worth, ..goal(vec![(1, 2)], Budget { tickets: 50, ..Budget::default() }, Priority::Tickets) }, &markets, &AtomicBool::new(false));

        assert!(planned.complete);
        assert!(planned.steps.iter().filter(|step| step.rolls.iter().all(|(_, unit)| *unit != 1)).all(|step| step.market == 1));
    }

    // Chasing NP never costs more or gets less than the plan that ignores it.
    #[test]
    fn np_never_costs_anything() {
        let plain = rare_only(&[1, 2, 3, 4, 5]);
        let rich = rare_only(&[1, 20, 30, 40, 50]);
        let markets = [
            Market { banner: &plain, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
            Market { banner: &rich, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: false } },
        ];
        let worth: Vec<u32> = (0..=50).map(|unit| if unit >= 20 { 150 } else { 5 }).collect();
        let base = goal(vec![(1, 3), (5, 1)], Budget { cat_food: 3_000, tickets: 10, ..Budget::default() }, Priority::Tickets);
        let costed = |worth: Vec<u32>| {
            let planned = run(&Goal { worth, ..goal(base.requests.clone(), base.budget, base.priority) }, &markets, &AtomicBool::new(false));

            (planned.got.iter().sum::<u32>(), cost(&planned.bill, &base.budget).0)
        };

        let (got, spent) = costed(Vec::new());
        let (rich_got, rich_spent) = costed(worth);

        assert!(rich_got >= got);
        assert!(rich_got > got || rich_spent <= spent);
    }

    // The same goal always gives the same plan, whatever order the hash maps happen to hold.
    #[test]
    fn a_plan_is_the_same_every_time() {
        let banner = rare_only(&[1, 2, 3, 4, 5, 6]);
        let other = rare_only(&[2, 4, 7, 8]);
        let markets = [
            Market { banner: &banner, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: true } },
            Market { banner: &other, starts: 0, ends: i64::MAX, venue: Venue::Rare { tickets: false } },
        ];
        let planned = || run(&goal(vec![(7, 1), (5, 2), (3, 1)], Budget { cat_food: 100_000, tickets: 4, ..Budget::default() }, Priority::Tickets), &markets, &AtomicBool::new(false));
        let first = planned();

        assert!(first.complete);

        for _ in 0..8 {
            assert_eq!(planned(), first);
        }
    }
}
