use std::fmt;

use crate::common::Rng;

pub const TIERS: usize = 5;
pub const RATE_SCALE: u32 = 10_000;
pub const GUARANTEED_DRAW: usize = 11;
pub const STEP_UP_DRAW: usize = 15;
pub const UBER: usize = 3;
pub const LEGEND: usize = 4;
pub(super) const REROLLED_BELOW: usize = 2;
const TRACKS: usize = 2;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Banner {
    pub rates: [u32; TIERS],
    pub pools: [Vec<u32>; TIERS],
    pub guaranteed: Option<usize>,
    pub step_up: bool,
}

impl Banner {
    pub fn new(rates: [u32; TIERS], guaranteed: Option<usize>, units: impl IntoIterator<Item = u32>, tier: impl Fn(u32) -> Option<usize>) -> Self {
        let mut pools: [Vec<u32>; TIERS] = Default::default();

        for unit in units {
            if let Some(pool) = tier(unit).and_then(|held| pools.get_mut(held)) {
                pool.push(unit);
            }
        }

        Self { rates, pools, guaranteed, step_up: false }
    }

    pub fn draws(&self) -> usize {
        if self.step_up { STEP_UP_DRAW } else { GUARANTEED_DRAW }
    }

    pub fn tier(&self, value: u32) -> Option<usize> {
        let mut ceiling = 0u32;

        for (tier, rate) in self.rates.iter().enumerate() {
            ceiling = ceiling.saturating_add(*rate);

            if value < ceiling {
                return Some(tier);
            }
        }

        None
    }

    pub fn holds(&self, unit: u32) -> Option<usize> {
        self.pools.iter().position(|pool| pool.contains(&unit))
    }

