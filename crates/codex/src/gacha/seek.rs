use crate::common::Rng;

use super::roll::{draw, Banner, RATE_SCALE, REROLLED_BELOW};

pub const SEEDS: u64 = 1 << 32;

pub fn trace(banner: &Banner, seed: u32, units: &[u32]) -> Option<u32> {
    let (first, rest) = units.split_first()?;

    let plain = draw(banner, seed, None, None)?;
    let opened = if plain.unit == *first {
        plain
    } else {
        let doubled = draw(banner, seed, Some(plain.unit), None)?;

        if doubled.rerolls == 0 || doubled.unit != *first {
            return None;
        }

        doubled
    };

    let mut state = opened.end;
    let mut last = opened.unit;

    for unit in rest {
        let rolled = draw(banner, state, Some(last), None)?;

        if rolled.unit != *unit {
            return None;
        }

        state = rolled.end;
        last = rolled.unit;
    }

    Some(state)
}

const BLOCK: usize = 256;
const LARGEST_POOL: usize = 1 << 16;
const HALF: u64 = 0xffff_ffff;

const fn magic(divisor: u32) -> u64 {
    (u64::MAX / divisor as u64).wrapping_add(1)
}

#[inline(always)]
const fn reduce(value: u32, magic: u64, divisor: u32) -> u32 {
    let low = magic.wrapping_mul(value as u64);
    let divisor = divisor as u64;

    (((low >> 32) * divisor + (((low & HALF) * divisor) >> 32)) >> 32) as u32
}

pub struct Seeker<'a> {
    banner: &'a Banner,
    units: Vec<u32>,
    first: u32,
    low: u32,
    width: u32,
    pool: &'a [u32],
    size: u32,
    sized: u64,
    rerolls: bool,
    smaller: u32,
    smaller_sized: u64,
    twins: Vec<bool>,
    lone: Option<u32>,
}

impl<'a> Seeker<'a> {
    pub fn new(banner: &'a Banner, units: &[u32]) -> Option<Self> {
        let first = *units.first()?;
        let tier = banner.holds(first)?;
        let (low, high) = banner.window(tier);

        if low >= high || low >= RATE_SCALE {
            return None;
        }

        let pool = banner.pools[tier].as_slice();

        if pool.len() >= LARGEST_POOL {
            return None;
        }

        let size = u32::try_from(pool.len()).ok()?;
        let smaller = size.saturating_sub(1).max(1);
        let twins: Vec<bool> = pool.iter().map(|unit| pool.iter().filter(|other| *other == unit).count() > 1).collect();
        let lone = (!twins.contains(&true)).then(|| pool.iter().position(|unit| *unit == first)).flatten().and_then(|slot| u32::try_from(slot).ok());

        Some(Self {
            banner,
            units: units.to_vec(),
            first,
            low,
            width: high.min(RATE_SCALE) - low,
            pool,
            size,
            sized: magic(size),
            rerolls: tier < REROLLED_BELOW && size > 1,
            smaller,
            smaller_sized: magic(smaller),
            twins,
            lone,
        })
    }

    pub fn scan(&self, from: u64, to: u64, found: &mut Vec<u32>) {
        let from = from.max(1);
        let to = to.min(SEEDS);

        if from >= to {
            return;
        }

        match self.lone {
            Some(target) => self.sweep(from, to, target, found),
            None => self.walk(from, to, found),
        }
    }

    fn sweep(&self, from: u64, to: u64, target: u32, found: &mut Vec<u32>) {
        let (low, width, size, sized, smaller, smaller_sized) = (self.low, self.width, self.size, self.sized, self.smaller, self.smaller_sized);
        let rerolls = u8::from(self.rerolls);
        let mut flags = [0u8; BLOCK];
        let mut start = from;

        while start < to {
            let end = (start + BLOCK as u64).min(to);
            let count = (end - start) as usize;

            for (offset, flag) in flags[..count].iter_mut().enumerate() {
                let seed = (start + offset as u64) as u32;
                let rarity = Rng::advance(seed);
                let inside = u8::from((rarity % RATE_SCALE).wrapping_sub(low) < width);
                let picked = Rng::advance(rarity);
                let slot = reduce(picked, sized, size);
                let again = reduce(Rng::advance(picked), smaller_sized, smaller);
                let direct = u8::from(slot == target);
                let rerolled = rerolls & u8::from(slot != target) & u8::from(again == target.wrapping_sub(u32::from(target > slot)));

                *flag = inside & (direct | rerolled);
            }

            for (offset, flag) in flags[..count].iter().enumerate() {
                if *flag != 0 && let Some(end) = trace(self.banner, (start + offset as u64) as u32, &self.units) {
                    found.push(end);
                }
            }

            start = end;
        }
    }

