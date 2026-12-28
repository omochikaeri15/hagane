use std::collections::HashMap;
use std::sync::Arc;

use codex::combat::Entity;
use codex::enemy::{t_unit, EnemyName, EnemyPictureBook};
use serde::{Deserialize, Serialize};

use crate::domains::enemy::files::{NAMES as ENEMY_NAME, PICTURE_BOOK as ENEMY_PICTURE_BOOK, STATS as ENEMY_STATS};
use crate::domains::enemy::scanner::EnemyEntry;
use crate::domains::enemy::twins::Twins;
use crate::Vfs;

use super::Slot;


#[derive(Default, Serialize, Deserialize)]
pub struct EnemyStore {
    stats: Slot<Vec<Entity>>,
    names: Slot<Vec<String>>,
    descriptions: Slot<Vec<Vec<String>>>,
    #[serde(skip)]
    twins: Slot<Twins>,
}

impl Clone for EnemyStore {
    fn clone(&self) -> Self {
        Self {
            stats: super::snapshot(&self.stats),
            names: super::snapshot(&self.names),
            descriptions: super::snapshot(&self.descriptions),
            twins: super::snapshot(&self.twins),
        }
    }
}

impl EnemyStore {
    pub fn stats(&self, vfs: &Vfs) -> Arc<Vec<Entity>> {
        super::cached(&self.stats, || {
            super::parsed(vfs, ENEMY_STATS, |bytes| t_unit::parse(bytes, None)).unwrap_or_default()
        })
    }

    pub fn names(&self, vfs: &Vfs) -> Arc<Vec<String>> {
        super::cached(&self.names, || {
            let mut merged: Vec<String> = Vec::new();

            for bytes in super::layered(vfs, ENEMY_NAME) {
                let Ok(parsed) = EnemyName::parse(bytes) else {
                    continue;
                };

                for (index, enemy) in parsed.into_iter().enumerate() {
                    if index >= merged.len() {
                        merged.push(enemy.name.unwrap_or_default());
                        continue;
                    }

                    if merged[index].is_empty()
                        && let Some(name) = enemy.name
                    {
                        merged[index] = name;
                    }
                }
            }

            merged
        })
    }

    pub fn descriptions(&self, vfs: &Vfs) -> Arc<Vec<Vec<String>>> {
        super::cached(&self.descriptions, || {
            let mut merged: Vec<Vec<String>> = Vec::new();

            for (name, bytes) in super::named(vfs, ENEMY_PICTURE_BOOK) {
                let separator = crate::common::game::region::text_separator(&name);

                let Ok(parsed) = EnemyPictureBook::parse(bytes, Some(separator)) else {
                    continue;
                };

                for (index, enemy) in parsed.into_iter().enumerate() {
                    if index >= merged.len() {
                        merged.push(enemy.description.unwrap_or_default());
                        continue;
                    }

                    if merged[index].is_empty()
                        && let Some(description) = enemy.description
                    {
                        merged[index] = description;
                    }
                }
            }

            merged
        })
    }

    pub fn twins(&self, vfs: &Vfs, enemies: &HashMap<u32, EnemyEntry>) -> Arc<Twins> {
        if let Ok(current) = self.twins.read()
            && let Some(held) = current.as_ref().filter(|held| held.covers(enemies))
        {
            return Arc::clone(held);
        }

        let found = Arc::new(Twins::find(enemies, vfs));

        if let Ok(mut current) = self.twins.write() {
            *current = Some(Arc::clone(&found));
        }

        found
    }

    pub(super) fn evict(&self, filename: &str) -> bool {
        if self.twins.read().is_ok_and(|current| current.as_ref().is_some_and(|held| held.reads(filename))) {
            super::reset(&self.twins);
        }

        match filename {
            ENEMY_STATS => super::reset(&self.stats),
            ENEMY_NAME => super::reset(&self.names),
            ENEMY_PICTURE_BOOK => super::reset(&self.descriptions),
            _ => return false,
        }

        true
    }

    pub(super) fn clear(&self) {
        super::reset(&self.stats);
        super::reset(&self.names);
        super::reset(&self.descriptions);
        super::reset(&self.twins);
    }
}
