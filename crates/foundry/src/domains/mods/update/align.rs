use super::row::{Row, WHOLE};

const CELL_LIMIT: usize = 1 << 24;

const PAIRED: u8 = 0;
const OURS: u8 = 1;
const THEIRS: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Both(usize, usize),
    Ours(usize),
    Theirs(usize),
}

pub(super) fn align(ours: &[Row<'_>], theirs: &[Row<'_>]) -> Vec<Step> {
    let head = ours.iter().zip(theirs).take_while(|(mine, vanilla)| mine.same(vanilla)).count();
    let tail = ours[head..].iter().rev().zip(theirs[head..].iter().rev()).take_while(|(mine, vanilla)| mine.same(vanilla)).count();

    let inner_ours = &ours[head..ours.len() - tail];
    let inner_theirs = &theirs[head..theirs.len() - tail];

    let mut steps = Vec::with_capacity(ours.len().max(theirs.len()));

    steps.extend((0..head).map(|at| Step::Both(at, at)));

    let middle = match inner_ours.len().saturating_mul(inner_theirs.len()) <= CELL_LIMIT {
        true => weighed(inner_ours, inner_theirs),
        false => ranked(inner_ours.len(), inner_theirs.len()),
    };

    steps.extend(middle.into_iter().map(|step| match step {
        Step::Both(mine, vanilla) => Step::Both(mine + head, vanilla + head),
        Step::Ours(mine) => Step::Ours(mine + head),
        Step::Theirs(vanilla) => Step::Theirs(vanilla + head),
    }));

    steps.extend((0..tail).map(|at| Step::Both(ours.len() - tail + at, theirs.len() - tail + at)));
    steps
}

fn ranked(ours: usize, theirs: usize) -> Vec<Step> {
    let shared = ours.min(theirs);

    (0..shared)
        .map(|at| Step::Both(at, at))
        .chain((shared..ours).map(Step::Ours))
        .chain((shared..theirs).map(Step::Theirs))
        .collect()
}

fn weighed(ours: &[Row<'_>], theirs: &[Row<'_>]) -> Vec<Step> {
    if ours.is_empty() || theirs.is_empty() {
        return ranked(ours.len(), theirs.len());
    }

    let width = theirs.len() + 1;
    let mut moves = vec![PAIRED; (ours.len() + 1) * width];
    let mut above = vec![0u64; width];
    let mut current = vec![0u64; width];

    moves[1..width].fill(THEIRS);

    for (mine, row) in ours.iter().enumerate() {
        let line = (mine + 1) * width;

        moves[line] = OURS;
        current[0] = 0;

        for (vanilla, other) in theirs.iter().enumerate() {
            let paired = above[vanilla] + u64::from(WHOLE + row.likeness(other));
            let dropped = above[vanilla + 1];
            let added = current[vanilla];

            let (best, taken) = if paired >= dropped && paired >= added {
                (paired, PAIRED)
            } else if added >= dropped {
                (added, THEIRS)
            } else {
                (dropped, OURS)
            };

            current[vanilla + 1] = best;
            moves[line + vanilla + 1] = taken;
        }

        std::mem::swap(&mut above, &mut current);
    }

    let mut steps = Vec::with_capacity(ours.len().max(theirs.len()));
    let (mut mine, mut vanilla) = (ours.len(), theirs.len());

    while mine > 0 || vanilla > 0 {
        match moves[mine * width + vanilla] {
            PAIRED => {
                mine -= 1;
                vanilla -= 1;
                steps.push(Step::Both(mine, vanilla));
            }
            OURS => {
                mine -= 1;
                steps.push(Step::Ours(mine));
            }
            _ => {
                vanilla -= 1;
                steps.push(Step::Theirs(vanilla));
            }
        }
    }

    steps.reverse();
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(ours: &[&str], theirs: &[&str]) -> Vec<Step> {
        let read = |lines: &[&str]| -> Vec<Row<'static>> {
            lines.iter().map(|line| Row::read(Box::leak(line.to_string().into_boxed_str()), Some(','))).collect()
        };

        align(&read(ours), &read(theirs))
    }

    // A table read by row number: the modded row still stands for the row the game has there,
    // however little of it is left, and what the game added comes after.
    #[test]
    fn a_rewritten_row_keeps_its_place() {
        let found = steps(&["1,1,1", "9,8,7", "3,3,3"], &["1,1,1", "2,2,2", "3,3,3", "4,4,4"]);

        assert_eq!(found, [Step::Both(0, 0), Step::Both(1, 1), Step::Both(2, 2), Step::Theirs(3)]);
    }

    // A table read by key: a row the game put in the middle is found as new, and the edited
    // row under it stays with its own vanilla row instead of sliding onto the new one.
    #[test]
    fn a_row_added_in_the_middle_is_seen_as_new() {
        let found = steps(&["10,a,b,c", "30,x,y,MOD", "40,p,q,r"], &["10,a,b,c", "20,n,e,w", "30,x,y,z", "40,p,q,r"]);

        assert_eq!(found, [Step::Both(0, 0), Step::Theirs(1), Step::Both(1, 2), Step::Both(2, 3)]);
    }

    #[test]
    fn a_new_column_on_every_row_pairs_row_for_row() {
        let found = steps(&["1,1", "2,2", "3,3"], &["1,1,0", "2,2,0", "3,3,0"]);

        assert_eq!(found, [Step::Both(0, 0), Step::Both(1, 1), Step::Both(2, 2)]);
    }

    // Filler rows that all read the same must not pull a modded row off its own line.
    #[test]
    fn identical_filler_rows_do_not_shift_a_modded_one() {
        let found = steps(&["5,5,5", "0,0,0"], &["0,0,0", "0,0,0"]);

        assert_eq!(found, [Step::Both(0, 0), Step::Both(1, 1)]);
    }

    #[test]
    fn rows_the_game_no_longer_has_are_left_over() {
        let found = steps(&["1,1", "2,2", "7,7"], &["1,1", "2,2"]);

        assert_eq!(found, [Step::Both(0, 0), Step::Both(1, 1), Step::Ours(2)]);
    }
}
