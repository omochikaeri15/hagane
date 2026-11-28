use std::fmt;

use serde::{Deserialize, Serialize};

use crate::common::{cell_value, file};

const END: i32 = -1;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GatyaDataSetError {
    EmptyFile,
}

impl fmt::Display for GatyaDataSetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyFile => write!(f, "The provided file bytes contained no gacha set rows."),
        }
    }
}

impl std::error::Error for GatyaDataSetError {}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatyaDataSet {
    pub rows: Vec<Vec<i32>>,
}

impl GatyaDataSet {
    pub fn parse<B: AsRef<[u8]>>(bytes: B) -> Result<Self, GatyaDataSetError> {
        parse_inner(bytes.as_ref())
    }

    pub fn sets(&self) -> &[Vec<i32>] {
        let read = self.rows.iter().position(Vec::is_empty).unwrap_or(self.rows.len());

        &self.rows[..read]
    }

    pub fn pool(&self, set: usize) -> impl Iterator<Item = u32> + '_ {
        self.sets()
            .get(set)
            .into_iter()
            .flat_map(|row| row.iter().take_while(|id| **id != END).filter_map(|id| u32::try_from(*id).ok()))
    }
}

fn parse_inner(bytes: &[u8]) -> Result<GatyaDataSet, GatyaDataSetError> {
    let text = file::scrub(bytes);

    let rows: Vec<Vec<i32>> = text
        .lines()
        .map(|line| {
            let kept = file::uncommented(line).trim();

            if kept.is_empty() {
                return Vec::new();
            }

            kept.strip_suffix(',').unwrap_or(kept).split(',').map(cell_value).collect()
        })
        .collect();

    if rows.iter().all(Vec::is_empty) {
        return Err(GatyaDataSetError::EmptyFile);
    }

    Ok(GatyaDataSet { rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pool_stops_at_its_terminator() {
        let set = GatyaDataSet::parse("161,160,64,-1\n-1\n30,31,-1,99").unwrap();

        assert_eq!(set.pool(0).collect::<Vec<_>>(), [161, 160, 64]);
        assert_eq!(set.pool(1).count(), 0);
        assert_eq!(set.pool(2).collect::<Vec<_>>(), [30, 31]);
        assert_eq!(set.rows[2], [30, 31, -1, 99], "cells past the terminator are kept");
    }

    // The game stops reading the table at the first empty row.
    #[test]
    fn sets_end_at_the_first_empty_row() {
        let set = GatyaDataSet::parse("1,-1\n\n2,-1").unwrap();

        assert_eq!(set.sets().len(), 1);
        assert_eq!(set.pool(2).count(), 0);
    }
}
