use codex::cat::unit::NyancomboData;

use crate::domains::cat::combo;

use super::FileDelta;

fn shown(line: Option<&String>) -> bool {
    line.and_then(|line| NyancomboData::parse(line, None).ok())
        .and_then(|rows| rows.into_iter().next())
        .is_some_and(|row| combo::shown(&row))
}

pub fn read(delta: &FileDelta) -> Vec<usize> {
    let mut fresh: Vec<usize> = delta
        .rows
        .iter()
        .filter(|row| shown(row.after.as_ref()) && !shown(row.before.as_ref()))
        .filter_map(|row| row.key.trim().parse().ok())
        .collect();

    fresh.sort_unstable();
    fresh
}

#[cfg(test)]
mod tests {
    use super::super::{RowDelta, Status};
    use super::*;

    const LIVE: &str = "40,2,-1,13,0,12,0,-1,-1,-1,-1,-1,-1,6,0,-1";
    const SWAPPED: &str = "40,2,-1,13,0,14,0,-1,-1,-1,-1,-1,-1,6,0,-1";
    const SHELVED: &str = "40,-1,-1,13,0,12,0,-1,-1,-1,-1,-1,-1,6,0,-1";
    const HOLLOW: &str = "41,2,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6,0,-1";

    fn row(key: &str, before: Option<&str>, after: Option<&str>) -> RowDelta {
        RowDelta { key: key.to_string(), before: before.map(str::to_owned), after: after.map(str::to_owned) }
    }

    fn delta(rows: Vec<RowDelta>) -> FileDelta {
        FileDelta {
            file: "NyancomboData.csv".to_string(),
            from: "en".to_string(),
            region: "en".to_string(),
            status: Status::Changed,
            rows_before: 3,
            rows_after: 5,
            rows,
        }
    }

    #[test]
    fn a_combo_is_new_when_it_starts_being_offered() {
        let fresh = read(&delta(vec![
            row("9", None, Some(LIVE)),
            row("4", Some(SHELVED), Some(LIVE)),
            row("5", Some(LIVE), Some(SWAPPED)),
            row("6", None, Some(SHELVED)),
            row("7", None, Some(HOLLOW)),
            row("8", Some(LIVE), None),
        ]));

        // an added line and one that was switched on, nothing else
        assert_eq!(fresh, vec![4, 9]);
    }
}
