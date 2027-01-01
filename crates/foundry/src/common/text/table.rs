const TAB: char = '\t';
const SPLIT: &str = " split ";
const JOIN: &str = " / ";

pub fn row<S: AsRef<str>>(label: &str, held: &[S]) -> String {
    let mut line = label.to_owned();

    for cell in held {
        line.push(TAB);
        line.push_str(cell.as_ref());
    }

    line
}

pub fn cells(line: &str) -> Option<Vec<&str>> {
    line.contains(TAB).then(|| line.split(TAB).collect())
}

fn flat(line: &str) -> String {
    match cells(line).as_deref() {
        Some([label, held @ ..]) => format!("{label}{SPLIT}{}", held.join(JOIN)),
        _ => line.to_owned(),
    }
}

pub fn parted(written: String) -> (String, Option<String>) {
    if !written.contains(TAB) {
        return (written, None);
    }

    (written.split('\n').map(flat).collect::<Vec<_>>().join("\n"), Some(written))
}

pub fn peers<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<Vec<&'a str>> {
    let mut columns: Vec<Vec<&str>> = Vec::new();

    for line in texts.into_iter().flat_map(|text| text.split('\n')) {
        let Some(held) = cells(line) else {
            continue;
        };

        if columns.len() < held.len() {
            columns.resize(held.len(), Vec::new());
        }

        for (column, cell) in columns.iter_mut().zip(held) {
            if !column.contains(&cell) {
                column.push(cell);
            }
        }
    }

    columns
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stops {
    widths: Vec<f32>,
    lead: f32,
    gap: f32,
}

impl Stops {
    pub fn over<'a>(texts: impl IntoIterator<Item = &'a str>, lead: f32, gap: f32, mut measure: impl FnMut(&str) -> f32) -> Self {
        let mut widths: Vec<f32> = Vec::new();

        for line in texts.into_iter().flat_map(|text| text.split('\n')) {
            let Some(held) = cells(line) else {
                continue;
            };

            if widths.len() < held.len() {
                widths.resize(held.len(), 0.0);
            }

            for (width, cell) in widths.iter_mut().zip(held) {
                *width = width.max(measure(cell));
            }
        }

        Self { widths, lead, gap }
    }

    pub fn left(&self, column: usize) -> f32 {
        self.widths.iter().take(column).enumerate().map(|(at, width)| width + if at == 0 { self.lead } else { self.gap }).sum()
    }

    pub fn room(&self, column: usize) -> f32 {
        self.left(column + 1) - self.left(column)
    }

    pub fn span(&self, held: usize, last: f32) -> f32 {
        self.left(held.saturating_sub(1)) + last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A table row reads as the old split line wherever nothing lays out columns.
    #[test]
    fn a_row_flattens_to_its_split_line() {
        let written = format!("{}\n{}\nStands at 1 Range", row("Damage", &["116640", "32400"]), row("Range", &["1~411", "200~500"]));
        let (flat, laid) = parted(written.clone());

        assert_eq!(flat, "Damage split 116640 / 32400\nRange split 1~411 / 200~500\nStands at 1 Range");
        assert_eq!(laid, Some(written));
        assert_eq!(parted("Plain line".to_owned()), ("Plain line".to_owned(), None));
    }

    // A column is as wide as its widest cell on any line, so two rows of one card share their stops.
    #[test]
    fn columns_are_shared_by_every_row_handed_in() {
        let multi = format!("{}\n{}", row("Damage", &["116640", "324"]), row("Ability", &["True", "True"]));
        let range = row("Range", &["1~411", "200~500"]);
        let stops = Stops::over([multi.as_str(), range.as_str(), "no table here"], 10.0, 5.0, |cell| cell.len() as f32);

        assert_eq!((stops.left(0), stops.left(1), stops.left(2)), (0.0, 17.0, 28.0));
        assert_eq!(stops.room(1), 11.0);
        assert_eq!(stops.span(3, 3.0), 31.0);
        assert_eq!(peers([multi.as_str(), range.as_str()]), [vec!["Damage", "Ability", "Range"], vec!["116640", "True", "1~411"], vec!["324", "True", "200~500"]]);
    }
}
