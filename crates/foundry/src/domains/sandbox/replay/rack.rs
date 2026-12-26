use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::domains::settings::SavedBcvName;

use super::{BUNDLE_STEM, NEW_FOLDER, Save, clean_name, copy_name, location_title, matches};

const SEPARATOR: char = '/';
const GUIDE_LEVELS: u16 = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Racked {
    pub id: u32,
    pub path: String,
    pub bundle: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rack {
    folders: Vec<String>,
    replays: Vec<Racked>,
    issued: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RackRow {
    pub path: String,
    pub name: String,
    pub id: Option<u32>,
    pub depth: u16,
    pub folder: bool,
    pub expanded: bool,
    pub parent: Option<usize>,
    pub trunks: u64,
    pub last: bool,
    pub first: bool,
}

pub fn parent_of(path: &str) -> &str {
    path.rsplit_once(SEPARATOR).map_or("", |(parent, _)| parent)
}

pub fn name_of(path: &str) -> &str {
    path.rsplit_once(SEPARATOR).map_or(path, |(_, name)| name)
}

fn joined(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_owned() } else { format!("{folder}{SEPARATOR}{name}") }
}

fn within(path: &str, folder: &str) -> bool {
    folder.is_empty() || path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with(SEPARATOR))
}

fn depth_of(path: &str) -> usize {
    if path.is_empty() { 0 } else { path.split(SEPARATOR).count() }
}

pub fn rebased(path: &str, old: &str, fresh: &str) -> Option<String> {
    let rest = path.strip_prefix(old).filter(|rest| rest.is_empty() || rest.starts_with(SEPARATOR))?;

    Some(format!("{fresh}{rest}"))
}

fn sort_key(path: &str) -> String {
    name_of(path).to_lowercase()
}

impl Rack {
    pub fn replays(&self) -> &[Racked] {
        &self.replays
    }

    pub fn holds_folder(&self, path: &str) -> bool {
        path.is_empty() || self.folders.iter().any(|folder| folder == path)
    }

    pub fn find(&self, path: &str) -> Option<&Racked> {
        self.replays.iter().find(|replay| replay.path == path)
    }

    pub fn held(&self, id: u32) -> Option<&Racked> {
        self.replays.iter().find(|replay| replay.id == id)
    }

    fn taken(&self, folder: &str, name: &str, but: Option<&str>) -> bool {
        let clashes = |path: &str| parent_of(path) == folder && name_of(path).eq_ignore_ascii_case(name) && but != Some(path);

        self.folders.iter().any(|path| clashes(path)) || self.replays.iter().any(|replay| clashes(&replay.path))
    }

    fn free(&self, folder: &str, name: &str) -> String {
        (1usize..).map(|copy| copy_name(name, copy)).find(|named| !self.taken(folder, named, None)).unwrap_or_else(|| name.to_owned())
    }

    pub fn room(&self, folder: &str, limit: Option<usize>) -> usize {
        limit.map_or(usize::MAX, |limit| limit.saturating_sub(depth_of(folder)))
    }

    pub fn levels(&self, path: &str) -> usize {
        if !self.folders.iter().any(|folder| folder == path) {
            return 0;
        }

        1 + self.folders.iter().filter(|folder| parent_of(folder) == path).map(|folder| self.levels(folder)).max().unwrap_or(0)
    }

    pub fn takes(&self, folder: &str, item: &str, limit: Option<usize>) -> bool {
        self.levels(item) <= self.room(folder, limit)
    }

    pub fn create_folder(&mut self, parent: &str, limit: Option<usize>) -> Result<String, String> {
        if !self.holds_folder(parent) {
            return Err(format!("{parent} is not a replay folder"));
        }

        if self.room(parent, limit) == 0 {
            return Err(format!("{parent} is as deep as replay folders go"));
        }

        let folder = joined(parent, &self.free(parent, NEW_FOLDER));

        self.folders.push(folder.clone());

        Ok(folder)
    }

    fn relocate(&mut self, old: &str, fresh: &str) {
        for folder in &mut self.folders {
            if let Some(moved) = rebased(folder, old, fresh) {
                *folder = moved;
            }
        }

        for replay in &mut self.replays {
            if let Some(moved) = rebased(&replay.path, old, fresh) {
                replay.path = moved;
            }
        }
    }

    fn known(&self, path: &str) -> bool {
        self.find(path).is_some() || self.folders.iter().any(|held| held == path)
    }

    pub fn move_into(&mut self, item: &str, folder: &str, limit: Option<usize>) -> Option<String> {
        if !self.known(item) || !self.holds_folder(folder) || parent_of(item) == folder || (!folder.is_empty() && within(folder, item)) || !self.takes(folder, item, limit) {
            return None;
        }

        let target = joined(folder, &self.free(folder, name_of(item)));

        self.relocate(item, &target);

        Some(target)
    }

