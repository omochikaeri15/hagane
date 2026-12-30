mod background;
mod battleground;
pub mod castle;
mod certification_preset;
mod charagroup;
mod continuation;
mod cost;
mod difficulty_level;
mod drop_chara;
mod fixed_formation;
mod mapstagedata;
mod scatcpusetting;
mod stage_option;
mod stagename;
mod xp;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::chapter::Category;

pub use background::{Background, BackgroundEntry, BackgroundError, Rgba};
pub use battleground::{Battleground, BattlegroundEntry, BattlegroundError, BossType, EnemyAmount, Rows, AMOUNT_CELL, ATTACK_CELL, ENEMY_CELL};
pub use certification_preset::{AbilityType, CannonType, CertificationPreset, CertificationPresetError, EvolutionForm, PresetAbility, PresetChara, PresetTreasure, TreasureType};
pub use charagroup::{CharaGroup, CharaGroupEntry, CharaGroupError, CharaGroupType};
pub use continuation::{continuations, Continuation};
pub use cost::{resolve_energy, CataminGrade, CostType, ResolvedCost};
pub use difficulty_level::{DifficultyLevel, DifficultyLevelError};
pub use drop_chara::{DropChara, DropCharaError};
pub use fixed_formation::{FixedFormation, FixedFormationEntry, FixedFormationError};
pub use mapstagedata::{DropOdds, DropReward, MapStageData, MapStageDataEntry, MapStageDataError, MapStageDataHeader, RewardStructure, TimedScore};
pub use scatcpusetting::{ScatCpuSetting, ScatCpuSettingError};
pub use stage_option::{StageOption, StageOptionEntry, StageOptionError};
pub use stagename::{StageName, StageNameEntry, StageNameError};
pub use xp::{story_xp, story_xp_after};

const WHOLE: u32 = 100;
const EMPIRE_CHAPTERS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnScale {
    pub hitpoints: u32,
    pub attack: u32,
    pub crown: u32,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Stage {
    pub name: String,
    pub category: Category,
    pub map_id: u32,
    pub stage_id: u32,
    pub base_id: i32,
    pub anim_base_id: u32,
    pub width: u32,
    pub base_hp: u32,
    pub min_spawn: u32,
    pub max_spawn: u32,
    pub background_id: u32,
    pub max_enemies: u32,
    pub time_limit: u32,
    pub is_no_continues: bool,
    pub continuations: Vec<Continuation>,
    pub is_base_indestructible: bool,
    pub unknown_value: u32,
    pub enemies: Vec<BattlegroundEntry>,
    pub cost: u32,
    pub declared_cost_type: CostType,
    pub xp: u32,
    pub init_track: u32,
    pub bgm_change_percent: u32,
    pub boss_track: i16,
    pub rewards: RewardStructure,
    pub difficulty: u16,
    pub max_crowns: u8,
    pub target_crowns: i8,
    pub crown_1_mag: Option<u32>,
    pub crown_2_mag: Option<u32>,
    pub crown_3_mag: Option<u32>,
    pub crown_4_mag: Option<u32>,
    pub rarity_mask: u8,
    pub deploy_limit: u32,
    pub allowed_rows: u8,
    pub min_cost: u32,
    pub max_cost: u32,
    pub charagroup: Option<CharaGroupEntry>,
    pub fixed_lineups: HashMap<u8, CertificationPreset>,
}

impl Stage {
    pub fn cost_type(&self) -> CostType {
        CostType::of(&self.category, self.declared_cost_type)
    }

    pub fn resolved_cost(&self) -> ResolvedCost {
        resolve_energy(self.cost_type(), self.cost)
    }

    pub fn crown_magnification(&self, crowns: u8) -> Option<u32> {
        match crowns {
            1 => self.crown_1_mag,
            2 => self.crown_2_mag,
            3 => self.crown_3_mag,
            4 => self.crown_4_mag,
            _ => None,
        }
    }

    pub fn empire_chapter(&self) -> Option<u32> {
        (self.category == Category::EmpireOfCats && self.map_id < EMPIRE_CHAPTERS).then_some(self.map_id)
    }

    pub fn spawn_scale(&self, spawn: &BattlegroundEntry, crowns: u8) -> SpawnScale {
        self.empire_chapter().map_or_else(
            || SpawnScale { hitpoints: spawn.magnification, attack: spawn.atk_magnification, crown: self.crown_magnification(crowns).unwrap_or(WHOLE) },
            |chapter| {
                let percent = match chapter {
                    0 => 100,
                    1 => 150,
                    _ => 400,
                };

                SpawnScale { hitpoints: percent, attack: percent, crown: WHOLE }
            },
        )
    }

    pub fn base_hitpoints(&self, crowns: u8) -> u32 {
        if let Some(chapter) = self.empire_chapter() {
            return self.base_hp.wrapping_mul(chapter + 1);
        }

        if self.anim_base_id == 0 {
            return self.base_hp;
        }

        (u64::from(self.base_hp) * u64::from(self.crown_magnification(crowns).unwrap_or(WHOLE)) / u64::from(WHOLE)) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(category: Category, map_id: u32) -> Stage {
        Stage { category, map_id, base_hp: 500, crown_2_mag: Some(150), ..Stage::default() }
    }

    // The three Empire of Cats chapters share one set of stage files, so the game scales them itself.
    // Whatever the file or the crown says is ignored there, and the enemy base grows with the chapter.
    #[test]
    fn an_empire_chapter_sets_its_own_scale() {
        let spawn = BattlegroundEntry { magnification: 700, atk_magnification: 900, ..BattlegroundEntry::default() };
        let even = |percent: u32| SpawnScale { hitpoints: percent, attack: percent, crown: 100 };

        assert_eq!(chapter(Category::EmpireOfCats, 0).spawn_scale(&spawn, 2), even(100));
        assert_eq!(chapter(Category::EmpireOfCats, 1).spawn_scale(&spawn, 2), even(150));
        assert_eq!(chapter(Category::EmpireOfCats, 2).spawn_scale(&spawn, 2), even(400));
        assert_eq!([0, 1, 2].map(|map| chapter(Category::EmpireOfCats, map).base_hitpoints(2)), [500, 1000, 1500]);
    }

    // An outbreak of the same chapter, and every other map, reads the file and the crown as before.
    #[test]
    fn every_other_map_keeps_the_file_and_the_crown() {
        let spawn = BattlegroundEntry { magnification: 700, atk_magnification: 900, ..BattlegroundEntry::default() };
        let filed = SpawnScale { hitpoints: 700, attack: 900, crown: 150 };

        assert_eq!(chapter(Category::ZombieOutbreaks, 2).spawn_scale(&spawn, 2), filed);
        assert_eq!(chapter(Category::IntoTheFuture, 4).spawn_scale(&spawn, 2), filed);
        assert_eq!(chapter(Category::StoriesOfLegend, 1).spawn_scale(&spawn, 2), filed);
        assert_eq!(chapter(Category::ZombieOutbreaks, 2).base_hitpoints(2), 500);
        assert_eq!(Stage { anim_base_id: 7, ..chapter(Category::StoriesOfLegend, 1) }.base_hitpoints(2), 750);
    }
}
