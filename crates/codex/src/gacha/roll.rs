use std::fmt;

use crate::common::Rng;

pub const TIERS: usize = 5;
pub const RATE_SCALE: u32 = 10_000;
pub const GUARANTEED_DRAW: usize = 11;
pub(super) const REROLLED_BELOW: usize = 2;
const TRACKS: usize = 2;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Banner {
    pub rates: [u32; TIERS],
    pub pools: [Vec<u32>; TIERS],
    pub guaranteed: Option<usize>,
}

impl Banner {
    pub fn new(rates: [u32; TIERS], guaranteed: Option<usize>, units: impl IntoIterator<Item = u32>, tier: impl Fn(u32) -> Option<usize>) -> Self {
        let mut pools: [Vec<u32>; TIERS] = Default::default();

        for unit in units {
            if let Some(pool) = tier(unit).and_then(|held| pools.get_mut(held)) {
                pool.push(unit);
            }
        }

        Self { rates, pools, guaranteed }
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
    let value = held.unwrap_or_else(|| {
        state = Rng::advance(state);
        spent += 1;
        state % RATE_SCALE
    });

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
        return Some(Rolled { tier, unit: plain, plain, rerolls: 0, end: state, spent });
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
            return Some(Rolled { tier, unit, plain, rerolls, end: state, spent });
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
    pub tier: usize,
    pub unit: u32,
    pub reroll: Option<Detour>,
    pub detours: Vec<Detour>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guaranteed {
    pub tier: usize,
    pub unit: u32,
    pub next: Spot,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub cells: [Option<Cell>; TRACKS],
    pub guaranteed: [Option<Guaranteed>; TRACKS],
}

fn guaranteed(banner: &Banner, start: u32, spot: Spot, last: Option<u32>, tier: usize) -> Option<Guaranteed> {
    let mut state = start;
    let mut at = spot.0;
    let mut last = last;

    for _ in 1..GUARANTEED_DRAW {
        let rolled = draw(banner, state, last, None)?;

        state = rolled.end;
        at += rolled.spent;
        last = Some(rolled.unit);
    }

    let rolled = draw(banner, state, last, Some(tier))?;

    Some(Guaranteed { tier: rolled.tier, unit: rolled.unit, next: Spot(at + rolled.spent) })
}

pub fn lines(seed: u32, banner: &Banner, rows: usize) -> Vec<Line> {
    let spots = rows * TRACKS;
    let mut seeds = Vec::with_capacity(spots);
    let mut state = seed;

    for _ in 0..spots {
        seeds.push(state);
        state = Rng::advance(state);
    }

    let mut drawn: Vec<Option<Rolled>> = Vec::with_capacity(spots);
    let mut before: Vec<Option<u32>> = Vec::with_capacity(spots);

    for (index, start) in seeds.iter().enumerate() {
        let last = index.checked_sub(TRACKS).and_then(|earlier| drawn[earlier]).map(|rolled| rolled.plain);

        before.push(last);
        drawn.push(draw(banner, *start, last, None));
    }

    let mut cells: Vec<Option<Cell>> = drawn
        .iter()
        .enumerate()
        .map(|(index, rolled)| {
            rolled.map(|rolled| Cell {
                spot: Spot(index),
                tier: rolled.tier,
                unit: rolled.plain,
                reroll: (rolled.rerolls > 0).then_some(Detour { from: None, unit: rolled.unit, next: Spot(index + rolled.spent) }),
                detours: Vec::new(),
            })
        })
        .collect();

    for (index, rolled) in drawn.iter().enumerate() {
        let Some(rolled) = rolled.filter(|rolled| rolled.rerolls > 0) else {
            continue;
        };

        let target = index + rolled.spent;

        let (Some(start), Some(Some(shown))) = (seeds.get(target), drawn.get(target)) else {
            continue;
        };

        let Some(arrived) = draw(banner, *start, Some(rolled.unit), None) else {
            continue;
        };

        if (arrived.unit, arrived.spent) == (shown.unit, shown.spent) {
            continue;
        }

        if let Some(Some(cell)) = cells.get_mut(target) {
            cell.detours.push(Detour { from: Some(Spot(index)), unit: arrived.unit, next: Spot(target + arrived.spent) });
        }
    }

    let mut cells = cells.into_iter();

    (0..rows)
        .map(|row| {
            let guaranteed = Track::ALL.map(|track| {
                let spot = Spot::at(row, track);

                banner.guaranteed.and_then(|tier| guaranteed(banner, seeds[spot.0], spot, before[spot.0], tier))
            });

            Line { cells: [cells.next().flatten(), cells.next().flatten()], guaranteed }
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
                let lines = lines(seed, &banner, 3);
                let cell = lines[1].cells[0].clone()?;

                cell.reroll.is_some().then_some((cell, lines))
            })
            .expect("some seed repeats a rare on track A");

        let reroll = cell.reroll.unwrap();

        assert_eq!(cell.unit, line[0].cells[0].as_ref().unwrap().unit);
        assert_ne!(reroll.unit, cell.unit);
        assert_eq!(reroll.next.to_string(), "3B");
    }

    #[test]
    fn a_lone_rare_never_rerolls() {
        let banner = rare_only(&[5]);

        assert!(lines(42, &banner, 20).iter().flat_map(|line| line.cells.iter().flatten()).all(|cell| cell.reroll.is_none()));
    }

    // The guaranteed unit takes no rarity roll, so an eleven-draw from 1A ends on 11B.
    #[test]
    fn a_guaranteed_draw_spends_one_seed_on_its_last_unit() {
        let banner = Banner::new([0, 7000, 2500, 500, 0], Some(3), [10, 20, 30], |unit| Some(unit as usize / 10));

        let line = &lines(99, &banner, 1)[0];
        let promised = line.guaranteed[0].unwrap();

        assert_eq!(promised.tier, 3);
        assert_eq!(promised.unit, 30);
        assert_eq!(promised.next.to_string(), "11B");
    }

    #[test]
    fn spots_name_their_row_and_track() {
        assert_eq!(Spot::at(0, Track::A).to_string(), "1A");
        assert_eq!(Spot::at(4, Track::B).to_string(), "5B");
        assert_eq!(Spot(7).track(), Track::B);
    }
}
