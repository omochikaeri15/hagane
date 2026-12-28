use std::array;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;

use codex::cat::unit::UnitExplanation;
use codex::chapter::map::MapName;
use codex::enemy::{EnemyName, EnemyPictureBook};
use rayon::prelude::*;

use crate::common::game::region;
use crate::domains::settings::lang;
use crate::Vfs;

use super::{FileDelta, Diff, Status};

const EXPLANATION: &str = "Unit_Explanation";
const ENEMY_NAMES: &str = "Enemyname";
const ENEMY_BOOK: &str = "EnemyPictureBook";
const MAP_NAMES: &str = "Map_Name";
const CSV: &str = ".csv";
const TSV: &str = ".tsv";
const CODE_LENGTH: usize = 2;
const ORIGINAL: &str = "ja";
const DONORS: [&str; 2] = ["en", ORIGINAL];

type Spoken = BTreeMap<(u32, Option<usize>), Vec<String>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Table {
    Names,
    Book,
}

const FORMS: usize = 4;

pub struct Localized {
    pub id: u32,
    pub form: Option<usize>,
    pub languages: Vec<String>,
}

pub struct Swap {
    pub before: String,
    pub after: String,
}

pub struct Relocalized {
    pub spoken: Localized,
    pub name: Option<Swap>,
    pub description: Option<Swap>,
}

#[derive(Default)]
pub struct Cats {
    pub localized: Vec<Localized>,
    pub relocalized: Vec<Relocalized>,
}

struct Telling {
    id: u32,
    code: String,
    was: Option<UnitExplanation>,
    now: UnitExplanation,
}

impl Telling {
    fn before(&self) -> &UnitExplanation {
        self.was.as_ref().unwrap_or(&self.now)
    }
}

struct Rewrite<'a> {
    code: &'a str,
    name: Option<Swap>,
    description: Option<Swap>,
}

pub(crate) fn mineable(filename: &str) -> bool {
    explains(filename) || describes(filename) || charts(filename)
}

pub(crate) fn explains(filename: &str) -> bool {
    explanation(filename).is_some()
}

pub(crate) fn describes(filename: &str) -> bool {
    roster(filename).is_some()
}

pub(crate) fn charts(filename: &str) -> bool {
    atlas(filename).is_some()
}

pub fn cats(diff: &Diff, vfs: &Vfs, priority: &[String]) -> Cats {
    let tellings: Vec<Telling> = diff
        .files
        .par_iter()
        .filter_map(|delta| {
            let (id, code) = explanation(&delta.file)?;
            let bytes = quarried(vfs, &delta.file)?;
            let after = String::from_utf8_lossy(&bytes);

            let was = match delta.status {
                Status::Baseline => UnitExplanation::default(),
                Status::Changed => told(restore(&after, delta).as_bytes()),
            };

            Some(Telling { id, code, was: Some(was), now: told(after.as_bytes()) })
        })
        .collect();

    let mut found: Spoken = BTreeMap::new();

    for telling in &tellings {
        let (was, now) = (named(telling.before()), named(&telling.now));

        for form in (0..FORMS).filter(|form| now[*form] && !was[*form]) {
            record(&mut found, (telling.id, Some(form)), &telling.code);
        }
    }

    Cats { localized: gather(found), relocalized: relocalized(&tellings, vfs, priority) }
}