    pub(super) fn window(&self, tier: usize) -> (u32, u32) {
        let below = self.rates[..tier.min(TIERS)].iter().fold(0u32, |sum, rate| sum.saturating_add(*rate));
        let through = below.saturating_add(self.rates.get(tier).copied().unwrap_or(0));

        (below, through)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rolled {
    pub value: Option<u32>,
    pub tier: usize,
    pub unit: u32,
    pub plain: u32,
    pub rerolls: usize,
    pub end: u32,
    pub spent: usize,
}

pub fn draw(banner: &Banner, state: u32, last: Option<u32>, forced: Option<usize>) -> Option<Rolled> {
    let mut state = state;
    let mut spent = 0;

    let held = forced.map(|tier| banner.window(tier).0).filter(|value| *value < RATE_SCALE);
    let rolled = held.is_none().then(|| {
        state = Rng::advance(state);
        spent += 1;
        state % RATE_SCALE
    });
    let value = held.or(rolled).unwrap_or_default();

    let tier = banner.tier(value)?;
    let pool = &banner.pools[tier];

    if pool.is_empty() {
        return None;
    }

    let checked = pool.len() != 1 && tier < REROLLED_BELOW;

    state = Rng::advance(state);
    spent += 1;

    let plain = pool[(state % pool.len() as u32) as usize];

    if !checked || Some(plain) != last {
        return Some(Rolled { value: rolled, tier, unit: plain, plain, rerolls: 0, end: state, spent });
    }

    let mut left: Vec<u32> = pool.clone();
    let mut slot = (state % pool.len() as u32) as usize;
    let mut rerolls = 0;

    loop {
        left.remove(slot);
        rerolls += 1;

        let checked = left.len() != 1;

        state = Rng::advance(state);
        spent += 1;
        slot = (state % left.len() as u32) as usize;

        let unit = left[slot];

        if !checked || Some(unit) != last {
            return Some(Rolled { value: rolled, tier, unit, plain, rerolls, end: state, spent });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Track {
    A,
    B,
}

impl Track {
    pub const ALL: [Self; TRACKS] = [Self::A, Self::B];

    pub const fn letter(self) -> char {
        match self {
            Self::A => 'A',
            Self::B => 'B',
        }
    }

    const fn offset(self) -> usize {
        match self {
            Self::A => 0,
            Self::B => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Spot(pub usize);

impl Spot {
    pub const fn at(row: usize, track: Track) -> Self {
        Self(row * TRACKS + track.offset())
    }

    pub const fn row(self) -> usize {
        self.0 / TRACKS
    }

    pub const fn track(self) -> Track {
        if self.0.is_multiple_of(TRACKS) { Track::A } else { Track::B }
    }
}

impl fmt::Display for Spot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.row() + 1, self.track().letter())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Detour {
    pub from: Option<Spot>,
    pub unit: u32,
    pub next: Spot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub spot: Spot,
    pub value: Option<u32>,
    pub tier: usize,
    pub unit: u32,
    pub next: Spot,
    pub reroll: Option<Detour>,
    pub detours: Vec<Detour>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guaranteed {
    pub tier: usize,
    pub unit: u32,
    pub path: Vec<Spot>,
    pub before: Spot,
    pub next: Spot,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub cells: [Option<Cell>; TRACKS],
    pub guaranteed: [Option<Guaranteed>; TRACKS],
    pub guaranteed_rerolled: [Option<Guaranteed>; TRACKS],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stride {
    pub spot: Spot,
    pub state: u32,
    pub last: Option<u32>,
    pub unit: u32,
    pub tier: usize,
    pub next: Spot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulled {
    pub rolls: Vec<(Spot, u32)>,
    pub tier: usize,
    pub next: Spot,
}

pub fn pull(banner: &Banner, start: u32, spot: Spot, last: Option<u32>) -> Option<Pulled> {
    let tier = banner.guaranteed?;
    let mut state = start;
    let mut at = spot.0;
    let mut last = last;
    let draws = banner.draws();
    let mut rolls = Vec::with_capacity(draws);

    for _ in 1..draws {
        let rolled = draw(banner, state, last, None)?;

        rolls.push((Spot(at), rolled.unit));
        state = rolled.end;
        at += rolled.spent;
        last = Some(rolled.unit);
    }

    let rolled = draw(banner, state, last, Some(tier))?;

    rolls.push((Spot(at), rolled.unit));

    Some(Pulled { rolls, tier: rolled.tier, next: Spot(at + rolled.spent) })
}

fn guaranteed(banner: &Banner, start: u32, spot: Spot, last: Option<u32>) -> Option<Guaranteed> {
    let pulled = pull(banner, start, spot, last)?;
    let (before, unit) = pulled.rolls.last().copied()?;
    let path = pulled.rolls[..pulled.rolls.len() - 1].iter().map(|(at, _)| *at).collect();

    Some(Guaranteed { tier: pulled.tier, unit, path, before, next: pulled.next })
}

pub fn seed_at(seed: u32, spot: Spot) -> u32 {
    (0..spot.0).fold(seed, |state, _| Rng::advance(state))
}

pub fn walk(banner: &Banner, seed: u32, from: Spot, last: Option<u32>, until: Spot) -> Vec<Stride> {
    let mut state = seed_at(seed, from);
    let mut at = from;
    let mut last = last;
    let mut strides = Vec::new();

    while at < until {
        let Some(rolled) = draw(banner, state, last, None) else {
            break;
        };

        let next = Spot(at.0 + rolled.spent);

        strides.push(Stride { spot: at, state, last, unit: rolled.unit, tier: rolled.tier, next });
        state = rolled.end;
        at = next;
        last = Some(rolled.unit);
    }

    strides
}

pub fn lines(seed: u32, banner: &Banner, rows: usize, last: Option<u32>) -> Vec<Line> {
    let spots = rows * TRACKS;
    let mut seeds = Vec::with_capacity(spots);
    let mut state = seed;

    for _ in 0..spots {
        seeds.push(state);
        state = Rng::advance(state);
    }

    let plain: Vec<Option<Rolled>> = seeds.iter().map(|start| draw(banner, *start, None, None)).collect();
    let rerolled: Vec<Option<Rolled>> = seeds
        .iter()
        .zip(&plain)
        .map(|(start, plain)| plain.and_then(|plain| draw(banner, *start, Some(plain.unit), None)).filter(|rolled| rolled.rerolls > 0))
        .collect();

    let mut arrivals: Vec<Vec<(Spot, u32)>> = vec![Vec::new(); spots];
    let mut cells: Vec<Option<Cell>> = Vec::with_capacity(spots);

    for index in 0..spots {
        let Some(normal) = plain[index] else {
            cells.push(None);
            continue;
        };

        let dupe = rerolled[index];
        let above = index.checked_sub(TRACKS).map_or_else(|| last.filter(|_| index == 0), |earlier| plain[earlier].map(|rolled| rolled.unit));
        let repeats = |last: Option<u32>| dupe.is_some() && last == Some(normal.unit);
        let leads = repeats(above);

        let detours: Vec<Detour> = arrivals[index]
            .iter()
            .filter(|(_, last)| repeats(Some(*last)) != leads)
            .filter_map(|(from, _)| {
                let other = if leads { Some(normal) } else { dupe }?;

                Some(Detour { from: Some(*from), unit: other.unit, next: Spot(index + other.spent) })
            })
            .collect();

        if let Some(dupe) = dupe.filter(|_| leads || !detours.is_empty())
            && let Some(landing) = arrivals.get_mut(index + dupe.spent)
        {
            landing.push((Spot(index), dupe.unit));
        }

        cells.push(Some(Cell {
            spot: Spot(index),
            value: normal.value,
            tier: normal.tier,
            unit: normal.unit,
            next: Spot(index + normal.spent),
            reroll: dupe.filter(|_| leads).map(|dupe| Detour { from: None, unit: dupe.unit, next: Spot(index + dupe.spent) }),
            detours,
        }));
    }

    let mut cells = cells.into_iter();

    (0..rows)
        .map(|row| {
            let promised = |track: Track, rerolled_first: bool| {
                let spot = Spot::at(row, track);
                let last = if rerolled_first { rerolled[spot.0].and(plain[spot.0]).map(|plain| plain.unit) } else { None };

                banner.guaranteed.filter(|_| !rerolled_first || last.is_some()).and_then(|_| guaranteed(banner, seeds[spot.0], spot, last))
            };

            Line {
                cells: [cells.next().flatten(), cells.next().flatten()],
                guaranteed: Track::ALL.map(|track| promised(track, false)),
                guaranteed_rerolled: Track::ALL.map(|track| promised(track, true)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rare_only(units: &[u32]) -> Banner {
        Banner::new([0, RATE_SCALE, 0, 0, 0], None, units.iter().copied(), |_| Some(1))
    }

    #[test]
    fn a_seed_steps_by_xorshift() {
        let banner = rare_only(&[7, 8, 9]);
        let rolled = draw(&banner, 1, None, None).unwrap();

        let rarity = Rng::advance(1);
        let slot = Rng::advance(rarity);

        assert_eq!(rolled.end, slot);
        assert_eq!(rolled.unit, [7, 8, 9][(slot % 3) as usize]);
        assert_eq!(rolled.spent, 2);
    }

    // A rare that repeats the last unit is drawn again from the rest, which costs a seed and
    // moves the next roll onto the other track.
    #[test]
    fn a_duplicate_rare_switches_tracks() {
        let banner = rare_only(&[1, 2]);

        let (cell, line) = (1..10_000u32)
            .find_map(|seed| {
                let lines = lines(seed, &banner, 3, None);
                let cell = lines[1].cells[0].clone()?;

                cell.reroll.is_some().then_some((cell, lines))
            })
            .expect("some seed repeats a rare on track A");

        let reroll = cell.reroll.unwrap();

        assert_eq!(cell.unit, line[0].cells[0].as_ref().unwrap().unit);
        assert_ne!(reroll.unit, cell.unit);
        assert_eq!(reroll.next.to_string(), "3B");
    }

    // A reroll you only hit by switching tracks still moves you, so wherever it lands has to be
    // checked against the unit it rerolled into, not the cell above.
    #[test]
    fn a_reroll_reached_by_a_switch_feeds_the_cell_it_lands_on() {
        let banner = rare_only(&[1, 2, 3]);

        let (source, landing) = (1..50_000u32)
            .find_map(|seed| {
                let cells: Vec<Cell> = lines(seed, &banner, 30, None).into_iter().flat_map(|line| line.cells).flatten().collect();

                cells.iter().filter(|cell| cell.reroll.is_none()).find_map(|cell| {
                    let from = cell.detours.first()?.from?;
                    let source = cells.iter().find(|other| other.spot == from && other.reroll.is_none())?;

                    Some((source.clone(), cell.clone()))
                })
            })
            .expect("some seed chains a second reroll through a switch");

        assert!(source.detours.iter().any(|detour| detour.next == landing.spot));
        assert_ne!(landing.detours[0].unit, landing.unit);
    }

    #[test]
    fn a_lone_rare_never_rerolls() {
        let banner = rare_only(&[5]);

        assert!(lines(42, &banner, 20, None).iter().flat_map(|line| line.cells.iter().flatten()).all(|cell| cell.reroll.is_none()));
    }

    // The guaranteed unit takes no rarity roll, so an eleven-draw from 1A ends on 11B.
    #[test]
    fn a_guaranteed_draw_spends_one_seed_on_its_last_unit() {
        let banner = Banner::new([0, 7000, 2500, 500, 0], Some(3), [10, 20, 30], |unit| Some(unit as usize / 10));

        let line = &lines(99, &banner, 1, None)[0];
        let promised = line.guaranteed[0].clone().unwrap();

        assert_eq!(promised.tier, 3);
        assert_eq!(promised.unit, 30);
        assert_eq!(promised.before.to_string(), "11A");
        assert_eq!(promised.path.len(), GUARANTEED_DRAW - 1);
        assert_eq!(promised.path.last().map(ToString::to_string).as_deref(), Some("10A"));
        assert_eq!(promised.next.to_string(), "11B");
    }

    // Whatever you pulled last decides whether the next 1A repeats it.
    #[test]
    fn the_last_unit_decides_whether_1a_rerolls() {
        let banner = rare_only(&[1, 2]);
        let first = lines(7, &banner, 1, None)[0].cells[0].clone().unwrap();

        assert!(first.reroll.is_none());
        assert!(lines(7, &banner, 1, Some(first.unit))[0].cells[0].clone().unwrap().reroll.is_some());
    }

    #[test]
    fn a_seed_at_a_spot_is_that_many_steps_on() {
        assert_eq!(seed_at(1, Spot(0)), 1);
        assert_eq!(seed_at(1, Spot(2)), Rng::advance(Rng::advance(1)));
    }

    // A step-up pays out on its fifteenth roll, 3 + 5 + 7, so it lands four rows further on.
    #[test]
    fn a_step_up_guarantees_its_fifteenth_roll() {
        let banner = Banner { step_up: true, ..Banner::new([0, 7000, 2500, 500, 0], Some(3), [10, 20, 30], |unit| Some(unit as usize / 10)) };
        let promised = lines(99, &banner, 1, None)[0].guaranteed[0].clone().unwrap();

        assert_eq!(promised.path.len(), STEP_UP_DRAW - 1);
        assert_eq!(promised.before.to_string(), "15A");
        assert_eq!(promised.next.to_string(), "15B");
    }

    // Walking single rolls from a cell follows the same path an 11-draw takes before its last roll.
    #[test]
    fn a_walk_follows_the_rolls_a_draw_would_make() {
        let banner = Banner::new([0, 9000, 0, 1000, 0], Some(3), [1, 2, 30], |unit| Some(if unit >= 30 { 3 } else { 1 }));

        for seed in 1..200u32 {
            let start = seed_at(seed, Spot(3));
            let pulled = pull(&banner, start, Spot(3), Some(1)).unwrap();
            let strides = walk(&banner, seed, Spot(3), Some(1), Spot(200));
            let walked: Vec<(Spot, u32)> = strides.iter().take(GUARANTEED_DRAW - 1).map(|stride| (stride.spot, stride.unit)).collect();

            assert_eq!(walked, pulled.rolls[..GUARANTEED_DRAW - 1]);
            assert!(strides.windows(2).all(|pair| pair[0].next == pair[1].spot && pair[1].last == Some(pair[0].unit)));
        }
    }

    #[test]
    fn spots_name_their_row_and_track() {
        assert_eq!(Spot::at(0, Track::A).to_string(), "1A");
        assert_eq!(Spot::at(4, Track::B).to_string(), "5B");
        assert_eq!(Spot(7).track(), Track::B);
    }
}
