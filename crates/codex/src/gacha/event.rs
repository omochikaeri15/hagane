use std::array;
use std::str::Split;

use serde::{Deserialize, Serialize};

use crate::common::{cell_value, declared_rows, file};

use super::roll::{Banner, TIERS, UBER};

const OPEN: &str = "[start]";
const CLOSE: &str = "[end]";
const SEPARATOR: char = '\t';
const RARE: i32 = 1;
const COLLAB: i32 = 4;
const STEP_UP: i32 = 4;
const DAYS_IN_MONTH: usize = 31;
const TIME_SCALE: i64 = 10_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierRate {
    pub rate: i32,
    pub guaranteed: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventWindow {
    pub dates: Option<[i32; 4]>,
    pub days: Vec<i32>,
    pub weekdays: i32,
    pub hours: Vec<[i32; 2]>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventSet {
    pub id: i32,
    pub price: i32,
    pub progress: i32,
    pub flags: i32,
    pub tiers: [TierRate; TIERS],
    pub message: String,
    pub collab: Option<[String; 2]>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventEntry {
    pub start_date: i32,
    pub start_time: i32,
    pub end_date: i32,
    pub end_time: i32,
    pub min_version: i32,
    pub max_version: i32,
    pub platform: i32,
    pub windows: Vec<EventWindow>,
    pub kind: i32,
    pub sets: Vec<EventSet>,
    pub rest: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventGatya {
    pub entries: Vec<EventEntry>,
    pub unread: Vec<String>,
}

impl EventGatya {
    pub fn parse<B: AsRef<[u8]>>(bytes: B) -> Self {
        parse_inner(bytes.as_ref())
    }

    pub fn rows(bytes: &[u8]) -> Vec<String> {
        let text = file::scrub(bytes);

        text.lines()
            .map(|line| line.trim_end_matches('\r'))
            .skip_while(|line| line.trim() != OPEN)
            .skip(1)
            .take_while(|line| line.trim() != CLOSE)
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned)
            .collect()
    }

    pub fn wrap<'a>(rows: impl IntoIterator<Item = &'a str>) -> String {
        let mut text = String::from(OPEN);

        for row in rows {
            text.push('\n');
            text.push_str(row);
        }

        text.push('\n');
        text.push_str(CLOSE);
        text.push('\n');
        text
    }
}

impl EventEntry {
    pub fn read(row: &str) -> Option<Self> {
        entry(row)
    }

    pub fn is_rare(&self) -> bool {
        self.kind == RARE
    }

    pub fn starts(&self) -> i64 {
        i64::from(self.start_date) * TIME_SCALE + i64::from(self.start_time)
    }

    pub fn ends(&self) -> i64 {
        i64::from(self.end_date) * TIME_SCALE + i64::from(self.end_time)
    }
}

impl EventSet {
    pub fn rates(&self) -> [u32; TIERS] {
        array::from_fn(|tier| u32::try_from(self.tiers[tier].rate).unwrap_or(0))
    }

    pub fn guaranteed_tier(&self) -> Option<usize> {
        self.tiers.iter().position(|tier| tier.guaranteed != 0)
    }

    pub fn is_step_up(&self) -> bool {
        self.flags & STEP_UP != 0
    }

    pub fn banner(&self, units: impl IntoIterator<Item = u32>, tier: impl Fn(u32) -> Option<usize>) -> Banner {
        let stepped = self.guaranteed_tier().is_none() && self.is_step_up();
        let guaranteed = self.guaranteed_tier().or(stepped.then_some(UBER));

        Banner { step_up: stepped, ..Banner::new(self.rates(), guaranteed, units, tier) }
    }
}

struct Cells<'a> {
    cells: Split<'a, char>,
}

impl<'a> Cells<'a> {
    fn number(&mut self) -> Option<i32> {
        self.cells.next().map(cell_value)
    }

    fn text(&mut self) -> Option<String> {
        self.cells.next().map(str::to_owned)
    }

    fn count(&mut self) -> Option<usize> {
        self.number().and_then(declared_rows)
    }
}

fn window(cells: &mut Cells<'_>) -> Option<EventWindow> {
    let dated = cells.number()? != 0;
    let dates = if dated { Some([cells.number()?, cells.number()?, cells.number()?, cells.number()?]) } else { None };

    let day_count = cells.count()?.min(DAYS_IN_MONTH);
    let days = (0..day_count).map(|_| cells.number()).collect::<Option<Vec<_>>>()?;

    let weekdays = cells.number()?;

    let hour_count = cells.count()?;
    let hours = (0..hour_count).map(|_| Some([cells.number()?, cells.number()?])).collect::<Option<Vec<_>>>()?;

    Some(EventWindow { dates, days, weekdays, hours })
}

fn set(cells: &mut Cells<'_>, kind: i32) -> Option<EventSet> {
    let id = cells.number()?;
    let price = cells.number()?;
    let progress = cells.number()?;
    let flags = cells.number()?;

    let mut tiers: [TierRate; TIERS] = Default::default();

    for tier in &mut tiers {
        *tier = TierRate { rate: cells.number()?, guaranteed: cells.number()? };
    }

    let message = cells.text()?;
    let collab = if kind == COLLAB { Some([cells.text()?, cells.text()?]) } else { None };

    Some(EventSet { id, price, progress, flags, tiers, message, collab })
}

fn entry(line: &str) -> Option<EventEntry> {
    let mut cells = Cells { cells: line.split(SEPARATOR) };

    let start_date = cells.number()?;
    let start_time = cells.number()?;
    let end_date = cells.number()?;
    let end_time = cells.number()?;
    let min_version = cells.number()?;
    let max_version = cells.number()?;
    let platform = cells.number()?;

    let window_count = cells.count()?;
    let windows = (0..window_count).map(|_| window(&mut cells)).collect::<Option<Vec<_>>>()?;

    let kind = cells.number()?;
    let set_count = cells.count()?;
    let sets = (0..set_count).map(|_| set(&mut cells, kind)).collect::<Option<Vec<_>>>()?;

    let rest = cells.cells.map(str::to_owned).collect();

    Some(EventEntry { start_date, start_time, end_date, end_time, min_version, max_version, platform, windows, kind, sets, rest })
}

fn parse_inner(bytes: &[u8]) -> EventGatya {
    let mut parsed = EventGatya::default();

    for row in EventGatya::rows(bytes) {
        match EventEntry::read(&row) {
            Some(read) => parsed.entries.push(read),
            None => parsed.unread.push(row),
        }
    }

    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    const RARE_ROW: &str = "20261120\t1100\t20261204\t1059\t150000\t999999\t0\t1\t0\t0\t0\t0\t1\t1\t1081\t150\t0\t0\t0\t0\t7000\t0\t2500\t0\t500\t1\t0\t0\tCollab Capsules";

    #[test]
    fn a_rare_row_lands_field_for_field() {
        let parsed = EventGatya::parse(EventGatya::wrap([RARE_ROW]));

        assert!(parsed.unread.is_empty());

        let entry = &parsed.entries[0];
        assert_eq!((entry.start_date, entry.start_time, entry.end_date, entry.end_time), (20261120, 1100, 20261204, 1059));
        assert_eq!(entry.windows, [EventWindow::default()]);
        assert!(entry.is_rare());

        let set = &entry.sets[0];
        assert_eq!(set.id, 1081);
        assert_eq!(set.rates(), [0, 7000, 2500, 500, 0]);
        assert_eq!(set.guaranteed_tier(), Some(3));
        assert_eq!(set.message, "Collab Capsules");
        assert!(entry.rest.is_empty());
    }

    #[test]
    fn a_short_row_is_kept_as_unread() {
        let parsed = EventGatya::parse(EventGatya::wrap(["20261120\t1100\t20261204"]));

        assert!(parsed.entries.is_empty());
        assert_eq!(parsed.unread.len(), 1);
    }

    // A collab row carries two extra strings per set.
    #[test]
    fn collab_sets_read_their_extra_strings() {
        let row = "20261120\t1100\t20261204\t1059\t150000\t999999\t0\t0\t4\t1\t900\t150\t0\t0\t0\t0\t7000\t0\t2500\t0\t500\t0\t0\t0\tTitle\tA\tB\t7";
        let parsed = EventGatya::parse(EventGatya::wrap([row]));

        let entry = &parsed.entries[0];
        assert_eq!(entry.sets[0].collab, Some(["A".to_owned(), "B".to_owned()]));
        assert_eq!(entry.rest, ["7"]);
    }
}