fn relocalized(tellings: &[Telling], vfs: &Vfs, priority: &[String]) -> Vec<Relocalized> {
    let drafts: Vec<(&Telling, Vec<(usize, Rewrite<'_>)>)> = tellings
        .iter()
        .filter(|telling| telling.code != ORIGINAL)
        .map(|telling| (telling, rewrites(telling)))
        .filter(|(_, rewritten)| !rewritten.is_empty())
        .collect();

    let moved: HashMap<(u32, &str), &Telling> =
        tellings.iter().map(|telling| ((telling.id, telling.code.as_str()), telling)).collect();

    let wanted: HashSet<(u32, &str)> = drafts
        .iter()
        .flat_map(|(telling, _)| DONORS.map(|donor| (telling.id, donor)))
        .filter(|key| !moved.contains_key(key))
        .collect();

    let still: Vec<Telling> = wanted.into_par_iter().filter_map(|(id, donor)| resting(vfs, id, donor)).collect();

    let mut donors = moved;

    donors.extend(still.iter().map(|telling| ((telling.id, telling.code.as_str()), telling)));

    let mut found: BTreeMap<(u32, usize), Vec<Rewrite<'_>>> = BTreeMap::new();

    for (telling, rewritten) in drafts {
        let borrowed = DONORS
            .iter()
            .filter(|donor| **donor != telling.code)
            .filter_map(|donor| donors.get(&(telling.id, *donor)))
            .fold([false; FORMS], |held, donor| array::from_fn(|form| held[form] || borrows(telling, donor, form)));

        for (form, rewrite) in rewritten.into_iter().filter(|(form, _)| !borrowed[*form]) {
            found.entry((telling.id, form)).or_default().push(rewrite);
        }
    }

    found
        .into_iter()
        .filter_map(|((id, form), mut held)| {
            held.sort_by(|left, right| ranked(priority, left.code, right.code));

            let languages = held.iter().map(|rewrite| rewrite.code.to_string()).collect();
            let lead = held.into_iter().next()?;

            Some(Relocalized {
                spoken: Localized { id, form: Some(form), languages },
                name: lead.name,
                description: lead.description,
            })
        })
        .collect()
}

fn rewrites(telling: &Telling) -> Vec<(usize, Rewrite<'_>)> {
    let (was, now) = (telling.before(), &telling.now);

    (0..FORMS)
        .filter_map(|form| {
            let (before, after) = (was.names[form].as_deref()?, now.names[form].as_deref()?);

            let name = swap(before, after);
            let description = was.descriptions[form]
                .as_ref()
                .zip(now.descriptions[form].as_ref())
                .and_then(|(before, after)| swap(&before.join("\n"), &after.join("\n")));

            (name.is_some() || description.is_some())
                .then(|| (form, Rewrite { code: &telling.code, name, description }))
        })
        .collect()
}

fn swap(before: &str, after: &str) -> Option<Swap> {
    (!alike(before, after)).then(|| Swap { before: before.to_string(), after: after.to_string() })
}

fn alike(left: &str, right: &str) -> bool {
    worded(left).eq(worded(right))
}

fn worded(text: &str) -> impl Iterator<Item = char> {
    text.chars().filter(|glyph| !glyph.is_whitespace())
}

fn borrows(telling: &Telling, donor: &Telling, form: usize) -> bool {
    copies(telling.before(), donor.before(), form) || copies(&telling.now, &donor.now, form)
}

fn copies(own: &UnitExplanation, donor: &UnitExplanation, form: usize) -> bool {
    match (&own.descriptions[form], &donor.descriptions[form]) {
        (Some(own), Some(donor)) => alike(&own.concat(), &donor.concat()),
        (Some(_), None) => false,
        (None, _) => own.names[form].is_some() && own.names[form] == donor.names[form],
    }
}

fn resting(vfs: &Vfs, id: u32, code: &str) -> Option<Telling> {
    let bytes = quarried(vfs, &format!("{}{}_{}{}", EXPLANATION, id + 1, code, CSV))?;

    Some(Telling { id, code: code.to_string(), was: None, now: told(&bytes) })
}

pub fn enemies(diff: &Diff, vfs: &Vfs) -> Vec<Localized> {
    let mut found: Spoken = BTreeMap::new();

    for delta in &diff.files {
        let Some((table, code)) = roster(&delta.file) else {
            continue;
        };

        let speaks = |line: &str| reads(table, line, &delta.file);

        match delta.status {
            Status::Baseline => {
                let Some(bytes) = quarried(vfs, &delta.file) else {
                    continue;
                };

                for (index, line) in String::from_utf8_lossy(&bytes).lines().enumerate() {
                    if speaks(line) {
                        record(&mut found, (index as u32, None), &code);
                    }
                }
            }
            Status::Changed => {
                for row in &delta.rows {
                    let Ok(id) = row.key.parse::<u32>() else {
                        continue;
                    };

                    if row.after.as_deref().is_some_and(speaks)
                        && !row.before.as_deref().is_some_and(speaks)
                    {
                        record(&mut found, (id, None), &code);
                    }
                }
            }
        }
    }

    gather(found)
}

pub fn stages(diff: &Diff, vfs: &Vfs) -> Vec<Localized> {
    let mut found: Spoken = BTreeMap::new();

    for delta in &diff.files {
        let Some(code) = atlas(&delta.file) else {
            continue;
        };

        let named = |line: &str| titled(line, &delta.file);

        match delta.status {
            Status::Baseline => {
                let Some(bytes) = quarried(vfs, &delta.file) else {
                    continue;
                };

                for map in titles(&bytes, &delta.file) {
                    record(&mut found, (map, None), &code);
                }
            }
            Status::Changed => {
                for row in &delta.rows {
                    let Some(map) = row.after.as_deref().and_then(named) else {
                        continue;
                    };

                    if row.before.as_deref().and_then(named).is_none() {
                        record(&mut found, (map, None), &code);
                    }
                }
            }
        }
    }

    gather(found)
}

fn restore(current: &str, delta: &FileDelta) -> String {
    let mut lines: Vec<&str> = Vec::new();

    for (index, line) in current.lines().enumerate() {
        let key = index.to_string();

        match delta.rows.iter().find(|row| row.key == key) {
            Some(row) => lines.extend(row.before.as_deref()),
            None => lines.push(line),
        }
    }

    for row in delta.rows.iter().filter(|row| row.after.is_none()) {
        lines.extend(row.before.as_deref());
    }

    lines.join("\n")
}

fn quarried(vfs: &Vfs, filename: &str) -> Option<Vec<u8>> {
    fs::read(vfs.pristine(filename)?).ok()
}

fn record(found: &mut Spoken, key: (u32, Option<usize>), code: &str) {
    let spoken = found.entry(key).or_default();

    if !spoken.iter().any(|held| held == code) {
        spoken.push(code.to_string());
    }
}

fn gather(found: Spoken) -> Vec<Localized> {
    let order = lang::default_priority();

    found
        .into_iter()
        .map(|((id, form), mut languages)| {
            languages.sort_by(|left, right| ranked(&order, left, right));

            Localized { id, form, languages }
        })
        .collect()
}

fn ranked(order: &[String], left: &str, right: &str) -> Ordering {
    let rank = |code: &str| order.iter().position(|entry| entry == code).unwrap_or(usize::MAX);

    rank(left).cmp(&rank(right)).then_with(|| left.cmp(right))
}

fn code(rest: &str) -> Option<String> {
    match rest {
        "" => Some(String::new()),
        other => other
            .strip_prefix('_')
            .filter(|code| code.len() == CODE_LENGTH && code.chars().all(|glyph| glyph.is_ascii_lowercase()))
            .map(str::to_string),
    }
}

fn explanation(filename: &str) -> Option<(u32, String)> {
    let body = filename.strip_prefix(EXPLANATION)?.strip_suffix(CSV)?;
    let cut = body.find(|glyph: char| !glyph.is_ascii_digit()).unwrap_or(body.len());
    let (digits, rest) = body.split_at(cut);

    Some((digits.parse::<u32>().ok()?.checked_sub(1)?, code(rest)?))
}

fn roster(filename: &str) -> Option<(Table, String)> {
    let named = filename.strip_prefix(ENEMY_NAMES).and_then(|body| body.strip_suffix(TSV));

    if let Some(rest) = named {
        return Some((Table::Names, code(rest)?));
    }

    let described = filename.strip_prefix(ENEMY_BOOK).and_then(|body| body.strip_suffix(CSV))?;

    Some((Table::Book, code(described)?))
}

fn atlas(filename: &str) -> Option<String> {
    code(filename.strip_prefix(MAP_NAMES)?.strip_suffix(CSV)?)
}

fn titles(bytes: &[u8], filename: &str) -> Vec<u32> {
    MapName::parse(bytes, Some(region::text_separator(filename)))
        .map_or_else(|_| Vec::new(), |held| held.names.into_keys().collect())
}

fn titled(line: &str, filename: &str) -> Option<u32> {
    titles(line.as_bytes(), filename).first().copied()
}

fn reads(table: Table, line: &str, filename: &str) -> bool {
    match table {
        Table::Names => EnemyName::parse(line).is_ok_and(|rows| rows.first().is_some_and(|row| row.name.is_some())),
        Table::Book => EnemyPictureBook::parse(line, Some(region::text_separator(filename)))
            .is_ok_and(|rows| rows.first().is_some_and(|row| row.description.is_some())),
    }
}

fn told(bytes: &[u8]) -> UnitExplanation {
    UnitExplanation::parse(bytes, None).unwrap_or_default()
}

fn named(held: &UnitExplanation) -> [bool; FORMS] {
    array::from_fn(|form| held.names[form].is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_localized_table_is_recognized_only_in_its_own_family() {
        assert_eq!(explanation("Unit_Explanation301_ko.csv"), Some((300, "ko".to_string())));
        assert_eq!(explanation("Unit_Explanation301.csv"), Some((300, String::new())));
        assert!(explanation("Unit_Explanation0.csv").is_none(), "there is no unit before the first");
        assert!(explanation("SkillDescriptions.csv").is_none());

        assert!(matches!(roster("Enemyname_en.tsv"), Some((Table::Names, code)) if code == "en"));
        assert!(matches!(roster("EnemyPictureBook.csv"), Some((Table::Book, code)) if code.is_empty()));

        // The sibling tables share the picture book's prefix but are not the picture book.
        assert!(roster("EnemyPictureBook2_en.csv").is_none());
        assert!(roster("EnemyPictureBookQuestion.csv").is_none());
    }

    // A form arriving appends a line to the explanation file, which looks exactly like a row
    // gaining a name. The unit was already named in this language, so it is not a localization.
    #[test]
    fn a_new_form_is_not_a_new_language() {
        let arrived = FileDelta {
            file: "Unit_Explanation301_en.csv".to_string(),
            from: "en".to_string(),
            region: "en".to_string(),
            status: Status::Changed,
            rows_before: 3,
            rows_after: 4,
            rows: vec![super::super::RowDelta {
                key: "3".to_string(),
                before: None,
                after: Some("Ultra Cat|An ultra form.".to_string()),
            }],
        };

        let after = "Normal Cat|A cat.\nEvolved Cat|B cat.\nTrue Cat|C cat.\nUltra Cat|An ultra form.";

        assert_eq!(named(&told(after.as_bytes())), [true; FORMS]);
        assert_eq!(
            named(&told(restore(after, &arrived).as_bytes())),
            [true, true, true, false],
            "the earlier forms were already named before the ultra form landed"
        );

        let fresh = FileDelta {
            rows: vec![super::super::RowDelta {
                key: "0".to_string(),
                before: None,
                after: Some("Normal Cat|A cat.".to_string()),
            }],
            ..arrived
        };

        assert_eq!(named(&told(restore("Normal Cat|A cat.", &fresh).as_bytes())), [false; FORMS]);
    }

    fn telling(code: &str, was: &str, now: &str) -> Telling {
        Telling { id: 7, code: code.to_string(), was: Some(told(was.as_bytes())), now: told(now.as_bytes()) }
    }

    fn reworded(tellings: &[Telling]) -> Vec<Relocalized> {
        relocalized(tellings, &Vfs::with_priority(&[]), &lang::default_priority())
    }

    #[test]
    fn a_reworded_form_carries_both_sides() {
        let found = reworded(&[telling("en", "Plain Cat|Dull text.|Old end.", "Fancy Cat|Bright text.|New end.")]);

        assert_eq!(found.len(), 1);
        assert_eq!((found[0].spoken.id, found[0].spoken.form), (7, Some(0)));

        let name = found[0].name.as_ref().expect("the name moved");
        let description = found[0].description.as_ref().expect("the description moved");

        assert_eq!((name.before.as_str(), name.after.as_str()), ("Plain Cat", "Fancy Cat"));
        assert_eq!((description.before.as_str(), description.after.as_str()), ("Dull text.\nOld end.", "Bright text.\nNew end."));
    }

    #[test]
    fn only_the_side_that_moved_is_reported() {
        let found = reworded(&[telling("en", "Plain Cat|Same text.", "Fancy Cat|Same text.")]);

        assert!(found[0].name.is_some());
        assert!(found[0].description.is_none());
    }

    // The whole point of the section: text showing up for the first time is Localized, never this.
    #[test]
    fn a_first_localization_is_not_a_relocalization() {
        assert!(reworded(&[telling("en", "|||", "Fancy Cat|Bright text.")]).is_empty());
        assert!(reworded(&[telling("en", "7-1|temp", "Fancy Cat|Bright text.")]).is_empty());
        assert!(reworded(&[telling("en", "", "Fancy Cat|Bright text.")]).is_empty());
    }

    // An untranslated file ships the English text as a stand-in, so a name is there before
    // anyone has translated it.
    #[test]
    fn translating_borrowed_english_is_not_a_relocalization() {
        let english = telling("en", "Plain Cat|Dull text.", "Plain Cat|Dull text.");
        let german = telling("de", "Plain Cat|Dull text.", "Schlichte Katze|Heller Text.");

        assert!(reworded(&[english, german]).is_empty());

        // When the English moves and the stand-in follows it, only the English was relocalized.
        let english = telling("en", "Plain Cat|Dull text.", "Plain Cat|Bright text.");
        let german = telling("de", "Plain Cat|Dull text.", "Plain Cat|Bright text.");
        let found = reworded(&[german, english]);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].spoken.languages, ["en"]);
    }

    #[test]
    fn moved_line_breaks_and_original_edits_are_left_out() {
        assert!(reworded(&[telling("en", "Plain Cat|Dull text here.", "Plain Cat|Dull|text here.")]).is_empty());
        assert!(reworded(&[telling("ja", "\u{30cd}\u{30b3},\u{524d}", "\u{30cd}\u{30b3},\u{5f8c}")]).is_empty());
    }

    #[test]
    fn the_preferred_language_leads_the_card() {
        let held = [
            telling("de", "Alte Katze|Alt.", "Neue Katze|Neu."),
            telling("en", "Plain Cat|Dull text.", "Fancy Cat|Bright text."),
        ];

        let shown = |priority: &[String]| {
            let found = relocalized(&held, &Vfs::with_priority(&[]), priority);

            found[0].name.as_ref().map(|name| name.after.to_string())
        };

        assert_eq!(shown(&lang::led_by("en")).as_deref(), Some("Fancy Cat"));
        assert_eq!(shown(&lang::led_by("de")).as_deref(), Some("Neue Katze"));
    }

    // codex owns what counts as a placeholder; the section only asks it the question.
    // Map_Name spells an unlocalized map out as a present row with an empty name, and the
    // English table is pipe-separated while the Japanese one is not.
    #[test]
    fn an_empty_map_name_is_not_a_localization() {
        assert!(matches!(atlas("Map_Name_en.csv"), Some(code) if code == "en"));
        assert!(atlas("Map_option.csv").is_none());

        assert_eq!(titled("4081|Pac-Man Collab EX", "Map_Name_en.csv"), Some(4081));
        assert_eq!(titled("4081|", "Map_Name_en.csv"), None, "a named-but-empty row is not localized");
        assert_eq!(titled("4081,\u{30d1}\u{30c3}\u{30af}\u{30de}\u{30f3}", "Map_Name_ja.csv"), Some(4081));
    }

    #[test]
    fn a_placeholder_row_is_not_a_localization() {
        assert!(reads(Table::Names, "Ragnarok", "Enemyname_en.tsv"));
        assert!(!reads(Table::Names, "ダミー", "Enemyname_en.tsv"));
        assert!(!reads(Table::Names, "   ", "Enemyname_en.tsv"));

        assert!(named(&told(b"Ragnarok|A fallen angel."))[0]);
        assert!(!named(&told(b"301|"))[0], "a bare identifier is not a name");
    }
}
