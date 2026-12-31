use std::collections::HashMap;
use std::path::{Path, PathBuf};

use codex::cat::unit::UnitBuy;
use codex::chapter::stage::DropOdds;
use codex::combat::orb;
use tracing::{debug, trace};

use crate::common::text::glyphs::ARROW;
use crate::domains::cat::waiter::unitexplanation;
use crate::systems::combat::NameBook;
use crate::{Vault, Vfs};

use super::files;

pub fn percent(value: f64) -> String {
    let rounded = format!("{value:.2}");

    format!("{}%", rounded.trim_end_matches('0').trim_end_matches('.'))
}

pub fn odds(odds: DropOdds) -> String {
    let first = percent(odds.first);

    if odds.repeat <= 0.0 {
        return first;
    }

    let repeat = percent(odds.repeat);

    if first == repeat { first } else { format!("{first} {ARROW} {repeat}") }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropArt {
    Missing,
    File(PathBuf),
    Orb(u32),
}

impl DropArt {
    pub fn found(path: Option<PathBuf>) -> Self {
        path.map_or(Self::Missing, Self::File)
    }

    pub fn file(&self) -> Option<&Path> {
        match self {
            Self::File(path) => Some(path),
            Self::Missing | Self::Orb(_) => None,
        }
    }
}

pub struct ResolvedDrop {
    pub name: String,
    pub art: DropArt,
    pub amount_display: String,
}

fn resolve_cat_icon(
    vfs: &Vfs,
    unit_id: u32,
    form_index: usize,
    unit_buy_registry: &HashMap<u32, UnitBuy>
) -> Option<PathBuf> {
    let default_egg = (-1, -1);
    let egg_ids = unit_buy_registry.get(&unit_id)
        .map(|buy_data| (buy_data.egg_id_normal, buy_data.egg_id_evolved))
        .unwrap_or(default_egg);

    let form_str = match form_index {
        0 => "f",
        1 => "c",
        2 => "s",
        3 => "u",
        _ => "f",
    };

    trace!(unit_id, form_index, "Attempting to resolve primary cat icon");

    let primary_icon = vfs.find(&files::cat_form_img(unit_id, form_str));

    if primary_icon.is_some() {
        return primary_icon;
    }

    let target_egg = if form_index == 0 { egg_ids.0 } else { egg_ids.1 };

    if target_egg != -1 {
        trace!(unit_id, target_egg, "Falling back to egg icon");
        let fallback_name = format!("uni{}_m00.png", codex::common::padded_id(target_egg));
        return vfs.find(&fallback_name);
    }

    None
}

pub fn resolve_drop(
    vault: &Vault,
    names: &NameBook,
    target_item_id: u32,
    raw_amount: u32,
    drop_chara_registry: &HashMap<u32, u32>,
    unit_buy_registry: &HashMap<u32, UnitBuy>
) -> ResolvedDrop {
    let (vfs, items) = (&vault.vfs, &vault.vds.items);

    if let Some(icon_index) = items.icon_index(vfs, target_item_id) {
        debug!(target_item_id, "Resolving regular item drop");

        return ResolvedDrop {
            name: items.name(vfs, target_item_id).unwrap_or_else(|| target_item_id.to_string()),
            art: DropArt::found(vfs.find(&files::gatya_item_img(icon_index))),
            amount_display: raw_amount.to_string(),
        };
    }

    if let Some(&chara_id) = drop_chara_registry.get(&target_item_id) {
        debug!(chara_id, target_item_id, "Resolving base cat drop");
        let explanation = unitexplanation(vfs, chara_id);

        let mut name = format!("{}-1", chara_id);
        if let Some(first_form) = &explanation.names[0] {
            name = first_form.clone();
        }

        return ResolvedDrop {
            name,
            art: DropArt::found(resolve_cat_icon(vfs, chara_id, 0, unit_buy_registry)),
            amount_display: "-".to_string(),
        };
    }

    if let Some(orb_id) = orb::dropped(target_item_id)
        && let Some(held) = vault.vds.cats.orbs(vfs).get(orb_id as usize)
    {
        debug!(orb_id, target_item_id, "Resolving talent orb drop");

        return ResolvedDrop {
            name: vault.vds.cats.orb_titles(vfs).title(names, held),
            art: DropArt::Orb(orb_id),
            amount_display: raw_amount.to_string(),
        };
    }

    if let Some((&unit_id, _)) = unit_buy_registry.iter().find(|(_, row)| row.true_form_id == target_item_id as i32) {
        debug!(unit_id, target_item_id, "Resolving true form cat drop");
        let explanation = unitexplanation(vfs, unit_id);

        let mut name = format!("{}-3", unit_id);
        if let Some(true_form) = &explanation.names[2] {
            name = true_form.clone();
        }

        return ResolvedDrop {
            name,
            art: DropArt::found(resolve_cat_icon(vfs, unit_id, 2, unit_buy_registry)),
            amount_display: "-".to_string(),
        };
    }

    debug!(target_item_id, "Fallback for unresolved drop");
    ResolvedDrop {
        name: target_item_id.to_string(),
        art: DropArt::Missing,
        amount_display: raw_amount.to_string(),
    }
}
