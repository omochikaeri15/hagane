use std::path::PathBuf;

use codex::common::{padded_id, parse_id};

use crate::{Source, Vfs};

pub const UNIT_BUY: &str = "unitbuy.csv";
pub const UNIT_LEVEL: &str = "unitlevel.csv";
pub const SKILL_ACQUISITION: &str = "SkillAcquisition.csv";
pub const SKILL_LEVEL: &str = "SkillLevel.csv";
pub const SKILL_DESCRIPTIONS: &str = "SkillDescriptions.csv";
pub(crate) const UNIT_EVOLVE: &str = "unitevolve.csv";
pub const NYANCOMBO_DATA: &str = "NyancomboData.csv";
pub const NYANCOMBO_NAME: &str = "Nyancombo.csv";
pub(crate) const NYANCOMBO_EFFECT: &str = "Nyancombo1.csv";
pub(crate) const NYANCOMBO_BAND: &str = "Nyancombo2.csv";
pub(crate) const NYANCOMBO_FILTER: &str = "NyancomboFilter.tsv";
pub(crate) const NYANCOMBO_PARAM: &str = "NyancomboParam.tsv";
pub(crate) const EQUIPMENT_LIST: &str = "equipmentlist.json";
pub(crate) const EQUIPMENT_SLOT: &str = "equipmentslot.csv";
pub(crate) const EQUIPMENT_ATTRIBUTE: &str = "equipment_attribute.csv";
pub(crate) const EMPTY_ICON: &str = "uni.png";

#[derive(Copy, Clone, PartialEq)]
pub(crate) enum AssetType {
    Icon,
    Banner,
}

impl AssetType {
    pub(crate) fn prefix(self) -> &'static str {
        match self {
            AssetType::Icon => "uni",
            AssetType::Banner => "udi",
        }
    }
}

#[derive(Copy, Clone, PartialEq)]
pub enum AnimType {
    Mamodel,
    Imgcut,
    Png,
}

impl AnimType {
    pub fn ext(&self) -> &str {
        match self {
            AnimType::Mamodel => "mamodel",
            AnimType::Imgcut => "imgcut",
            AnimType::Png => "png",
        }
    }
}

pub const FORM_COUNT: usize = 4;

pub(crate) fn portrait(vfs: &Vfs, icon: Option<&PathBuf>) -> Option<Source> {
    icon.map(|path| vfs.source(path)).or_else(|| vfs.find(EMPTY_ICON).map(|path| vfs.source(&path)))
}

pub fn form_name(form: usize) -> &'static str {
    match form {
        0 => "Normal",
        1 => "Evolved",
        2 => "True",
        _ => "Ultra",
    }
}

pub fn form_letter(form: usize) -> char {
    match form {
        0 => 'f',
        1 => 'c',
        2 => 's',
        _ => 'u',
    }
}

pub fn anim_base_filename(id: u32, form: usize, egg_ids: (i32, i32)) -> String {
    let (egg_norm, egg_evol) = egg_ids;
    let form_char = match form { 0 => "f", 1 => "c", 2 => "s", _ => "u" };

    if form == 0 && egg_norm != -1 {
        format!("{}_m", padded_id(egg_norm))
    } else if form == 1 && egg_evol != -1 {
        format!("{}_m", padded_id(egg_evol))
    } else {
        format!("{}_{}", padded_id(id), form_char)
    }
}

pub(crate) fn image_stem(asset_type: AssetType, id: u32, form: usize, egg_ids: (i32, i32)) -> String {
    let (egg_norm, egg_evol) = egg_ids;
    let prefix = asset_type.prefix();
    let form_char = match form { 0 => "f", 1 => "c", 2 => "s", _ => "u" };

    if form == 0 && egg_norm != -1 {
        return format!("{}{}_m00", prefix, padded_id(egg_norm));
    }
    if form == 1 && egg_evol != -1 {
        return format!("{}{}_m01", prefix, padded_id(egg_evol));
    }
    match asset_type {
        AssetType::Icon => format!("{}{}_{}00", prefix, padded_id(id), form_char),
        AssetType::Banner => format!("{}{}_{}", prefix, padded_id(id), form_char),
    }
}

pub fn anim_file(id: u32, form: usize, egg_ids: (i32, i32), file_type: AnimType) -> String {
    format!("{}.{}", anim_base_filename(id, form, egg_ids), file_type.ext())
}

pub fn maanim_file(id: u32, form: usize, egg_ids: (i32, i32), index: usize) -> String {
    format!("{}{:02}.maanim", anim_base_filename(id, form, egg_ids), index)
}

pub fn banner_file(id: u32, form: usize, egg_ids: (i32, i32)) -> String {
    format!("{}.png", image_stem(AssetType::Banner, id, form, egg_ids))
}

pub fn icon_file(id: u32, form: usize, egg_ids: (i32, i32)) -> String {
    format!("{}.png", image_stem(AssetType::Icon, id, form, egg_ids))
}

pub fn gacha_file(id: u32, egg_ids: (i32, i32)) -> String {
    match egg_ids.0 {
        -1 => format!("gatyachara_{}_f.png", padded_id(id)),
        egg => format!("gatyachara_{}_m.png", padded_id(egg)),
    }
}

pub fn banner_base(id: u32) -> String {
    format!("{}{}", AssetType::Banner.prefix(), padded_id(id))
}

pub fn explanation_file(id: u32) -> String {
    format!("Unit_Explanation{}.csv", id + 1)
}

pub fn stats_file(id: u32) -> String {
    format!("unit{}.csv", padded_id(id + 1))
}

pub fn stats_id(filename: &str) -> Option<u32> {
    parse_id(filename.strip_prefix("unit")?.strip_suffix(".csv")?)?.checked_sub(1)
}

pub fn explanation_id(filename: &str) -> Option<u32> {
    let body = filename.strip_prefix("Unit_Explanation")?.strip_suffix(".csv")?;
    let digits = body.split_once('_').map_or(body, |(digits, _)| digits);

    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    digits.parse::<u32>().ok()?.checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_file_and_stats_id_are_inverses() {
        for id in 0..1200u32 {
            assert_eq!(stats_id(&stats_file(id)), Some(id), "round trip for cat {id}");
        }
    }

    #[test]
    fn explanation_id_reads_the_base_and_regional_names() {
        for id in 0..900u32 {
            assert_eq!(explanation_id(&explanation_file(id)), Some(id), "round trip for cat {id}");
        }

        // The regional copies carry a language suffix after the number.
        assert_eq!(explanation_id("Unit_Explanation45_en.csv"), Some(44));
        assert_eq!(explanation_id("Unit_Explanation45_ja.csv"), Some(44));

        for name in ["Unit_Explanation.csv", "Unit_Explanation0.csv", "Unit_Explanation_en.csv", "Unit_Explanation1.tsv", "unitbuy.csv"] {
            assert_eq!(explanation_id(name), None, "{name} is not a per-unit explanation file");
        }
    }

    #[test]
    fn stats_id_rejects_the_roster_wide_tables() {
        for name in [UNIT_BUY, UNIT_LEVEL, UNIT_EVOLVE, "unitexp.csv", "unitlimit.csv", "unit000.csv", "unit0001.csv", "unit44.csv", "uni044.png"] {
            assert_eq!(stats_id(name), None, "{name} is not a per-unit stats file");
        }
    }
}
