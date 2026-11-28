use std::sync::atomic::{AtomicBool, Ordering};

use codex::gacha::{Banner, Seeker, SEEDS};
use rayon::prelude::*;
use tracing::info;

use crate::common::job::ProgressCounter;

const CHUNK: u64 = 1 << 22;
const KEPT: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub seeds: Vec<u32>,
    pub total: usize,
    pub aborted: bool,
}

pub fn run(banner: &Banner, units: &[u32], abort: &AtomicBool, progress: &ProgressCounter) -> Found {
    let chunks = SEEDS.div_ceil(CHUNK) as usize;

    let Some(seeker) = Seeker::new(banner, units) else {
        info!(rolls = units.len(), "Seedtrack search skipped: the first roll is not in this banner");
        return Found::default();
    };

    progress.reset(chunks);

    let (total, mut seeds) = (0..chunks)
        .into_par_iter()
        .map(|chunk| {
            if abort.load(Ordering::Relaxed) {
                return (0, Vec::new());
            }

            let from = chunk as u64 * CHUNK;
            let mut found = Vec::new();

            seeker.scan(from, from + CHUNK, &mut found);
            progress.advance();

            let total = found.len();
            found.truncate(KEPT);

            (total, found)
        })
        .reduce(
            || (0, Vec::new()),
            |(left_total, mut left), (right_total, right)| {
                left.extend(right);
                left.truncate(KEPT);

                (left_total + right_total, left)
            },
        );

    seeds.sort_unstable();
    seeds.dedup();

    let aborted = abort.load(Ordering::Relaxed);
    info!(rolls = units.len(), total, aborted, "Seedtrack search finished");

    Found { seeds, total, aborted }
}
