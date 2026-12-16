const MARK: char = '\u{feff}';
const COMMENT: &str = "//";

pub(super) struct Cells<'a> {
    pub(super) cells: Vec<String>,
    marked: bool,
    closed: bool,
    padding: &'a str,
    comment: &'a str,
    ending: &'a str,
}

impl<'a> Cells<'a> {
    pub(super) fn read(line: &'a str, delimiter: char) -> Self {
        let (row, ending) = line.split_at(line.trim_end_matches(['\r', '\n']).len());
        let (marked, row) = row.strip_prefix(MARK).map_or((false, row), |rest| (true, rest));
        let (body, comment) = row.find(COMMENT).map_or((row, ""), |at| row.split_at(at));
        let (spaced, padding) = body.split_at(body.trim_end_matches([' ', '\t']).len());
        let (data, closed) = spaced.strip_suffix(delimiter).map_or((spaced, false), |data| (data, true));

        let cells = match data.is_empty() {
            true => Vec::new(),
            false => data.split(delimiter).map(str::to_owned).collect(),
        };

        Self { cells, marked, closed, padding, comment, ending }
    }

    pub(super) fn ending(&self) -> &'a str {
        self.ending
    }

    pub(super) fn grow(&mut self, reach: usize, fill: impl Fn(usize) -> String) {
        for index in self.cells.len()..reach {
            self.cells.push(fill(index));
        }
    }

    pub(super) fn put(&mut self, index: usize, value: String) {
        self.grow(index + 1, |_| "0".to_owned());
        self.cells[index] = value;
    }

    pub(super) fn write(&self, delimiter: char) -> String {
        let mut rebuilt = String::new();

        if self.marked {
            rebuilt.push(MARK);
        }

        rebuilt.push_str(&self.cells.join(&delimiter.to_string()));

        if self.closed {
            rebuilt.push(delimiter);
        }

        rebuilt.push_str(self.padding);
        rebuilt.push_str(self.comment);
        rebuilt.push_str(self.ending);
        rebuilt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A row keeps everything around its cells: the mark, the closing comma, the comment and the line break.
    #[test]
    fn a_row_is_rewritten_around_what_it_carried() {
        let mut row = Cells::read("\u{feff}1,2,3,\t//note\r\n", ',');

        row.put(1, "9".to_owned());
        row.put(5, "7".to_owned());

        assert_eq!(row.write(','), "\u{feff}1,9,3,0,0,7,\t//note\r\n");
        assert_eq!(Cells::read("4,5", ',').write(','), "4,5");
        assert_eq!(Cells::read("", ',').cells.len(), 0);
    }
}
