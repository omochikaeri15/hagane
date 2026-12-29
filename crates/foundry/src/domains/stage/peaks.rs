use rustc_hash::FxHashMap;

use codex::chapter::Stage;

use crate::systems::combat::registry::Magnification;

use super::StageRegistry;

const FIRST_CROWN: u8 = 1;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peaks {
    held: FxHashMap<u32, Magnification>,
}

impl Peaks {
    pub fn survey(registry: &StageRegistry) -> Self {
        Self::over(registry.stages.values())
    }

    pub fn over<'a>(stages: impl IntoIterator<Item = &'a Stage>) -> Self {
        let mut peaks = Self::default();

        for stage in stages {
            peaks.take(stage);
        }

        peaks
    }

    pub fn of(&self, enemy: u32) -> Option<Magnification> {
        self.held.get(&enemy).copied()
    }

    fn take(&mut self, stage: &Stage) {
        let crowns = FIRST_CROWN..=stage.max_crowns.max(FIRST_CROWN);

        for spawn in &stage.enemies {
            let Some(best) = crowns.clone().map(|crowns| Magnification::spawned(stage, spawn, crowns)).max_by_key(weight) else {
                continue;
            };

            self.held.entry(spawn.enemy_id).and_modify(|held| if weight(&best) > weight(held) { *held = best; }).or_insert(best);
        }
    }
}

fn weight(magnification: &Magnification) -> (i64, i64) {
    let scaled = |percent: i32| i64::from(percent) * i64::from(magnification.crown);
    let (hitpoints, attack) = (scaled(magnification.hitpoints), scaled(magnification.attack));

    (hitpoints.max(attack), hitpoints.min(attack))
}

#[cfg(test)]
mod tests {
    use codex::chapter::stage::BattlegroundEntry;
    use codex::chapter::Category;

    use super::*;

    fn spawn(enemy_id: u32, magnification: u32, atk_magnification: u32) -> BattlegroundEntry {
        BattlegroundEntry { enemy_id, magnification, atk_magnification, ..BattlegroundEntry::default() }
    }

    fn legend(enemies: Vec<BattlegroundEntry>) -> Stage {
        Stage { category: Category::StoriesOfLegend, enemies, ..Stage::default() }
    }

    #[test]
    fn the_peak_is_the_strongest_showing_across_stages_and_crowns() {
        let plain = legend(vec![spawn(7, 300, 300), spawn(9, 100, 100)]);
        let crowned = Stage { max_crowns: 4, crown_4_mag: Some(400), ..legend(vec![spawn(7, 200, 200)]) };
        let peaks = Peaks::over([&plain, &crowned]);

        // 200% under a 400% crown beats a flat 300%
        assert_eq!(peaks.of(7), Some(Magnification { hitpoints: 200, attack: 200, crown: 400 }));
        assert_eq!(peaks.of(9), Some(Magnification::even(100)));
        assert_eq!(peaks.of(8), None);
    }

    #[test]
    fn a_split_showing_counts_by_its_larger_side() {
        let stage = legend(vec![spawn(7, 400, 400), spawn(7, 100, 5000)]);

        assert_eq!(Peaks::over([&stage]).of(7), Some(Magnification::pair(100, 5000)));
    }

    #[test]
    fn the_same_stages_give_the_same_peaks() {
        let stage = legend(vec![spawn(7, 400, 400)]);

        assert_eq!(Peaks::over([&stage]), Peaks::over([&stage, &stage]));
        assert_ne!(Peaks::over([&stage]), Peaks::default());
    }
}