    pub fn rename(&mut self, path: &str, name: &str) -> Option<String> {
        let clean = clean_name(name);
        let clean = clean.trim();
        let folder = parent_of(path);

        if !self.known(path) || clean.is_empty() || clean == name_of(path) || self.taken(folder, clean, Some(path)) {
            return None;
        }

        let target = joined(folder, clean);

        self.relocate(path, &target);

        Some(target)
    }

    pub fn shelve(&mut self, folder: &str, name: &str, bundle: bool) -> Racked {
        let folder = if self.holds_folder(folder) { folder } else { "" };
        let clean = clean_name(name);
        let clean = if clean.trim().is_empty() { BUNDLE_STEM } else { clean.trim() };
        let racked = Racked { id: self.issued, path: joined(folder, &self.free(folder, clean)), bundle };

        self.issued += 1;
        self.replays.push(racked.clone());

        racked
    }

    pub fn saved_name(&self, naming: SavedBcvName, save: &Save) -> String {
        let numbered = || (1usize..).map(|number| format!("{BUNDLE_STEM}{number}")).find(|named| !self.taken("", named, None)).unwrap_or_else(|| BUNDLE_STEM.to_owned());

        match naming {
            SavedBcvName::Replay => numbered(),
            SavedBcvName::Location => location_title(save).unwrap_or_else(numbered),
        }
    }

    pub fn remove(&mut self, path: &str) -> Vec<u32> {
        if path.is_empty() {
            return Vec::new();
        }

        let gone: Vec<u32> = self.replays.iter().filter(|replay| within(&replay.path, path)).map(|replay| replay.id).collect();

        self.replays.retain(|replay| !within(&replay.path, path));
        self.folders.retain(|folder| !within(folder, path));

        gone
    }

    pub fn count(&self, folder: &str) -> usize {
        self.replays.iter().filter(|replay| within(parent_of(&replay.path), folder)).count()
    }

    fn any(&self, folder: &str, query: &str) -> bool {
        self.replays.iter().any(|replay| within(parent_of(&replay.path), folder) && matches(name_of(&replay.path), query))
    }

    pub fn rows(&self, expanded: &HashSet<String>, query: &str) -> Vec<RackRow> {
        let mut rows = Vec::new();

        self.walk("", 0, None, expanded, query.trim(), &mut rows);
        trace(&mut rows);
        rows
    }

    fn walk(&self, dir: &str, depth: u16, parent: Option<usize>, expanded: &HashSet<String>, query: &str, rows: &mut Vec<RackRow>) {
        let mut folders: Vec<&String> = self.folders.iter().filter(|folder| parent_of(folder) == dir).collect();
        let mut replays: Vec<&Racked> = self.replays.iter().filter(|replay| parent_of(&replay.path) == dir).collect();

        folders.sort_by_key(|folder| sort_key(folder));
        replays.sort_by_key(|replay| sort_key(&replay.path));

        for folder in folders {
            if !query.is_empty() && !self.any(folder, query) {
                continue;
            }

            let open = expanded.contains(folder);
            let at = rows.len();

            rows.push(RackRow { path: folder.clone(), name: name_of(folder).to_owned(), id: None, depth, folder: true, expanded: open, parent, trunks: 0, last: false, first: false });

            if open {
                self.walk(folder, depth + 1, Some(at), expanded, query, rows);
            }
        }

        for replay in replays {
            let name = name_of(&replay.path);

            if matches(name, query) {
                rows.push(RackRow { path: replay.path.clone(), name: name.to_owned(), id: Some(replay.id), depth, folder: false, expanded: false, parent, trunks: 0, last: false, first: false });
            }
        }
    }
}

