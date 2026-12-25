use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::common::file::scrub;

const WAR_FUNDS_CONTENTS: u8 = 1;
const EXPENSES_CONTENTS: u8 = 2;
const FUND_LIMIT: i32 = 9_999_999;
const FEVER_RULE: u8 = 12;
const SQUAD_RECAST: i32 = 50;

pub const RARITY_COUNT: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpecialRulesMapError {
    InvalidJson,
}

impl fmt::Display for SpecialRulesMapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The provided byte slice could not be parsed as valid JSON.")
    }
}

impl std::error::Error for SpecialRulesMapError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleType {
    TrustFund(Vec<u32>),
    CooldownEquality(Vec<u32>),
    LineupLimit(Vec<u32>),
    RarityLimit(Vec<u32>),
    CheapLabor(Vec<u32>),
    CatCost(Vec<u32>),
    CatProduction(Vec<u32>),
    TotalDeployLimit(Vec<u32>),
    MoreThanOne(Vec<u32>),
    MegaCatCannon(Vec<u32>),
    UniformMotion(Vec<u32>),
    CompoundingCost(Vec<u32>),
    Fever(Vec<u32>),
    Unknown(u8, Vec<u32>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    Unchanged,
    Fixed(u32),
    Scaled(u32),
}

impl Pace {
    fn of(mode: u32, value: u32) -> Self {
        match mode {
            1 => Self::Fixed(value),
            2 => Self::Scaled(value),
            _ => Self::Unchanged,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Growth {
    OfCost,
    OfLast,
    Held,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleEffect {
    TrustFund,
    Cooldown(u32),
    LineupCaps([u32; RARITY_COUNT]),
    DeployCaps([u32; RARITY_COUNT]),
    FlatCost(u32),
    CostPercent([u32; RARITY_COUNT]),
    CooldownPercent([u32; RARITY_COUNT]),
    TotalDeploys(u32),
    ExtraDeploys { rarity_mask: u32, extra: u32, gap: u32 },
    CannonPercent(u32),
    Speed { cats: Pace, enemies: Pace },
    CompoundingCost { growth: Growth, percent: u32, cap: u32 },
    Fever { points: u32, length: u32, rule: Box<RuleType> },
    Unread,
}

impl RuleType {
    pub fn from_parts(id: u8, params: Vec<u32>) -> Self {
        match id {
            0 => Self::TrustFund(params),
            1 => Self::CooldownEquality(params),
            2 => Self::LineupLimit(params),
            3 => Self::RarityLimit(params),
            4 => Self::CheapLabor(params),
            5 => Self::CatCost(params),
            6 => Self::CatProduction(params),
            7 => Self::TotalDeployLimit(params),
            8 => Self::MoreThanOne(params),
            9 => Self::MegaCatCannon(params),
            10 => Self::UniformMotion(params),
            11 => Self::CompoundingCost(params),
            FEVER_RULE => Self::Fever(params),
            _ => Self::Unknown(id, params),
        }
    }

    pub fn effect(&self) -> RuleEffect {
        let leading = |params: &[u32], effect: fn(u32) -> RuleEffect| params.first().map_or(RuleEffect::Unread, |value| effect(*value));
        let by_rarity = |params: &[u32], effect: fn([u32; RARITY_COUNT]) -> RuleEffect| <[u32; RARITY_COUNT]>::try_from(params).map_or(RuleEffect::Unread, effect);

        match self {
            Self::TrustFund(_) => RuleEffect::TrustFund,
            Self::CooldownEquality(params) => leading(params, RuleEffect::Cooldown),
            Self::LineupLimit(params) => by_rarity(params, RuleEffect::LineupCaps),
            Self::RarityLimit(params) => by_rarity(params, RuleEffect::DeployCaps),
            Self::CheapLabor(params) => leading(params, RuleEffect::FlatCost),
            Self::CatCost(params) => by_rarity(params, RuleEffect::CostPercent),
            Self::CatProduction(params) => by_rarity(params, RuleEffect::CooldownPercent),
            Self::TotalDeployLimit(params) => leading(params, RuleEffect::TotalDeploys),
            Self::MoreThanOne(params) => match params.as_slice() {
                [rarity_mask, extra, gap, ..] => RuleEffect::ExtraDeploys { rarity_mask: *rarity_mask, extra: *extra, gap: *gap },
                _ => RuleEffect::Unread,
            },
            Self::MegaCatCannon(params) => leading(params, RuleEffect::CannonPercent),
            Self::UniformMotion(params) => match params.as_slice() {
                [cat_mode, cat_value, enemy_mode, enemy_value, ..] => RuleEffect::Speed { cats: Pace::of(*cat_mode, *cat_value), enemies: Pace::of(*enemy_mode, *enemy_value) },
                _ => RuleEffect::Unread,
            },
            Self::CompoundingCost(params) => match params.as_slice() {
                [0, percent, cap, ..] => RuleEffect::CompoundingCost { growth: Growth::OfCost, percent: *percent, cap: *cap },
                [1, percent, cap, ..] => RuleEffect::CompoundingCost { growth: Growth::OfLast, percent: *percent, cap: *cap },
                [_, percent, cap, ..] => RuleEffect::CompoundingCost { growth: Growth::Held, percent: *percent, cap: *cap },
                _ => RuleEffect::Unread,
            },
            Self::Fever(params) => match params.as_slice() {
                [0, points, length, rule, held @ ..] if !held.is_empty() => u8::try_from(*rule).map_or(RuleEffect::Unread, |rule| RuleEffect::Fever { points: *points, length: *length, rule: Box::new(Self::from_parts(rule, held.to_vec())) }),
                _ => RuleEffect::Unread,
            },
            Self::Unknown(..) => RuleEffect::Unread,
        }
    }
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpecialRulesMapEntry {
    pub contents_type: u8,
    pub rules: Vec<RuleType>,
    pub name_label: String,
    pub explanation_label: String,
}

impl SpecialRulesMapEntry {
    fn fund(&self) -> Option<&[u32]> {
        self.rules.iter().find_map(|rule| match rule {
            RuleType::TrustFund(params) if !params.is_empty() => Some(params.as_slice()),
            _ => None,
        })
    }

    fn has_trust_fund(&self) -> bool {
        self.fund().is_some()
    }

    pub fn trust_fund(&self, war_funds: i32, expenses: i32) -> Option<i32> {
        let saved = match self.contents_type {
            WAR_FUNDS_CONTENTS => war_funds,
            EXPENSES_CONTENTS => expenses,
            _ => 0,
        };

        self.fund().and_then(|fund| fund.first()).map(|base| (*base as i32).wrapping_add(saved).min(FUND_LIMIT))
    }

    pub fn starting_cooldown(&self, squad_recast: Option<i32>) -> Option<i32> {
        let fund = self.fund()?;
        let cut = match (self.contents_type, fund.get(1)) {
            (EXPENSES_CONTENTS, _) => squad_recast.unwrap_or(SQUAD_RECAST),
            (_, Some(cut)) => *cut as i32,
            (_, None) => 0,
        };

        Some(100i32.wrapping_sub(cut))
    }

    pub fn draws_war_funds(&self) -> bool {
        self.contents_type == WAR_FUNDS_CONTENTS && self.has_trust_fund()
    }

    pub fn draws_expenses(&self) -> bool {
        self.contents_type == EXPENSES_CONTENTS && self.has_trust_fund()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpecialRulesMap {
    pub entries: HashMap<u32, SpecialRulesMapEntry>,
}

impl SpecialRulesMap {
    pub fn parse<B: AsRef<[u8]>>(bytes: B) -> Result<Self, SpecialRulesMapError> {
        let clean = scrub(bytes.as_ref());
        parse_inner(&clean)
    }
}

fn parse_inner(json_str: &str) -> Result<SpecialRulesMap, SpecialRulesMapError> {
    let val: serde_json::Value = serde_json::from_str(json_str)
        .map_err(|_| SpecialRulesMapError::InvalidJson)?;

    let mut entries = HashMap::new();

    let Some(map_obj) = val.get("MapID").and_then(|v| v.as_object()) else {
        return Ok(SpecialRulesMap { entries });
    };

    for (id_str, data) in map_obj {
        let Ok(id) = id_str.parse::<u32>() else { continue; };

        let contents_type = data.get("ContentsType").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
        let name_label = data.get("RuleNameLabel").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let explanation_label = data.get("RuleExplanationLabel").and_then(|v| v.as_str()).unwrap_or("").to_string();

        let mut rules = Vec::new();
        if let Some(rule_obj) = data.get("RuleType").and_then(|v| v.as_object()) {
            for (r_id_str, r_data) in rule_obj {
                let Ok(r_id) = r_id_str.parse::<u8>() else { continue; };

                let params: Vec<u32> = r_data
                    .get("Parameters")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|x| x.as_u64().map(|n| n as u32)).collect())
                    .unwrap_or_default();

                rules.push(RuleType::from_parts(r_id, params));
            }
        }

        entries.insert(id, SpecialRulesMapEntry {
            contents_type,
            rules,
            name_label,
            explanation_label,
        });
    }

    Ok(SpecialRulesMap { entries })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The contents type picks which saved balance a trust fund draws on, and a map without one draws on neither.
    #[test]
    fn a_saved_balance_needs_its_contents_type_and_a_trust_fund() {
        let entry = |contents_type, rules| SpecialRulesMapEntry { contents_type, rules, ..SpecialRulesMapEntry::default() };
        let fund = || vec![RuleType::TrustFund(vec![4500])];

        assert!(entry(1, fund()).draws_war_funds());
        assert!(!entry(0, fund()).draws_war_funds());
        assert!(!entry(2, fund()).draws_war_funds());
        assert!(!entry(1, vec![RuleType::CatProduction(vec![50])]).draws_war_funds());

        assert!(entry(2, fund()).draws_expenses());
        assert!(!entry(1, fund()).draws_expenses());
        assert!(!entry(3, fund()).draws_expenses());
        assert!(!entry(2, vec![RuleType::CatProduction(vec![50])]).draws_expenses());
    }

    // The money a trust fund battle starts with is its own amount plus the one balance its contents type names.
    #[test]
    fn a_trust_fund_adds_only_the_balance_it_draws_on() {
        let entry = |contents_type, rules| SpecialRulesMapEntry { contents_type, rules, ..SpecialRulesMapEntry::default() };
        let fund = || vec![RuleType::TrustFund(vec![4500])];

        assert_eq!(entry(0, fund()).trust_fund(300, 700), Some(4500));
        assert_eq!(entry(1, fund()).trust_fund(300, 700), Some(4800));
        assert_eq!(entry(2, fund()).trust_fund(300, 700), Some(5200));
        assert_eq!(entry(3, vec![RuleType::TrustFund(vec![1_000_000, 75])]).trust_fund(300, 700), Some(1_000_000));
        assert_eq!(entry(2, vec![RuleType::TrustFund(vec![9_999_900])]).trust_fund(0, 999_999), Some(9_999_999), "the wallet stops at its limit");
        assert_eq!(entry(1, vec![RuleType::CatProduction(vec![50])]).trust_fund(300, 700), None);
        assert_eq!(entry(1, vec![RuleType::TrustFund(Vec::new())]).trust_fund(300, 700), None, "a fund with no amount is no fund");
    }

    // A trust fund battle opens with every unit on cooldown, less the cut its map names.
    #[test]
    fn a_trust_fund_starts_units_on_cooldown() {
        let entry = |contents_type, rules| SpecialRulesMapEntry { contents_type, rules, ..SpecialRulesMapEntry::default() };

        assert_eq!(entry(1, vec![RuleType::TrustFund(vec![4500])]).starting_cooldown(Some(75)), Some(100), "no second value means the whole cooldown");
        assert_eq!(entry(3, vec![RuleType::TrustFund(vec![1_000_000, 75])]).starting_cooldown(Some(10)), Some(25));
        assert_eq!(entry(2, vec![RuleType::TrustFund(vec![4500, 10])]).starting_cooldown(Some(75)), Some(25), "an expenses map takes its cut from the param table");
        assert_eq!(entry(2, vec![RuleType::TrustFund(vec![4500])]).starting_cooldown(None), Some(50));
        assert_eq!(entry(2, vec![RuleType::CatProduction(vec![50])]).starting_cooldown(Some(75)), None);
    }

    // Each rule's parameters mean what the battle does with them, and a list the battle would not take reads as nothing.
    #[test]
    fn a_rule_reads_its_parameters_the_way_the_battle_does() {
        assert_eq!(RuleType::from_parts(6, vec![100, 100, 100, 100, 20, 100]).effect(), RuleEffect::CooldownPercent([100, 100, 100, 100, 20, 100]));
        assert_eq!(RuleType::from_parts(6, vec![100, 100]).effect(), RuleEffect::Unread, "a rarity list needs all six rarities");
        assert_eq!(RuleType::from_parts(8, vec![16, 2, 60]).effect(), RuleEffect::ExtraDeploys { rarity_mask: 16, extra: 2, gap: 60 });
        assert_eq!(RuleType::from_parts(10, vec![1, 12, 2, 200]).effect(), RuleEffect::Speed { cats: Pace::Fixed(12), enemies: Pace::Scaled(200) });
        assert_eq!(RuleType::from_parts(11, vec![0, 200, 99_999]).effect(), RuleEffect::CompoundingCost { growth: Growth::OfCost, percent: 200, cap: 99_999 });
        assert_eq!(
            RuleType::from_parts(12, vec![0, 25_000, 600, 6, 0, 0, 0, 0, 0, 0]).effect(),
            RuleEffect::Fever { points: 25_000, length: 600, rule: Box::new(RuleType::CatProduction(vec![0; 6])) },
            "the rule a fever switches on rides behind its own three values",
        );
        assert_eq!(RuleType::from_parts(13, vec![1]).effect(), RuleEffect::Unread);
    }
}
