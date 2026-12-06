use std::fmt;
use std::iter;

use crate::common::Region;

const WORD: usize = 4;
const HIGHEST: i32 = 99_999_999;
const SPLIT_FROM: i32 = 1_000_000;
const PROJECT: &str = "battlecats";
const ZIP: &str = ".zip";
const REGIONS: [Region; 4] = [Region::Ja, Region::En, Region::Tw, Region::Ko];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadsError {
    NoTable,
    Ambiguous,
    Shape { region: Region, found: usize, expected: usize },
}

impl fmt::Display for DownloadsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTable => write!(f, "The library holds no table of downloads."),
            Self::Ambiguous => write!(f, "The library holds the download tables of more than one region."),
            Self::Shape { region, found, expected } => {
                write!(f, "The {} library lists {found} download tables, expected {expected}.", region.metadata().full_name)
            }
        }
    }
}

impl std::error::Error for DownloadsError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Downloads {
    pub region: Region,
    pub tables: Vec<Vec<i32>>,
}

impl Downloads {
    pub fn parse<B: AsRef<[u8]>>(library: B) -> Result<Self, DownloadsError> {
        parse_inner(library.as_ref())
    }

    pub fn project(&self) -> String {
        project(self.region)
    }

    pub fn names(&self, wanted: &[&str]) -> Vec<String> {
        let labels = iter::once(None).chain(languages(self.region).iter().copied().map(Some));

        self.tables
            .iter()
            .zip(labels)
            .filter(|(_, language)| language.is_none_or(|language| wanted.contains(&language)))
            .flat_map(|(table, language)| {
                let suffix = language.map_or_else(String::new, |language| format!("_{language}"));

                table.iter().enumerate().map(move |(index, &entry)| name(self.region, entry, index, &suffix))
            })
            .collect()
    }

    pub fn covered(&self, wanted: &[&str]) -> Vec<&'static str> {
        iter::once(self.region.metadata().internal_code)
            .chain(languages(self.region).iter().copied().filter(|language| wanted.contains(language)))
            .collect()
    }
}

pub fn project(region: Region) -> String {
    format!("{PROJECT}{}", region.metadata().package_suffix)
}

pub fn position(name: &str) -> Option<usize> {
    name.strip_suffix(ZIP)?.split('_').nth(2)?.parse().ok()
}

pub const fn languages(region: Region) -> &'static [&'static str] {
    match region {
        Region::En => &["fr", "it", "de", "es", "th"],
        Region::Ja | Region::Tw | Region::Ko => &[],
    }
}

const fn opening(region: Region) -> [i32; 4] {
    match region {
        Region::En => [3, 2, 2, 6_100_000],
        Region::Ja => [5, 5, 5, 7_000_000],
        Region::Ko => [3, 2, 1, 6_100_000],
        Region::Tw => [2, 3, 1, 6_100_000],
    }
}

fn name(region: Region, entry: i32, index: usize, suffix: &str) -> String {
    let project = project(region);

    if entry < SPLIT_FROM {
        return format!("{project}_{entry}_{index}{suffix}{ZIP}");
    }

    format!("{project}_{:06}_{index:02}_{:02}{suffix}{ZIP}", entry / 100, entry % 100)
}