fn trace(rows: &mut [RackRow]) {
    let mut open = 0u64;

    for index in (0..rows.len()).rev() {
        let depth = rows[index].depth;
        let above = index.checked_sub(1).map(|previous| rows[previous].depth);
        let bit = 1u64 << depth.min(GUIDE_LEVELS - 1);

        rows[index].trunks = open >> 1 & (bit - 1);
        rows[index].last = open & bit == 0;
        rows[index].first = above.is_some_and(|above| above + 1 == depth);
        open = open & (bit - 1) | bit;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stocked() -> Rack {
        let mut rack = Rack::default();
        let sharks = rack.create_folder("", None).unwrap();
        let sharks = rack.rename(&sharks, "Sharks").unwrap();
        let deep = rack.create_folder(&sharks, None).unwrap();
        let deep = rack.rename(&deep, "Deep").unwrap();

        rack.create_folder("", None).map(|empty| rack.rename(&empty, "Empty")).unwrap();
        rack.shelve("", "Top", false);
        rack.shelve(&sharks, "Great", false);
        rack.shelve(&deep, "Hammer", true);

        rack
    }

    fn names(rows: &[RackRow]) -> Vec<&str> {
        rows.iter().map(|row| row.name.as_str()).collect()
    }

    // Folders come first and only open ones show what they hold, as the apps' replay list does.
    #[test]
    fn rows_list_folders_first_and_open_ones_deeper() {
        let rack = stocked();
        let shut = rack.rows(&HashSet::new(), "");
        let open = rack.rows(&HashSet::from(["Sharks".to_owned(), "Sharks/Deep".to_owned()]), "");

        assert_eq!(names(&shut), ["Empty", "Sharks", "Top"]);
        assert_eq!(names(&open), ["Empty", "Sharks", "Deep", "Hammer", "Great", "Top"]);
        assert_eq!(open.iter().map(|row| row.depth).collect::<Vec<_>>(), [0, 0, 1, 2, 1, 0]);
        assert_eq!(open[3].parent, Some(2));
        assert_eq!(open[3].id, Some(2));
        assert!(open[2].first && !open[4].first);
    }

    #[test]
    fn a_search_keeps_the_folders_that_lead_to_a_match() {
        let rack = stocked();
        let found = rack.rows(&HashSet::from(["Sharks".to_owned(), "Sharks/Deep".to_owned()]), " hAm ");

        assert_eq!(names(&found), ["Sharks", "Deep", "Hammer"]);
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let mut rack = stocked();

        assert_eq!(rack.shelve("", "top", false).path, "top2");
        assert_eq!(rack.shelve("Sharks", "Top", false).path, "Sharks/Top");
        assert_eq!(rack.shelve("Gone", "<>", false).path, "Replay");
        assert_eq!(rack.create_folder("", None).unwrap(), "New Folder");
        assert_eq!(rack.create_folder("", None).unwrap(), "New Folder2");
        assert_eq!(rack.replays().iter().map(|replay| replay.id).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_move_carries_everything_inside_and_never_into_itself() {
        let mut rack = stocked();

        assert_eq!(rack.move_into("Sharks", "Sharks/Deep", None), None);
        assert_eq!(rack.move_into("Top", "", None), None);
        assert_eq!(rack.move_into("Sharks", "Empty", None).as_deref(), Some("Empty/Sharks"));
        assert!(rack.find("Empty/Sharks/Deep/Hammer").is_some() && rack.holds_folder("Empty/Sharks/Deep"));
        assert_eq!(rack.move_into("Top", "Empty/Sharks", None).as_deref(), Some("Empty/Sharks/Top"));
        assert_eq!(rack.count("Empty"), 3);
        assert_eq!(rack.count(""), 3);
    }

    // The phone layout stops at four folders deep, as the mobile app does.
    #[test]
    fn a_limit_stops_folders_from_going_deeper() {
        let mut rack = stocked();

        assert!(rack.create_folder("Sharks/Deep", Some(2)).is_err());
        assert!(rack.create_folder("Sharks/Deep", Some(3)).is_ok());
        assert_eq!(rack.move_into("Sharks", "Empty", Some(2)), None);
        assert!(rack.move_into("Top", "Sharks/Deep", Some(2)).is_some());
    }

    #[test]
    fn a_rename_keeps_names_apart_and_follows_what_is_inside() {
        let mut rack = stocked();

        assert_eq!(rack.rename("Sharks", "empty"), None);
        assert_eq!(rack.rename("Sharks", "  "), None);
        assert_eq!(rack.rename("Sharks", "sharks").as_deref(), Some("sharks"));
        assert_eq!(rack.rename("sharks", "Rays?").as_deref(), Some("Rays"));
        assert!(rack.find("Rays/Deep/Hammer").is_some());
        assert_eq!(rack.rename("Top", "Peak").as_deref(), Some("Peak"));
        assert_eq!(rack.rename("Top", "Summit"), None);
        assert_eq!(rack.move_into("Top", "Empty", None), None);
        assert_eq!(rack.held(0).map(|replay| replay.path.as_str()), Some("Peak"));
    }

    #[test]
    fn removing_a_folder_hands_back_every_replay_inside() {
        let mut rack = stocked();

        assert_eq!(rack.remove("Sharks"), [1, 2]);
        assert_eq!(rack.remove("Top"), [0]);
        assert!(rack.remove("").is_empty());
        assert!(!rack.holds_folder("Sharks/Deep") && rack.holds_folder("Empty"));
    }

    #[test]
    fn a_saved_replay_is_numbered_or_named_after_its_stage() {
        let mut rack = Rack::default();
        let mut save = Save::default();

        assert_eq!(rack.saved_name(SavedBcvName::Replay, &save), "Replay1");
        rack.shelve("", "Replay1", false);
        assert_eq!(rack.saved_name(SavedBcvName::Replay, &save), "Replay2");
        assert_eq!(rack.saved_name(SavedBcvName::Location, &save), "Map 0 - Stage 1");

        save.setup.stage.map_name = "Korea".to_owned();
        save.setup.stage.stage_name = "What?".to_owned();
        assert_eq!(rack.saved_name(SavedBcvName::Location, &save), "Korea - What");
    }
}
