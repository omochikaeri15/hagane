use std::hash::{Hash, Hasher};

use rustc_hash::FxHasher;

const COMMENT: &str = "//";

pub(super) const WHOLE: u32 = 1024;

fn code(text: &str) -> u64 {
    let mut hasher = FxHasher::default();

    text.hash(&mut hasher);
    hasher.finish()
}

pub(super) struct Row<'a> {
    pub(super) text: &'a str,
    code: u64,
    pub(super) cells: Vec<&'a str>,
    codes: Vec<u64>,
    pub(super) closed: bool,
    pub(super) rest: &'a str,
}

fn padding(current: char, separator: Option<char>) -> bool {
    matches!(current, ' ' | '\t') && Some(current) != separator
}

fn prose(line: &str) -> bool {
    line.chars().any(|current| !matches!(current, '0'..='9' | ',' | '-' | '.') && !current.is_whitespace())
}

pub(super) fn tabular(text: &str) -> bool {
    let lines: Vec<&str> = text
        .lines()
        .map(|line| line.find(COMMENT).map_or(line, |at| &line[..at]).trim())
        .filter(|line| !line.is_empty())
        .collect();

    let split: Vec<&str> = lines.iter().copied().filter(|line| line.contains(',')).collect();

    split.len() * 2 >= lines.len() || !split.iter().any(|line| prose(line))
}

impl<'a> Row<'a> {
    pub(super) fn read(text: &'a str, separator: Option<char>) -> Self {
        let body = text
            .find(COMMENT)
            .map_or(text, |at| text[..at].trim_end_matches(|current: char| padding(current, separator)));
        let ended = separator.and_then(|separator| body.strip_suffix(separator));
        let data = ended.unwrap_or(body);

        let cells: Vec<&str> = match (body.is_empty(), separator) {
            (true, _) => Vec::new(),
            (false, Some(separator)) => data.split(separator).collect(),
            (false, None) => vec![data],
        };

        let codes = cells.iter().map(|cell| code(cell)).collect();

        Self { text, code: code(text), cells, codes, closed: ended.is_some(), rest: &text[body.len()..] }
    }

    pub(super) fn same(&self, other: &Row<'_>) -> bool {
        self.code == other.code && self.text == other.text
    }

    pub(super) fn likeness(&self, other: &Row<'_>) -> u32 {
        if self.same(other) {
            return WHOLE;
        }

        let longest = self.codes.len().max(other.codes.len());

        if longest == 0 {
            return 0;
        }

        let shared = self.codes.iter().zip(&other.codes).filter(|(ours, theirs)| ours == theirs).count();

        (shared * WHOLE as usize / longest) as u32
    }

    pub(super) fn widened(&self, vanilla: &Row<'_>, separator: Option<char>) -> Option<String> {
        if vanilla.cells.len() <= self.cells.len() {
            return None;
        }

        let Some(separator) = separator.filter(|_| !self.cells.is_empty()) else {
            return Some(vanilla.text.to_owned());
        };

        let mut widened = String::with_capacity(vanilla.text.len() + self.text.len());

        for (at, cell) in self.cells.iter().chain(&vanilla.cells[self.cells.len()..]).enumerate() {
            if at > 0 {
                widened.push(separator);
            }

            widened.push_str(cell);
        }

        if vanilla.closed {
            widened.push(separator);
        }

        widened.push_str(if self.rest.is_empty() { vanilla.rest } else { self.rest });

        Some(widened)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widened(ours: &str, vanilla: &str, separator: char) -> Option<String> {
        Row::read(ours, Some(separator)).widened(&Row::read(vanilla, Some(separator)), Some(separator))
    }

    // The modded cells stay as they are and only the columns the row never had come over.
    // The row closes the way the game's row does, and keeps its own comment when it has one.
    #[test]
    fn new_columns_land_after_the_modded_cells() {
        assert_eq!(widened("9,2,3", "1,2,3,4,5", ','), Some("9,2,3,4,5".to_owned()));
        assert_eq!(widened("9,2,3,", "1,2,3,4,5,", ','), Some("9,2,3,4,5,".to_owned()));
        assert_eq!(widened("9,2,3,", "1,2,3,4,5", ','), Some("9,2,3,4,5".to_owned()));
        assert_eq!(widened("9,2,3,\t//mine", "1,2,3,4,//theirs", ','), Some("9,2,3,4,\t//mine".to_owned()));
        assert_eq!(widened("9,2,3", "1,2,3,4, //theirs", ','), Some("9,2,3,4, //theirs".to_owned()));
        assert_eq!(widened("Dog|Loud|", "Cat|Quiet|Small|", '|'), Some("Dog|Loud|Small|".to_owned()));
        assert_eq!(widened("Dog ", "Cat |Small", '|'), Some("Dog |Small".to_owned()));
    }

    #[test]
    fn a_row_that_is_wide_enough_is_left_alone() {
        assert_eq!(widened("9,2,3", "1,2,3", ','), None);
        assert_eq!(widened("9,2,3,4", "1,2,3", ','), None);
        assert_eq!(widened("9,2,3", "1,2,3,", ','), None);
        assert_eq!(widened("Dog|a, b, c|", "Cat|x|", '|'), None);
    }

    #[test]
    fn a_row_with_no_cells_takes_the_whole_vanilla_row() {
        assert_eq!(widened("", "1,2,3,", ','), Some("1,2,3,".to_owned()));
        assert_eq!(widened("//later", "1,2,3,", ','), Some("1,2,3,".to_owned()));
    }

    // A list of names with the odd comma in one of them is one column, so a renamed entry
    // must never be handed the second half of the game's name.
    #[test]
    fn a_comma_inside_a_name_is_not_a_column() {
        assert!(!tabular("Cat Army\nBig Spender\nRich, Richer\nRed Strike\n"));
        assert!(tabular("12\n1,0,3\n7\n-1\n4\n"));
        assert!(tabular("bg000.png,3,1\nbg001.png,3,2\n"));

        let renamed = Row::read("Poor", None);

        assert_eq!(renamed.widened(&Row::read("Rich, Richer", None), None), None);
    }
}
