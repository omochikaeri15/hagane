mod align;
pub mod merge;
mod row;

use std::collections::HashSet;
#[cfg(feature = "mods")]
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use codex::combat::Separator;
use rayon::prelude::*;
use rustc_hash::FxHasher;
use tracing::{debug, error, warn};

use crate::common::system::architecture;
use crate::Vfs;

use align::Step;
use row::Row;

const TAB_TABLE: &str = ".tsv";
const TABLES: [&str; 2] = [".csv", TAB_TABLE];

const MARK: char = '\u{feff}';

const BREAK: &str = "\n";
const RETURN_BREAK: &str = "\r\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Kept,
    Added,
    Suggested,
    Removed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Picks {
    pub added: bool,
    pub suggested: bool,
    pub removed: bool,
}

impl Picks {
    const SAFE: Self = Self { added: true, suggested: true, removed: false };

    pub fn any(self) -> bool {
        self.added || self.suggested || self.removed
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub added: usize,
    pub suggested: usize,
    pub removed: usize,
}

impl Tally {
    fn any(self) -> bool {
        self.added + self.suggested + self.removed > 0
    }

    fn safe(self) -> bool {
        self.added + self.suggested > 0
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    name: String,
    path: PathBuf,
    game: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Survey {
    pub entries: Vec<Entry>,
    pub spared: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown<'a> {
    Line { number: usize, mark: Mark, text: &'a str },
    Gap { hidden: usize },
}

#[derive(Debug, Clone)]
struct Line {
    mark: Mark,
    text: String,
    current: Option<String>,
    ending: &'static str,
}

#[derive(Debug, Clone)]
pub struct Audit {
    pub name: String,
    pub tally: Tally,
    path: PathBuf,
    lines: Vec<Line>,
    stamp: u64,
    marked: bool,
    closed: bool,
    ending: &'static str,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub files: usize,
    pub added: usize,
    pub suggested: usize,
    pub spared: usize,
    pub failed: usize,
}

fn stamp(bytes: &[u8]) -> u64 {
    let mut hasher = FxHasher::default();

    bytes.hash(&mut hasher);
    hasher.finish()
}

fn table(name: &str) -> bool {
    let lowered = name.to_ascii_lowercase();

    TABLES.iter().any(|extension| lowered.ends_with(extension))
}

fn split(text: &str) -> Vec<(&str, &'static str)> {
    text.split_inclusive('\n')
        .map(|piece| {
            if let Some(line) = piece.strip_suffix(RETURN_BREAK) {
                return (line, RETURN_BREAK);
            }

            piece.strip_suffix(BREAK).map_or((piece, ""), |line| (line, BREAK))
        })
        .collect()
}

fn separator(name: &str, vanilla: &str, ours: &str) -> Option<char> {
    if name.to_ascii_lowercase().ends_with(TAB_TABLE) {
        return Some(Separator::Tab.char());
    }

    let found = Separator::detect(vanilla).or_else(|| Separator::detect(ours))?;

    (found != Separator::Comma || row::tabular(vanilla)).then_some(found.char())
}

fn unmarked(text: &str) -> &str {
    text.strip_prefix(MARK).unwrap_or(text)
}

fn assemble(kept: &[(&str, &'static str)], marked: bool, closed: bool, fallback: &'static str) -> String {
    let mut merged = String::new();

    if marked {
        merged.push(MARK);
    }

    for (at, (text, ending)) in kept.iter().enumerate() {
        let last = at + 1 == kept.len();

        merged.push_str(text);

        match (last, ending.is_empty()) {
            (false, false) => merged.push_str(ending),
            (false, true) => merged.push_str(fallback),
            (true, _) if closed => merged.push_str(if ending.is_empty() { fallback } else { ending }),
            (true, _) => {}
        }
    }

    merged
}

fn compare(name: &str, path: &Path, ours: &[u8], vanilla: &[u8]) -> Option<Audit> {
    let (Ok(ours_text), Ok(vanilla_text)) = (std::str::from_utf8(ours), std::str::from_utf8(vanilla)) else {
        debug!(file = name, "Skipped a table that is not text");
        return None;
    };

    let marked = ours_text.starts_with(MARK);
    let ours_lines = split(unmarked(ours_text));
    let vanilla_lines = split(unmarked(vanilla_text));

    let separator = separator(name, vanilla_text, ours_text);

    let ours_rows: Vec<Row<'_>> = ours_lines.iter().map(|(line, _)| Row::read(line, separator)).collect();
    let vanilla_rows: Vec<Row<'_>> = vanilla_lines.iter().map(|(line, _)| Row::read(line, separator)).collect();

    let ending = ours_lines
        .iter()
        .chain(&vanilla_lines)
        .map(|(_, ending)| *ending)
        .find(|ending| !ending.is_empty())
        .unwrap_or(BREAK);

    let closed = ours_lines.last().map_or_else(
        || vanilla_lines.last().is_some_and(|(_, ending)| !ending.is_empty()),
        |(_, ending)| !ending.is_empty(),
    );

    let mut tally = Tally::default();

    let lines = align::align(&ours_rows, &vanilla_rows)
        .into_iter()
        .map(|step| match step {
            Step::Both(mine, theirs) => {
                let own = &ours_rows[mine];
                let kept = ours_lines[mine].1;

                match own.widened(&vanilla_rows[theirs], separator) {
                    Some(text) => {
                        tally.suggested += 1;

                        Line { mark: Mark::Suggested, text, current: Some(own.text.to_owned()), ending: kept }
                    }
                    None => Line { mark: Mark::Kept, text: own.text.to_owned(), current: None, ending: kept },
                }
            }
            Step::Ours(mine) => {
                tally.removed += 1;

                Line { mark: Mark::Removed, text: ours_rows[mine].text.to_owned(), current: None, ending: ours_lines[mine].1 }
            }
            Step::Theirs(theirs) => {
                tally.added += 1;

                Line { mark: Mark::Added, text: vanilla_rows[theirs].text.to_owned(), current: None, ending }
            }
        })
        .collect();

    Some(Audit { name: name.to_owned(), tally, path: path.to_path_buf(), lines, stamp: stamp(ours), marked, closed, ending })
}

fn read(name: &str, path: &Path, game: &Path, load: impl Fn(&Path) -> io::Result<Arc<[u8]>>) -> Result<Option<Audit>, String> {
    let ours = load(path).map_err(|err| {
        warn!(path = %path.display(), "Failed to read a mod table: {}", err);
        err.to_string()
    })?;

    let vanilla = load(game).map_err(|err| {
        warn!(path = %game.display(), "Failed to read a game table: {}", err);
        err.to_string()
    })?;

    if ours == vanilla {
        return Ok(None);
    }

    Ok(compare(name, path, &ours, &vanilla))
}

type Pair = (String, PathBuf, PathBuf);

fn differs(vfs: &Vfs, path: &Path, game: &Path) -> bool {
    vfs.read(path).ok().zip(vfs.read(game).ok()).is_some_and(|(ours, vanilla)| ours != vanilla)
}

#[cfg(feature = "mods")]
fn indexed(mod_name: &str) -> Result<Vfs, String> {
    let root = Path::new(architecture::MODS).join(mod_name);
    let own = Vfs::detached();

    own.create(root.as_path()).map_err(|err| {
        error!(mod_name, "Failed to index the mod: {}", err);
        err.to_string()
    })?;

    Ok(own)
}

#[cfg(not(feature = "mods"))]
fn indexed(mod_name: &str) -> Result<Vfs, String> {
    error!(mod_name, "The mod is not mounted, so its tables cannot be listed");

    Err(format!("{mod_name} is not mounted"))
}

fn pairs(vfs: &Vfs, mod_name: &str, spared: &HashSet<Box<str>>) -> Result<(Vec<Pair>, usize), String> {
    let detached = if vfs.lazy(mod_name) { None } else { Some(indexed(mod_name)?) };
    let own = detached.as_ref().unwrap_or(vfs);

    let (held, mut found): (Vec<Pair>, Vec<Pair>) = own
        .keys(mod_name)
        .into_iter()
        .filter(|name| table(name))
        .filter_map(|name| {
            let path = own.rooted(mod_name, &name)?;
            let game = vfs.rooted(architecture::GAME, &name)?;

            Some((String::from(name), path, game))
        })
        .partition(|(name, _, _)| spared.contains(name.as_str()));

    let left = held.par_iter().filter(|(_, path, game)| differs(vfs, path, game)).count();

    found.sort();

    debug!(mod_name, compared = found.len(), spared = left, "Paired the mod's tables with the game's");

    Ok((found, left))
}

pub fn survey(vfs: &Vfs, mod_name: &str, spared: &HashSet<Box<str>>) -> Result<Survey, String> {
    let (found, left) = pairs(vfs, mod_name, spared)?;

    let entries: Vec<Entry> = found
        .into_par_iter()
        .filter_map(|(name, path, game)| {
            let tally = read(&name, &path, &game, |path| vfs.read(path)).ok().flatten()?.tally;

            tally.any().then_some(Entry { name, path, game })
        })
        .collect();

    debug!(mod_name, files = entries.len(), "Surveyed the mod against the game");

    Ok(Survey { entries, spared: left })
}

#[cfg(feature = "mods")]
pub fn audit(entry: &Entry) -> Result<Option<Audit>, String> {
    read(&entry.name, &entry.path, &entry.game, |path| fs::read(path).map(Arc::from)).map(|found| found.filter(|audit| audit.tally.any()))
}

pub fn audit_in(vfs: &Vfs, entry: &Entry) -> Result<Option<Audit>, String> {
    read(&entry.name, &entry.path, &entry.game, |path| vfs.read(path)).map(|found| found.filter(|audit| audit.tally.any()))
}

pub fn append(vfs: &Vfs, mod_name: &str, spared: &HashSet<Box<str>>) -> Result<Summary, String> {
    let (found, left) = pairs(vfs, mod_name, spared)?;

    let summary = found
        .into_par_iter()
        .filter_map(|(name, path, game)| {
            let audit = read(&name, &path, &game, |path| vfs.read(path)).ok().flatten().filter(|audit| audit.tally.safe())?;

            Some(match audit.apply_in(vfs, Picks::SAFE) {
                Ok(()) => Summary { files: 1, added: audit.tally.added, suggested: audit.tally.suggested, ..Summary::default() },
                Err(_) => Summary { failed: 1, ..Summary::default() },
            })
        })
        .reduce(Summary::default, |left, right| Summary {
            files: left.files + right.files,
            added: left.added + right.added,
            suggested: left.suggested + right.suggested,
            spared: left.spared + right.spared,
            failed: left.failed + right.failed,
        });

    let summary = Summary { spared: left, ..summary };

    debug!(
        mod_name,
        files = summary.files,
        rows = summary.added,
        widened = summary.suggested,
        spared = summary.spared,
        failed = summary.failed,
        "Appended the game's new rows and columns"
    );

    Ok(summary)
}

impl Audit {
    pub fn shown(&self, context: usize) -> Vec<Shown<'_>> {
        let mut near = vec![false; self.lines.len()];

        for (at, line) in self.lines.iter().enumerate() {
            if line.mark == Mark::Kept {
                continue;
            }

            let from = at.saturating_sub(context);
            let until = (at + context + 1).min(self.lines.len());

            near[from..until].fill(true);
        }

        let mut shown = Vec::new();
        let mut hidden = 0;

        for (at, line) in self.lines.iter().enumerate() {
            if !near[at] {
                hidden += 1;
                continue;
            }

            if hidden > 0 {
                shown.push(Shown::Gap { hidden });
                hidden = 0;
            }

            shown.push(Shown::Line { number: at + 1, mark: line.mark, text: &line.text });
        }

        if hidden > 0 {
            shown.push(Shown::Gap { hidden });
        }

        shown
    }

    fn merged(&self, picks: Picks) -> String {
        let kept: Vec<(&str, &'static str)> = self
            .lines
            .iter()
            .filter_map(|line| match line.mark {
                Mark::Kept => Some((line.text.as_str(), line.ending)),
                Mark::Added => picks.added.then_some((line.text.as_str(), line.ending)),
                Mark::Removed => (!picks.removed).then_some((line.text.as_str(), line.ending)),
                Mark::Suggested => {
                    let text = if picks.suggested { &line.text } else { line.current.as_ref().unwrap_or(&line.text) };

                    Some((text.as_str(), line.ending))
                }
            })
            .collect();

        assemble(&kept, self.marked, self.closed, self.ending)
    }

    #[cfg(feature = "mods")]
    pub fn apply(&self, picks: Picks) -> Result<(), String> {
        self.written(picks, |path| fs::read(path).map(Arc::from), |path, body| fs::write(path, body))
    }

    pub fn apply_in(&self, vfs: &Vfs, picks: Picks) -> Result<(), String> {
        self.written(picks, |path| vfs.read(path), |path, body| vfs.write(path, body.as_bytes()))
    }

    fn written(&self, picks: Picks, load: impl Fn(&Path) -> io::Result<Arc<[u8]>>, store: impl Fn(&Path, &str) -> io::Result<()>) -> Result<(), String> {
        let current = load(&self.path).map_err(|err| {
            error!(path = %self.path.display(), "Failed to read the table before updating it: {}", err);
            err.to_string()
        })?;

        if stamp(&current) != self.stamp {
            warn!(path = %self.path.display(), "The table changed after it was compared, nothing written");
            return Err("The file changed on disk".to_string());
        }

        store(&self.path, &self.merged(picks)).map_err(|err| {
            error!(path = %self.path.display(), "Failed to write the updated table: {}", err);
            err.to_string()
        })?;

        debug!(path = %self.path.display(), added = picks.added, suggested = picks.suggested, removed = picks.removed, "Updated a mod table");

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audit(ours: &str, vanilla: &str) -> Audit {
        compare("table.csv", Path::new("table.csv"), ours.as_bytes(), vanilla.as_bytes()).expect("both are text")
    }

    const OURS: &str = "1,1,\r\n9,9,\r\n3,3,\r\n8,8,8,";
    const VANILLA: &str = "1,1,0,\n2,2,0,\n3,3,0,\n";

    // The safe path: the game's new column lands on every row and the modded cells stay,
    // while the row the game never had is left where it is.
    #[test]
    fn the_safe_picks_only_ever_add() {
        let found = audit(OURS, VANILLA);

        assert_eq!(found.tally, Tally { added: 0, suggested: 3, removed: 1 });
        assert_eq!(found.merged(Picks::SAFE), "1,1,0,\r\n9,9,0,\r\n3,3,0,\r\n8,8,8,");
    }

    #[test]
    fn nothing_picked_writes_the_file_back_as_it_was() {
        assert_eq!(audit(OURS, VANILLA).merged(Picks::default()), OURS);
        assert_eq!(audit("\u{feff}1,1\n2,2\n", "1,1\n2,2\n3,3\n").merged(Picks::default()), "\u{feff}1,1\n2,2\n");
    }

    #[test]
    fn each_pick_only_touches_its_own_lines() {
        let found = audit("1,1\n7,7\n", "1,1,0\n");

        assert_eq!(found.tally, Tally { added: 0, suggested: 1, removed: 1 });
        assert_eq!(found.merged(Picks { removed: true, ..Picks::default() }), "1,1\n");
        assert_eq!(found.merged(Picks { suggested: true, ..Picks::default() }), "1,1,0\n7,7\n");
    }

    // A file with no line break at its end keeps that after rows are added under it.
    #[test]
    fn added_rows_follow_the_file_own_line_endings() {
        let found = audit("1,1\r\n2,2", "1,1\n2,2\n3,3\n4,4\n");

        assert_eq!(found.tally, Tally { added: 2, suggested: 0, removed: 0 });
        assert_eq!(found.merged(Picks::SAFE), "1,1\r\n2,2\r\n3,3\r\n4,4");
    }

    #[test]
    fn far_away_lines_are_folded_into_a_gap() {
        let ours: String = (0..20).map(|at| format!("{at},{at}\n")).collect();
        let vanilla = format!("{ours}20,20\n");
        let found = audit(&ours, &vanilla);

        assert_eq!(
            found.shown(2),
            [
                Shown::Gap { hidden: 18 },
                Shown::Line { number: 19, mark: Mark::Kept, text: "18,18" },
                Shown::Line { number: 20, mark: Mark::Kept, text: "19,19" },
                Shown::Line { number: 21, mark: Mark::Added, text: "20,20" },
            ]
        );
    }
}

