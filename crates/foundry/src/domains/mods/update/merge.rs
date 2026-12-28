use std::fmt;
#[cfg(feature = "mods")]
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tracing::{debug, error, warn};

use crate::common::system::architecture;
#[cfg(feature = "mods")]
use crate::common::system::architecture::Workspace;
#[cfg(feature = "mods")]
use crate::common::files::solid;
#[cfg(feature = "mods")]
use crate::domains::import::engine::keys;
#[cfg(feature = "mods")]
use crate::domains::mods::import::extract;
#[cfg(feature = "mods")]
use crate::domains::mods::{adopt_as, permit};
use crate::domains::mods::{lodge, ICON, METADATA};
use crate::Vfs;

use super::align::{self, Step};
use super::row::Row;
use super::{assemble, separator, split, stamp, table, unmarked, BREAK, MARK};

#[cfg(feature = "mods")]
const WORKSPACE: &str = "merge";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Mine,
    Theirs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Cell,
    Row,
    Column,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Cell {
    mine: Option<String>,
    theirs: Option<String>,
    pick: Side,
    clash: bool,
}

impl Cell {
    fn differs(&self) -> bool {
        self.mine != self.theirs
    }

    fn picked(&self) -> Option<&str> {
        match self.pick {
            Side::Mine => self.mine.as_deref(),
            Side::Theirs => self.theirs.as_deref(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pair {
    cells: Vec<Cell>,
    mine: String,
    theirs: String,
    separator: Option<char>,
    closed: bool,
    rest: String,
}

impl Pair {
    fn settled(&self, side: Side) -> bool {
        self.cells.iter().filter(|cell| cell.differs()).all(|cell| cell.pick == side)
    }

    fn text(&self) -> String {
        if self.settled(Side::Mine) {
            return self.mine.clone();
        }

        if self.settled(Side::Theirs) {
            return self.theirs.clone();
        }

        let Some(separator) = self.separator else {
            return self.cells.first().and_then(Cell::picked).unwrap_or_default().to_owned();
        };

        let mut text = String::with_capacity(self.mine.len().max(self.theirs.len()));

        for (at, cell) in self.cells.iter().filter_map(Cell::picked).enumerate() {
            if at > 0 {
                text.push(separator);
            }

            text.push_str(cell);
        }

        if self.closed {
            text.push(separator);
        }

        text.push_str(&self.rest);
        text
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Same(String),
    Only { side: Side, text: String, kept: bool },
    Pair(Pair),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    kind: Kind,
    ending: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub column: Option<usize>,
    pub picked: bool,
    pub clash: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Gap { hidden: usize },
    Same { number: usize, text: String },
    Only { row: usize, number: Option<usize>, side: Side, text: String, kept: bool },
    Pair { row: usize, number: Option<usize>, side: Side, pieces: Vec<Piece> },
}

#[derive(Debug, Clone)]
pub struct Merge {
    pub name: String,
    pub clashes: usize,
    path: PathBuf,
    theirs: PathBuf,
    lines: Vec<Line>,
    stamp: u64,
    marked: bool,
    closed: bool,
    ending: &'static str,
}

#[derive(Debug, Clone)]
pub struct Whole {
    pub name: String,
    pub mine: u64,
    pub theirs: u64,
    path: PathBuf,
    source: PathBuf,
    stamp: u64,
}

#[derive(Debug, Clone)]
pub enum Conflict {
    Table(Merge),
    Whole(Whole),
}

impl Conflict {
    pub fn name(&self) -> &str {
        match self {
            Self::Table(merge) => &merge.name,
            Self::Whole(whole) => &whole.name,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    mine: PathBuf,
    theirs: PathBuf,
    game: Option<PathBuf>,
}

pub struct Session {
    pub entries: Vec<Entry>,
    pub added: usize,
    pub same: usize,
    pub failed: usize,
    #[cfg(feature = "mods")]
    _work: Option<Workspace>,
}

impl fmt::Debug for Session {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Session")
            .field("entries", &self.entries.len())
            .field("added", &self.added)
            .field("same", &self.same)
            .field("failed", &self.failed)
            .finish()
    }
}

fn paired(steps: &[Step], count: usize) -> Vec<Option<usize>> {
    let mut found = vec![None; count];

    for step in steps {
        if let Step::Both(ours, base) = step {
            found[*ours] = Some(*base);
        }
    }

    found
}

fn weigh(mine: Option<&str>, theirs: Option<&str>, base: Option<&str>) -> (Side, bool) {
    match (mine, theirs) {
        (Some(mine), Some(theirs)) if mine == theirs => (Side::Mine, false),
        (Some(mine), Some(theirs)) => match base {
            Some(base) if base == theirs => (Side::Mine, false),
            Some(base) if base == mine => (Side::Theirs, false),
            _ => (Side::Mine, true),
        },
        (None, Some(_)) => (Side::Theirs, false),
        _ => (Side::Mine, false),
    }
}

fn pair(mine: &Row<'_>, theirs: &Row<'_>, base: Option<&Row<'_>>, separator: Option<char>) -> Pair {
    let width = mine.cells.len().max(theirs.cells.len());

    let cells: Vec<Cell> = (0..width)
        .map(|at| {
            let ours = mine.cells.get(at).copied();
            let other = theirs.cells.get(at).copied();
            let (pick, clash) = weigh(ours, other, base.and_then(|base| base.cells.get(at).copied()));

            Cell { mine: ours.map(str::to_owned), theirs: other.map(str::to_owned), pick, clash }
        })
        .collect();

    if separator.is_some() && cells.iter().any(Cell::differs) {
        return Pair {
            cells,
            mine: mine.text.to_owned(),
            theirs: theirs.text.to_owned(),
            separator,
            closed: mine.closed,
            rest: mine.rest.to_owned(),
        };
    }

    let (pick, clash) = weigh(Some(mine.text), Some(theirs.text), base.map(|base| base.text));

    Pair {
        cells: vec![Cell { mine: Some(mine.text.to_owned()), theirs: Some(theirs.text.to_owned()), pick, clash }],
        mine: mine.text.to_owned(),
        theirs: theirs.text.to_owned(),
        separator: None,
        closed: false,
        rest: String::new(),
    }
}

fn rows<'a>(lines: &[(&'a str, &'static str)], separator: Option<char>) -> Vec<Row<'a>> {
    lines.iter().map(|(line, _)| Row::read(line, separator)).collect()
}

fn build(name: &str, path: &Path, source: &Path, ours: &[u8], theirs: &[u8], base: Option<&[u8]>) -> Option<Merge> {
    let (Ok(ours_text), Ok(theirs_text)) = (std::str::from_utf8(ours), std::str::from_utf8(theirs)) else {
        debug!(file = name, "A table that is not text can only be taken whole");
        return None;
    };

    let base_text = base.and_then(|base| std::str::from_utf8(base).ok());

    let marked = ours_text.starts_with(MARK);
    let ours_lines = split(unmarked(ours_text));
    let theirs_lines = split(unmarked(theirs_text));
    let base_lines = base_text.map(|text| split(unmarked(text)));

    let separator = match base_text {
        Some(base) => separator(name, base, ours_text),
        None => separator(name, ours_text, theirs_text),
    };

    let ours_rows = rows(&ours_lines, separator);
    let theirs_rows = rows(&theirs_lines, separator);
    let base_rows = base_lines.as_deref().map(|lines| rows(lines, separator));

    let ours_base = base_rows.as_ref().map(|base| paired(&align::align(&ours_rows, base), ours_rows.len()));
    let theirs_base = base_rows.as_ref().map(|base| paired(&align::align(&theirs_rows, base), theirs_rows.len()));

    let ending = ours_lines
        .iter()
        .chain(&theirs_lines)
        .map(|(_, ending)| *ending)
        .find(|ending| !ending.is_empty())
        .unwrap_or(BREAK);

    let closed = ours_lines.last().map_or_else(
        || theirs_lines.last().is_some_and(|(_, ending)| !ending.is_empty()),
        |(_, ending)| !ending.is_empty(),
    );

    let lines: Vec<Line> = align::align(&ours_rows, &theirs_rows)
        .into_iter()
        .map(|step| match step {
            Step::Both(mine, other) if ours_rows[mine].same(&theirs_rows[other]) => {
                Line { kind: Kind::Same(ours_rows[mine].text.to_owned()), ending: ours_lines[mine].1 }
            }
            Step::Both(mine, other) => {
                let anchor = ours_base
                    .as_ref()
                    .and_then(|found| found[mine])
                    .or_else(|| theirs_base.as_ref().and_then(|found| found[other]));
                let base = anchor.and_then(|at| base_rows.as_ref().and_then(|rows| rows.get(at)));

                Line { kind: Kind::Pair(pair(&ours_rows[mine], &theirs_rows[other], base, separator)), ending: ours_lines[mine].1 }
            }
            Step::Ours(mine) => {
                Line { kind: Kind::Only { side: Side::Mine, text: ours_rows[mine].text.to_owned(), kept: true }, ending: ours_lines[mine].1 }
            }
            Step::Theirs(other) => {
                Line { kind: Kind::Only { side: Side::Theirs, text: theirs_rows[other].text.to_owned(), kept: true }, ending }
            }
        })
        .collect();

    let clashes = lines
        .iter()
        .map(|line| match &line.kind {
            Kind::Pair(pair) => pair.cells.iter().filter(|cell| cell.clash).count(),
            _ => 0,
        })
        .sum();

    Some(Merge {
        name: name.to_owned(),
        clashes,
        path: path.to_path_buf(),
        theirs: source.to_path_buf(),
        lines,
        stamp: stamp(ours),
        marked,
        closed,
        ending,
    })
}

fn pieces(pair: &Pair, side: Side) -> Vec<Piece> {
    let mut found: Vec<Piece> = Vec::new();
    let mut run = String::new();
    let mut first = true;

    for (column, cell) in pair.cells.iter().enumerate() {
        let Some(text) = (match side {
            Side::Mine => cell.mine.as_deref(),
            Side::Theirs => cell.theirs.as_deref(),
        }) else {
            continue;
        };

        if !first && let Some(separator) = pair.separator {
            run.push(separator);
        }

        first = false;

        if !cell.differs() {
            run.push_str(text);
            continue;
        }

        if !run.is_empty() {
            found.push(Piece { text: std::mem::take(&mut run), column: None, picked: false, clash: false });
        }

        found.push(Piece { text: text.to_owned(), column: Some(column), picked: cell.pick == side, clash: cell.clash });
    }

    if !run.is_empty() {
        found.push(Piece { text: run, column: None, picked: false, clash: false });
    }

    found
}

impl Merge {
    pub fn shown(&self, context: usize) -> Vec<Shown> {
        let mut near = vec![false; self.lines.len()];

        for (at, line) in self.lines.iter().enumerate() {
            if matches!(line.kind, Kind::Same(_)) {
                continue;
            }

            let from = at.saturating_sub(context);
            let until = (at + context + 1).min(self.lines.len());

            near[from..until].fill(true);
        }

        let mut shown = Vec::new();
        let mut hidden = 0;
        let mut number = 0;

        for (row, line) in self.lines.iter().enumerate() {
            let ours = !matches!(line.kind, Kind::Only { side: Side::Theirs, .. });

            if ours {
                number += 1;
            }

            if !near[row] {
                hidden += 1;
                continue;
            }

            if hidden > 0 {
                shown.push(Shown::Gap { hidden });
                hidden = 0;
            }

            match &line.kind {
                Kind::Same(text) => shown.push(Shown::Same { number, text: text.clone() }),
                Kind::Only { side, text, kept } => {
                    shown.push(Shown::Only { row, number: ours.then_some(number), side: *side, text: text.clone(), kept: *kept });
                }
                Kind::Pair(pair) => {
                    shown.push(Shown::Pair { row, number: Some(number), side: Side::Mine, pieces: pieces(pair, Side::Mine) });
                    shown.push(Shown::Pair { row, number: None, side: Side::Theirs, pieces: pieces(pair, Side::Theirs) });
                }
            }
        }

        if hidden > 0 {
            shown.push(Shown::Gap { hidden });
        }

        shown
    }

    pub fn pick(&mut self, row: usize, column: usize, side: Side, reach: Reach) {
        let tabular = |pair: &Pair| pair.separator.is_some();

        match reach {
            Reach::Cell => {
                if let Some(Kind::Pair(pair)) = self.lines.get_mut(row).map(|line| &mut line.kind)
                    && let Some(cell) = pair.cells.get_mut(column).filter(|cell| cell.differs())
                {
                    cell.pick = side;
                }
            }
            Reach::Row => {
                if let Some(Kind::Pair(pair)) = self.lines.get_mut(row).map(|line| &mut line.kind) {
                    pair.cells.iter_mut().filter(|cell| cell.differs()).for_each(|cell| cell.pick = side);
                }
            }
            Reach::Column => {
                let whole = matches!(self.lines.get(row).map(|line| &line.kind), Some(Kind::Pair(pair)) if !tabular(pair));

                if whole {
                    return self.pick(row, column, side, Reach::Row);
                }

                for line in &mut self.lines {
                    if let Kind::Pair(pair) = &mut line.kind
                        && tabular(pair)
                        && let Some(cell) = pair.cells.get_mut(column).filter(|cell| cell.differs())
                    {
                        cell.pick = side;
                    }
                }
            }
        }
    }

    pub fn flip(&mut self, row: usize) {
        if let Some(Kind::Only { kept, .. }) = self.lines.get_mut(row).map(|line| &mut line.kind) {
            *kept = !*kept;
        }
    }

    pub fn take(&mut self, side: Side) {
        for line in &mut self.lines {
            match &mut line.kind {
                Kind::Same(_) => {}
                Kind::Only { side: held, kept, .. } => *kept = *held == side,
                Kind::Pair(pair) => pair.cells.iter_mut().filter(|cell| cell.differs()).for_each(|cell| cell.pick = side),
            }
        }
    }

    pub fn whole(&self, side: Side) -> bool {
        self.lines.iter().all(|line| match &line.kind {
            Kind::Same(_) => true,
            Kind::Only { side: held, kept, .. } => *kept == (*held == side),
            Kind::Pair(pair) => pair.settled(side),
        })
    }

    fn merged(&self) -> String {
        let texts: Vec<(String, &'static str)> = self
            .lines
            .iter()
            .filter_map(|line| match &line.kind {
                Kind::Same(text) => Some((text.clone(), line.ending)),
                Kind::Only { text, kept, .. } => kept.then(|| (text.clone(), line.ending)),
                Kind::Pair(pair) => Some((pair.text(), line.ending)),
            })
            .collect();

        let kept: Vec<(&str, &'static str)> = texts.iter().map(|(text, ending)| (text.as_str(), *ending)).collect();

        assemble(&kept, self.marked, self.closed, self.ending)
    }

    #[cfg(feature = "mods")]
    pub fn apply(&self) -> Result<bool, String> {
        let load = |path: &Path| fs::read(path).map(Arc::from);

        self.written(load, load, |path, body| fs::write(path, body))
    }

    pub fn apply_in(&self, vfs: &Vfs, staged: &Vfs) -> Result<bool, String> {
        self.written(|path| vfs.read(path), |path| staged.read(path), |path, body| vfs.write(path, body))
    }

    fn written(
        &self,
        load: impl Fn(&Path) -> io::Result<Arc<[u8]>>,
        incoming: impl Fn(&Path) -> io::Result<Arc<[u8]>>,
        store: impl Fn(&Path, &[u8]) -> io::Result<()>,
    ) -> Result<bool, String> {
        let current = load(&self.path).map_err(|err| {
            error!(path = %self.path.display(), "Failed to read the table before merging it: {}", err);
            err.to_string()
        })?;

        if stamp(&current) != self.stamp {
            warn!(path = %self.path.display(), "The table changed after it was compared, nothing written");
            return Err("The file changed on disk".to_string());
        }

        if self.whole(Side::Mine) {
            return Ok(false);
        }

        let merged: Arc<[u8]> = match self.whole(Side::Theirs) {
            true => incoming(&self.theirs).map_err(|err| {
                error!(path = %self.theirs.display(), "Failed to read the incoming table: {}", err);
                err.to_string()
            })?,
            false => Arc::from(self.merged().into_bytes()),
        };

        if merged == current {
            return Ok(false);
        }

        store(&self.path, &merged).map_err(|err| {
            error!(path = %self.path.display(), "Failed to write the merged table: {}", err);
            err.to_string()
        })?;

        debug!(path = %self.path.display(), "Merged a mod table");

        Ok(true)
    }
}

impl Whole {
    #[cfg(feature = "mods")]
    pub fn take(&self) -> Result<(), String> {
        self.taken(|path| fs::read(path).map(Arc::from), || fs::copy(&self.source, &self.path).map(|_| ()))
    }

    pub fn take_in(&self, vfs: &Vfs, staged: &Vfs) -> Result<(), String> {
        self.taken(|path| vfs.read(path), || vfs.write(&self.path, &staged.read(&self.source)?))
    }

    fn taken(&self, load: impl Fn(&Path) -> io::Result<Arc<[u8]>>, replace: impl FnOnce() -> io::Result<()>) -> Result<(), String> {
        let current = load(&self.path).map_err(|err| {
            error!(path = %self.path.display(), "Failed to read the file before replacing it: {}", err);
            err.to_string()
        })?;

        if stamp(&current) != self.stamp {
            warn!(path = %self.path.display(), "The file changed after it was compared, nothing written");
            return Err("The file changed on disk".to_string());
        }

        replace().map_err(|err| {
            error!(path = %self.path.display(), "Failed to replace a file with the incoming one: {}", err);
            err.to_string()
        })?;

        debug!(path = %self.path.display(), "Took the incoming file whole");

        Ok(())
    }
}

fn own(name: &str) -> bool {
    name == ICON || name == METADATA
}

pub fn open_in(vfs: &Vfs, mod_name: &str, staged: &Vfs, staged_key: &str) -> Result<Session, String> {
    let mut names: Vec<Box<str>> = staged.keys(staged_key).into_iter().filter(|name| !own(name)).collect();

    names.sort();

    let mut entries = Vec::new();
    let (mut added, mut same, mut failed) = (0, 0, 0);

    for name in names {
        let Some(theirs) = staged.rooted(staged_key, &name) else {
            continue;
        };

        let Some(mine) = vfs.rooted(mod_name, &name) else {
            match staged.read(&theirs).and_then(|bytes| lodge(vfs, mod_name, &name, &bytes)) {
                Ok(_) => added += 1,
                Err(err) => {
                    error!(mod_name, file = %name, "Failed to copy a new file into the mod: {}", err);
                    failed += 1;
                }
            }

            continue;
        };

        match vfs.read(&mine).and_then(|ours| staged.read(&theirs).map(|other| ours == other)) {
            Ok(true) => same += 1,
            Ok(false) => entries.push(Entry { game: vfs.rooted(architecture::GAME, &name), name: String::from(name), mine, theirs }),
            Err(err) => {
                error!(mod_name, file = %name, "Failed to compare a file with the incoming one: {}", err);
                failed += 1;
            }
        }
    }

    debug!(mod_name, added, same, differing = entries.len(), failed, "Opened a mod to merge");

    Ok(Session {
        entries,
        added,
        same,
        failed,
        #[cfg(feature = "mods")]
        _work: None,
    })
}

#[cfg(feature = "mods")]
pub fn open(vfs: &Vfs, mod_name: &str, archive: &Path, enforce_validation: bool) -> Result<Session, String> {
    let work = Workspace::claim(WORKSPACE).map_err(|err| {
        error!("Failed to prepare the work folder for a merge: {}", err);
        format!("Could not prepare the work folder: {err}")
    })?;

    let log = |line: String| debug!(archive = %archive.display(), "{}", line);
    permit(&log)?;

    match solid::sniff(archive) {
        true => extract::run_solid(archive, work.path(), &log, enforce_validation),
        false => keys::verify(enforce_validation, &log).and_then(|user_keys| extract::run_archive(archive, work.path(), &log, &user_keys)),
    }
    .inspect_err(|reason| error!(archive = %archive.display(), "Failed to open the mod to merge: {}", reason))?;

    let Some(staged_key) = work.path().file_name().and_then(|name| name.to_str()) else {
        return Err("The work folder has no name".to_string());
    };

    let staged = Vfs::detached();

    staged.create(work.path()).map_err(|err| {
        error!(archive = %archive.display(), "Failed to index the mod to merge: {}", err);
        err.to_string()
    })?;

    let root = Path::new(architecture::MODS).join(mod_name);
    let held = Vfs::detached();

    held.create(root.as_path()).map_err(|err| {
        error!(mod_name, "Failed to index the mod: {}", err);
        err.to_string()
    })?;

    let mut names: Vec<Box<str>> = staged.keys(staged_key).into_iter().filter(|name| !own(name)).collect();

    names.sort();

    let mut entries = Vec::new();
    let (mut added, mut same, mut failed) = (0, 0, 0);

    for name in names {
        let Some(theirs) = staged.rooted(staged_key, &name) else {
            continue;
        };

        let Some(mine) = held.rooted(mod_name, &name) else {
            match adopt_as(mod_name, &theirs, &name) {
                Ok(_) => added += 1,
                Err(err) => {
                    error!(mod_name, file = %name, "Failed to copy a new file into the mod: {}", err);
                    failed += 1;
                }
            }

            continue;
        };

        match fs::read(&mine).and_then(|ours| fs::read(&theirs).map(|other| ours == other)) {
            Ok(true) => same += 1,
            Ok(false) => entries.push(Entry { game: vfs.rooted(architecture::GAME, &name), name: String::from(name), mine, theirs }),
            Err(err) => {
                error!(mod_name, file = %name, "Failed to compare a file with the incoming one: {}", err);
                failed += 1;
            }
        }
    }

    debug!(mod_name, added, same, differing = entries.len(), failed, "Opened a mod to merge");

    Ok(Session { entries, added, same, failed, _work: Some(work) })
}

#[cfg(feature = "mods")]
pub fn compare(entry: &Entry) -> Result<Option<Conflict>, String> {
    let load = |path: &Path| fs::read(path).map(Arc::from);

    compared(entry, load, load)
}

pub fn compare_in(vfs: &Vfs, staged: &Vfs, entry: &Entry) -> Result<Option<Conflict>, String> {
    compared(entry, |path| vfs.read(path), |path| staged.read(path))
}

fn compared(entry: &Entry, load: impl Fn(&Path) -> io::Result<Arc<[u8]>>, incoming: impl Fn(&Path) -> io::Result<Arc<[u8]>>) -> Result<Option<Conflict>, String> {
    let heard = |read: io::Result<Arc<[u8]>>, path: &Path| {
        read.map_err(|err| {
            warn!(path = %path.display(), "Failed to read a file to merge: {}", err);
            err.to_string()
        })
    };

    let ours = heard(load(&entry.mine), &entry.mine)?;
    let theirs = heard(incoming(&entry.theirs), &entry.theirs)?;

    if ours == theirs {
        return Ok(None);
    }

    let base = entry.game.as_deref().and_then(|path| load(path).ok());

    let merge = table(&entry.name)
        .then(|| build(&entry.name, &entry.mine, &entry.theirs, &ours, &theirs, base.as_deref()))
        .flatten();

    Ok(Some(merge.map_or_else(
        || {
            Conflict::Whole(Whole {
                name: entry.name.clone(),
                mine: ours.len() as u64,
                theirs: theirs.len() as u64,
                path: entry.mine.clone(),
                source: entry.theirs.clone(),
                stamp: stamp(&ours),
            })
        },
        Conflict::Table,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge(ours: &str, theirs: &str, base: Option<&str>) -> Merge {
        build("table.csv", Path::new("table.csv"), Path::new("theirs.csv"), ours.as_bytes(), theirs.as_bytes(), base.map(str::as_bytes))
            .expect("both are text")
    }

    const BASE: &str = "1,1,1\n2,2,2\n3,3,3\n";

    // Two mods that changed different cells of the game's table come together on their own,
    // and nothing is flagged because the game's file says who changed what.
    #[test]
    fn changes_that_do_not_touch_each_other_merge_by_themselves() {
        let found = merge("1,9,1\n2,2,2\n3,3,3\n", "1,1,1\n2,2,8\n3,3,3\n", Some(BASE));

        assert_eq!(found.clashes, 0);
        assert_eq!(found.merged(), "1,9,1\n2,2,8\n3,3,3\n");

        let both = merge("1,9,1\n2,2,2\n3,3,3\n", "1,1,7\n2,2,2\n3,3,3\n", Some(BASE));

        assert_eq!(both.clashes, 0);
        assert_eq!(both.merged(), "1,9,7\n2,2,2\n3,3,3\n");
    }

    // The same cell changed two ways is the only thing that needs a person, and it stays mine until picked.
    #[test]
    fn the_same_cell_changed_twice_is_a_clash_that_stays_mine() {
        let mut found = merge("1,9,1\n2,2,2\n", "1,5,1\n2,2,2\n", Some("1,1,1\n2,2,2\n"));

        assert_eq!(found.clashes, 1);
        assert_eq!(found.merged(), "1,9,1\n2,2,2\n");

        found.pick(0, 1, Side::Theirs, Reach::Cell);

        assert_eq!(found.merged(), "1,5,1\n2,2,2\n");
    }

    // With no game file to compare against, every difference is a clash.
    #[test]
    fn a_table_the_game_does_not_have_clashes_on_every_difference() {
        let found = merge("1,9,1\n", "1,5,2\n", None);

        assert_eq!(found.clashes, 2);
        assert_eq!(found.merged(), "1,9,1\n");
    }

    #[test]
    fn a_pick_reaches_a_cell_a_row_or_a_column() {
        let ours = "a,b,c\nd,e,f\ng,h,i\n";
        let theirs = "A,B,c\nD,E,f\ng,h,I\n";

        let mut cell = merge(ours, theirs, None);
        cell.pick(0, 0, Side::Theirs, Reach::Cell);
        assert_eq!(cell.merged(), "A,b,c\nd,e,f\ng,h,i\n");

        let mut row = merge(ours, theirs, None);
        row.pick(1, 0, Side::Theirs, Reach::Row);
        assert_eq!(row.merged(), "a,b,c\nD,E,f\ng,h,i\n");

        let mut column = merge(ours, theirs, None);
        column.pick(0, 1, Side::Theirs, Reach::Column);
        assert_eq!(column.merged(), "a,B,c\nd,E,f\ng,h,i\n");
    }

    // Rows only one mod has are both kept until one is switched off.
    #[test]
    fn rows_only_one_side_has_are_kept_until_dropped() {
        let mut found = merge("1,1\n2,2\n7,7\n", "0,0\n1,1\n2,2\n", Some("1,1\n2,2\n"));

        assert_eq!(found.merged(), "0,0\n1,1\n2,2\n7,7\n");
        assert_eq!(found.clashes, 0);

        found.flip(0);
        assert_eq!(found.merged(), "1,1\n2,2\n7,7\n");

        found.flip(3);
        assert_eq!(found.merged(), "1,1\n2,2\n");
    }

    // Choosing a whole file never rebuilds it, so the bytes are the file's own.
    #[test]
    fn a_whole_side_is_recognized_so_its_file_can_be_used_as_it_is() {
        let mut found = merge("1,9,1\r\n2,2\r\n", "1,5,1\n2,2\n3,3\n", None);

        assert!(!found.whole(Side::Mine) && !found.whole(Side::Theirs));

        found.take(Side::Theirs);
        assert!(found.whole(Side::Theirs));

        found.take(Side::Mine);
        assert!(found.whole(Side::Mine));
        assert_eq!(found.merged(), "1,9,1\r\n2,2\r\n");
    }

    // A row that only differs in its comment has no cell to pick, so it is picked as one piece.
    #[test]
    fn a_row_that_differs_outside_its_cells_is_picked_whole() {
        let mut found = merge("1,2,//mine\n", "1,2,//theirs\n", None);

        assert_eq!(found.clashes, 1);

        found.pick(0, 0, Side::Theirs, Reach::Column);

        assert_eq!(found.merged(), "1,2,//theirs\n");
    }

    #[test]
    fn a_pair_is_shown_as_both_rows_with_only_the_changed_cells_to_pick() {
        let found = merge("1,9,1\n", "1,5,1\n", Some("1,1,1\n"));
        let shown = found.shown(3);

        assert_eq!(shown.len(), 2);

        let Shown::Pair { side: Side::Mine, pieces, number: Some(1), .. } = &shown[0] else {
            panic!("the first line is mine");
        };

        let texts: Vec<(&str, Option<usize>, bool)> = pieces.iter().map(|piece| (piece.text.as_str(), piece.column, piece.picked)).collect();

        assert_eq!(texts, [("1,", None, false), ("9", Some(1), true), (",1", None, false)]);
        assert!(matches!(&shown[1], Shown::Pair { side: Side::Theirs, number: None, .. }));
    }
    struct Shelves(std::sync::Mutex<std::collections::HashMap<(String, String), Vec<u8>>>);

    impl crate::Loader for Shelves {
        fn load(&self, name: &str) -> Option<Arc<[u8]>> {
            self.load_in("mod", name).or_else(|| self.load_in("game", name))
        }

        fn load_in(&self, mount: &str, name: &str) -> Option<Arc<[u8]>> {
            self.0.lock().expect("shelves").get(&(mount.to_owned(), name.to_owned())).map(|bytes| Arc::from(bytes.as_slice()))
        }
    }

    impl crate::Scribe for Shelves {
        fn write(&self, mount: &str, name: &str, bytes: &[u8]) -> io::Result<()> {
            self.0.lock().expect("shelves").insert((mount.to_owned(), name.to_owned()), bytes.to_vec());

            Ok(())
        }

        fn remove(&self, mount: &str, name: &str) -> io::Result<()> {
            self.0.lock().expect("shelves").remove(&(mount.to_owned(), name.to_owned()));

            Ok(())
        }
    }

    // The site has no folders: the mod, the game and the incoming mod are all mounts whose bytes
    // someone else holds. A merge and an append have to read and write through them alone.
    #[test]
    fn a_mounted_mod_merges_and_appends_with_no_disk() {
        use crate::Lazy;

        let files: [(&str, &str, &str); 9] = [
            ("game", "unit.csv", "1,1,1\n2,2,2\n3,3,3\n"),
            ("game", "grow.csv", "1,1\n2,2\n3,3\n"),
            ("mod", "unit.csv", "1,9,1\n2,2,2\n3,3,3\n"),
            ("mod", "grow.csv", "1,1\n"),
            ("mod", "art.png", "mine"),
            ("mod", "same.csv", "x"),
            ("guest", "unit.csv", "1,1,1\n2,2,8\n3,3,3\n"),
            ("guest", "art.png", "theirs"),
            ("guest", "same.csv", "x"),
        ];
        let shelves = Arc::new(Shelves(std::sync::Mutex::new(files.iter().map(|(mount, name, body)| (((*mount).to_owned(), (*name).to_owned()), body.as_bytes().to_vec())).collect())));

        shelves.0.lock().expect("shelves").insert(("guest".to_owned(), "new.csv".to_owned()), b"fresh".to_vec());

        let names = |mount: &str| -> Vec<Box<str>> { shelves.0.lock().expect("shelves").keys().filter(|(held, _)| held == mount).map(|(_, name)| Box::from(name.as_str())).collect() };
        let vfs = Vfs::with_priority(&[]);
        let guest = Vfs::with_priority(&[]);

        vfs.create(Lazy { key: "game", names: names("game"), withheld: Vec::new() }).expect("game");
        vfs.create(Lazy { key: "mod", names: names("mod"), withheld: Vec::new() }).expect("mod");
        guest.create(Lazy { key: "guest", names: names("guest"), withheld: Vec::new() }).expect("guest");
        vfs.install(Arc::clone(&shelves) as Arc<dyn crate::Loader>);
        vfs.inscribe(Arc::clone(&shelves) as Arc<dyn crate::Scribe>);
        guest.install(Arc::clone(&shelves) as Arc<dyn crate::Loader>);

        let session = open_in(&vfs, "mod", &guest, "guest").expect("opened");
        let held = |mount: &str, name: &str| shelves.0.lock().expect("shelves").get(&(mount.to_owned(), name.to_owned())).map(|bytes| String::from_utf8_lossy(bytes).into_owned());

        assert_eq!((session.added, session.same, session.failed, session.entries.len()), (1, 1, 0, 2));
        assert_eq!(held("mod", "new.csv").as_deref(), Some("fresh"));

        for entry in &session.entries {
            match compare_in(&vfs, &guest, entry).expect("compared").expect("differs") {
                Conflict::Table(table) => assert!(table.apply_in(&vfs, &guest).expect("merged")),
                Conflict::Whole(whole) => whole.take_in(&vfs, &guest).expect("taken"),
            }
        }

        assert_eq!(held("mod", "unit.csv").as_deref(), Some("1,9,1\n2,2,8\n3,3,3\n"));
        assert_eq!(held("mod", "art.png").as_deref(), Some("theirs"));
        assert_eq!(held("game", "unit.csv").as_deref(), Some("1,1,1\n2,2,2\n3,3,3\n"));

        let summary = super::super::append(&vfs, "mod", &std::collections::HashSet::new()).expect("appended");

        assert_eq!((summary.files, summary.added, summary.failed), (1, 2, 0));
        assert_eq!(held("mod", "grow.csv").as_deref(), Some("1,1\n2,2\n3,3\n"));
    }

}
