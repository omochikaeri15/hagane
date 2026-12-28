use crate::Vault;
use crate::domains::cat::scanner::{self as cat_scanner, CatEntry};
use crate::domains::enemy::scanner::{self as enemy_scanner, EnemyEntry};

pub(crate) fn id_width(highest: Option<u32>) -> usize {
    highest.and_then(u32::checked_ilog10).map_or(1, |log| log as usize + 1)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdWidths {
    pub cats: usize,
    pub enemies: usize,
}

impl IdWidths {
    pub fn of(vault: &Vault) -> Self {
        Self { cats: cat_scanner::vault_width(vault), enemies: enemy_scanner::vault_width(vault) }
    }

    pub fn of_rosters(cats: &[CatEntry], enemies: &[EnemyEntry]) -> Self {
        Self { cats: cat_scanner::roster_width(cats), enemies: enemy_scanner::roster_width(enemies) }
    }
}
