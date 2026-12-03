use std::collections::BTreeSet;

use resand::xmltree::XMLTree;

use super::patch::{self, Edit};
use super::record;

const RECORD: &str = "hagane.files";
const LINE: u8 = b'\n';
const RETURN: u8 = b'\r';

pub(crate) struct Recorded {
    pub(crate) previous: Vec<String>,
    pub(crate) changed: bool,
}

pub(crate) fn record(tree: &mut XMLTree, placed: &BTreeSet<&str>) -> Result<Recorded, String> {
    let held = record::take(tree, RECORD);
    let previous = held.as_deref().unwrap_or_default().split_whitespace().map(named).collect();

    if !placed.is_empty() {
        record::put(tree, RECORD, &placed.iter().map(|name| patch::escape(name)).collect::<Vec<_>>().join(" "))?;
    }

    Ok(Recorded { previous, changed: held.is_some() || !placed.is_empty() })
}

fn named(token: &str) -> String {
    patch::unescape(token).ok().and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_else(|| token.to_string())
}

pub(crate) fn edit(bytes: &[u8], edit: &Edit) -> Result<Vec<u8>, String> {
    let key = String::from_utf8_lossy(&edit.key);
    let mut output = Vec::with_capacity(bytes.len() + edit.value.len());
    let mut done = false;

    for line in bytes.split_inclusive(|byte| *byte == LINE) {
        let body = line.strip_suffix(&[LINE]).unwrap_or(line);
        let body = body.strip_suffix(&[RETURN]).unwrap_or(body);
        let mut fields: Vec<&[u8]> = body.split(|byte| *byte == edit.separator).collect();

        if done || fields.first() != Some(&edit.key.as_slice()) {
            output.extend_from_slice(line);
            continue;
        }

        let Some(cell) = fields.get_mut(edit.column) else {
            return Err(format!("{}'s row {key} has no column {}", edit.file, edit.column));
        };

        *cell = edit.value.as_slice();
        output.extend_from_slice(&fields.join(&edit.separator));
        output.extend_from_slice(&line[body.len()..]);
        done = true;
    }

    if !done {
        return Err(format!("{} has no row {key}", edit.file));
    }

    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(key: &str, column: usize, value: &str, separator: u8) -> Edit {
        Edit { file: "table".to_string(), key: key.as_bytes().to_vec(), column, value: value.as_bytes().to_vec(), separator }
    }

    #[test]
    fn only_the_one_cell_changes() {
        let table = b"ID\tA\tB\r\n0\t1\t2\t\r\n3\t4\t5\r\n3\t6\t7";

        assert_eq!(edit(table, &change("3", 2, "99", b'\t')), Ok(b"ID\tA\tB\r\n0\t1\t2\t\r\n3\t4\t99\r\n3\t6\t7".to_vec()));
        // A trailing separator is an empty last field, and it stays.
        assert_eq!(edit(table, &change("0", 3, "x", b'\t')), Ok(b"ID\tA\tB\r\n0\t1\t2\tx\r\n3\t4\t5\r\n3\t6\t7".to_vec()));
        assert_eq!(edit(b"1,2\n4,5", &change("4", 0, "8", b',')), Ok(b"1,2\n8,5".to_vec()));
    }

    #[test]
    fn a_missing_row_or_column_is_refused() {
        assert!(edit(b"0\t1\n", &change("2", 1, "x", b'\t')).is_err());
        assert!(edit(b"0\t1\n", &change("0", 2, "x", b'\t')).is_err());
        assert!(edit(b"0,1\n", &change("0", 1, "x", b'\t')).is_err());
    }
}