    fn walk(&self, from: u64, to: u64, found: &mut Vec<u32>) {
        let pool = self.pool;

        for wide in from..to {
            let seed = wide as u32;
            let rarity = Rng::advance(seed);

            if (rarity % RATE_SCALE).wrapping_sub(self.low) >= self.width {
                continue;
            }

            let picked = Rng::advance(rarity);
            let slot = reduce(picked, self.sized, self.size) as usize;
            let pick = pool[slot];

            let hit = if pick == self.first {
                true
            } else if !self.rerolls {
                false
            } else if self.twins[slot] {
                true
            } else {
                let again = reduce(Rng::advance(picked), self.smaller_sized, self.smaller) as usize;

                pool[again + usize::from(again >= slot)] == self.first
            };

            if hit && let Some(end) = trace(self.banner, seed, &self.units) {
                found.push(end);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gacha::roll::lines;

    fn banner() -> Banner {
        Banner::new([0, 7000, 2500, 500, 0], None, 0..40, |unit| Some(1 + (unit % 3) as usize))
    }

    fn scanned(banner: &Banner, units: &[u32], around: u32) -> Vec<u32> {
        let seeker = Seeker::new(banner, units).unwrap();
        let mut found = Vec::new();

        seeker.scan(u64::from(around) - 5_000, u64::from(around) + 5_000, &mut found);
        found
    }

    // The quick sweep and the unit-by-unit walk must agree; a repeated unit forces the walk.
    #[test]
    fn the_sweep_and_the_walk_find_the_same_seeds() {
        let lone = banner();
        let twinned = Banner::new([0, 7000, 2500, 500, 0], None, (0..40).chain([1, 4]), |unit| Some(1 + (unit % 3) as usize));

        for banner in [&lone, &twinned] {
            let seed = 0x0bad_cafe;
            let first = draw(banner, seed, None, None).unwrap().unit;

            let mut walked = Vec::new();
            let seeker = Seeker::new(banner, &[first]).unwrap();
            seeker.walk(u64::from(seed) - 5_000, u64::from(seed) + 5_000, &mut walked);

            assert_eq!(scanned(banner, &[first], seed), walked);
            assert!(!walked.is_empty());
        }

        assert!(Seeker::new(&twinned, &[1]).unwrap().lone.is_none());
    }

    #[test]
    fn the_shortcut_remainder_is_exact() {
        let mut state = 12345u32;

        for divisor in [1u32, 2, 3, 7, 39, 40, 10_000, 65_535] {
            for _ in 0..2_000 {
                state = Rng::advance(state);
                assert_eq!(reduce(state, magic(divisor), divisor), state % divisor, "{state} % {divisor}");
            }
        }
    }

    // Rolls read off the tracker lead back to the seed that comes after them.
    #[test]
    fn rolls_read_off_the_tracker_find_their_seed() {
        let banner = banner();

        let (seed, drawn) = (0x1234_5678u32..)
            .find_map(|seed| {
                let cells: Vec<_> = lines(seed, &banner, 6, None).into_iter().map(|line| line.cells[0].clone().unwrap()).collect();

                cells.iter().all(|cell| cell.reroll.is_none()).then(|| (seed, cells.iter().map(|cell| cell.unit).collect::<Vec<u32>>()))
            })
            .unwrap();

        let expected = (0..drawn.len() * 2).fold(seed, |state, _| Rng::advance(state));

        let seeker = Seeker::new(&banner, &drawn).unwrap();
        let mut found = Vec::new();
        seeker.scan(u64::from(seed) - 1_000, u64::from(seed) + 1_000, &mut found);

        assert_eq!(found, [expected]);
        assert_eq!(trace(&banner, seed, &drawn), Some(expected));
    }

    // When the first roll repeated whatever came before it, the rerolled unit still leads to the seed.
    #[test]
    fn a_rerolled_first_roll_is_still_found() {
        let banner = banner();

        let (seed, first, end) = (1u32..)
            .find_map(|seed| {
                let plain = draw(&banner, seed, None, None)?;
                let doubled = draw(&banner, seed, Some(plain.unit), None)?;

                (doubled.rerolls > 0).then_some((seed, doubled.unit, doubled.end))
            })
            .unwrap();

        let next = draw(&banner, end, Some(first), None).unwrap();

        assert_eq!(trace(&banner, seed, &[first, next.unit]), Some(next.end));
    }
}