fn parse_inner(library: &[u8]) -> Result<Downloads, DownloadsError> {
    let found: Vec<(Region, usize)> = REGIONS
        .into_iter()
        .filter_map(|region| {
            let marker: Vec<u8> = opening(region).iter().flat_map(|word| word.to_le_bytes()).collect();

            library.windows(marker.len()).position(|window| window == marker).map(|start| (region, start))
        })
        .collect();

    let [(region, start)] = found[..] else {
        return Err(if found.is_empty() { DownloadsError::NoTable } else { DownloadsError::Ambiguous });
    };

    let entries: Vec<i32> = library[start..]
        .as_chunks::<WORD>()
        .0
        .iter()
        .map(|&word| i32::from_le_bytes(word))
        .take_while(|entry| (1..=HIGHEST).contains(entry))
        .collect();

    let mut tables: Vec<Vec<i32>> = Vec::new();

    for (index, &entry) in entries.iter().enumerate() {
        let restarts = index > 0 && entries[index - 1] >= SPLIT_FROM && entry >= SPLIT_FROM && entry + 1 < entries[index - 1];

        match tables.last_mut().filter(|_| !restarts) {
            Some(table) => table.push(entry),
            None => tables.push(vec![entry]),
        }
    }

    let expected = 1 + languages(region).len();

    if tables.len() < expected {
        return Err(DownloadsError::Shape { region, found: tables.len(), expected });
    }

    tables.truncate(expected);

    Ok(Downloads { region, tables })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(entries: &[i32]) -> Vec<u8> {
        entries.iter().flat_map(|entry| entry.to_le_bytes()).collect()
    }

    // The game loads a later download's packs first, so where a download sits in its table decides which copy of a file wins.
    #[test]
    fn a_name_gives_back_its_place_in_the_table() {
        for (entry, index, suffix) in [(3, 0, ""), (1, 5, ""), (10_060_000, 19, ""), (15_070_000, 82, "_fr")] {
            assert_eq!(position(&name(Region::En, entry, index, suffix)), Some(index));
        }

        assert_eq!(position("battlecatsen_sound.zip"), None);
    }

    // One build pads the table with zeros, another runs straight into floats, so neither can end it.
    #[test]
    fn a_table_ends_at_the_first_word_that_cannot_be_a_version() {
        let padded = [words(&[9, 9]), words(&[5, 5, 5, 7_000_000, 1, 15_040_000, 0, 0, 1_065_353_216])].concat();
        let floats = [words(&[7]), words(&[3, 2, 1, 6_100_000, 15_060_000, 1_065_353_216])].concat();

        assert_eq!(Downloads::parse(&padded), Ok(Downloads { region: Region::Ja, tables: vec![vec![5, 5, 5, 7_000_000, 1, 15_040_000]] }));
        assert_eq!(Downloads::parse(&floats), Ok(Downloads { region: Region::Ko, tables: vec![vec![3, 2, 1, 6_100_000, 15_060_000]] }));
        assert_eq!(Downloads::parse(words(&[1, 2, 3])), Err(DownloadsError::NoTable));
    }

    // The English build lists its other languages right after the main table, each starting back at an older version.
    #[test]
    fn each_language_has_its_own_table_and_suffix() {
        let main = vec![3, 2, 2, 6_100_000, 1, 15_060_000, 15_070_000];
        let latin = vec![10_060_000, 15_070_000];
        let thai = vec![12_040_000];
        let library = [words(&main), words(&latin), words(&latin), words(&latin), words(&latin), words(&thai), words(&[1_065_353_216])].concat();
        let short = [words(&main), words(&latin)].concat();

        let downloads = Downloads::parse(&library).expect("the tables read");
        let names = downloads.names(&["en", "fr", "it", "de", "es", "th"]);

        assert_eq!(downloads.tables.len(), 6);
        assert_eq!(names.len(), main.len() + 4 * latin.len() + thai.len());
        assert_eq!(names[0], "battlecatsen_3_0.zip");
        assert_eq!(names[6], "battlecatsen_150700_06_00.zip");
        assert_eq!(names[7], "battlecatsen_100600_00_00_fr.zip");
        assert_eq!(names.last().map(String::as_str), Some("battlecatsen_120400_00_00_th.zip"));
        assert_eq!(Downloads::parse(&short), Err(DownloadsError::Shape { region: Region::En, found: 2, expected: 6 }));

        // The main table always comes along; a language only adds its own table, and one the region has none for adds nothing.
        assert_eq!(downloads.names(&["en"]).len(), main.len());
        assert_eq!(downloads.names(&["ja", "fr"]).len(), main.len() + latin.len());
        assert_eq!(downloads.covered(&["ja", "fr", "th"]), ["en", "fr", "th"]);
    }

    #[test]
    fn a_payload_is_named_by_its_version_its_place_and_its_language() {
        assert_eq!(name(Region::En, 15_070_000, 82, ""), "battlecatsen_150700_82_00.zip");
        assert_eq!(name(Region::En, 15_070_000, 65, "_fr"), "battlecatsen_150700_65_00_fr.zip");
        assert_eq!(name(Region::Ja, 10_030_001, 17, ""), "battlecats_100300_17_01.zip");
        assert_eq!(name(Region::Ko, 3, 0, ""), "battlecatskr_3_0.zip");
    }
}
