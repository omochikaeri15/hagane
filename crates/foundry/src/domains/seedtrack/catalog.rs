use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, Timelike};
use codex::gacha::{Banner, GatyaDataSet, GatyaOption};
use tracing::{debug, warn};

use crate::common::game::region::Region;
use crate::Vfs;

use super::{events, file_code};

const POOL: &str = "GatyaDataSetR1";
const OPTIONS: &str = "GatyaData_Option_SetR";
const TIME_SCALE: i64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    Future,
    Present,
    Past,
}

impl Section {
    pub const ALL: [Self; 3] = [Self::Future, Self::Present, Self::Past];

    fn of(starts: i64, ends: i64, now: i64) -> Self {
        if starts > now {
            Self::Future
        } else if ends > now {
            Self::Present
        } else {
            Self::Past
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Special {
    Platinum,
    Legend,
}

#[derive(Clone, Debug)]
pub struct Listing {
    pub set: u32,
    pub message: String,
    pub starts: i64,
    pub ends: i64,
    pub section: Section,
    pub special: Option<Special>,
    pub tickets: bool,
    pub banner: Banner,
    pub image: Option<PathBuf>,
}

pub fn moment(stamp: i64) -> String {
    format!("{} {:02}:{:02}", day(stamp), stamp % TIME_SCALE / 100, stamp % 100)
}

pub fn day(stamp: i64) -> String {
    let date = stamp / TIME_SCALE;

    format!("{:04}-{:02}-{:02}", date / 10_000, date / 100 % 100, date % 100)
}

impl Listing {
    pub fn name(&self) -> String {
        let trimmed = self.message.trim();

        if trimmed.is_empty() { format!("Set {}", self.set) } else { trimmed.to_owned() }
    }

    pub fn range(&self) -> String {
        format!("{} to {}", day(self.starts), day(self.ends))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub listings: Vec<Listing>,
}

fn located(vfs: &Vfs, names: &[String]) -> Option<PathBuf> {
    names.iter().find_map(|name| vfs.locate(name))
}

fn table(vfs: &Vfs, region: Region, stem: &str, extension: &str) -> Option<(PathBuf, Arc<[u8]>)> {
    let path = located(vfs, &[format!("{stem}_{}.{extension}", file_code(region)), format!("{stem}.{extension}")])?;
    let bytes = vfs.read(&path).map_err(|err| warn!("{} could not be read: {}", path.display(), err)).ok()?;

    Some((path, bytes))
}

fn pool(vfs: &Vfs, region: Region) -> Option<GatyaDataSet> {
    let (path, bytes) = table(vfs, region, POOL, "csv")?;

    GatyaDataSet::parse(&bytes[..]).map_err(|err| warn!("{} could not be parsed: {}", path.display(), err)).ok()
}

fn options(vfs: &Vfs, region: Region) -> HashMap<i32, GatyaOption> {
    let Some((path, bytes)) = table(vfs, region, OPTIONS, "tsv") else {
        return HashMap::new();
    };

    let Ok(rows) = GatyaOption::parse(&bytes[..]).map_err(|err| warn!("{} could not be parsed: {}", path.display(), err)) else {
        return HashMap::new();
    };

    rows.into_iter().map(|row| (row.set_id, row)).collect()
}

fn special(row: &GatyaOption) -> Option<Special> {
    if row.is_platinum() {
        Some(Special::Platinum)
    } else if row.is_legend() {
        Some(Special::Legend)
    } else {
        None
    }
}

fn image(vfs: &Vfs, region: Region, art: i32) -> Option<PathBuf> {
    let plain = format!("gatya_bnr{art:02}.png");

    located(vfs, &[format!("gatya_bnr{art:02}_{}.png", file_code(region)), plain.clone()]).or_else(|| vfs.find(&plain))
}

impl Catalog {
    pub fn build(vfs: &Vfs, region: Region, tier: impl Fn(u32) -> Option<usize>, now: i64) -> Self {
        let (Some(events), Some(pool)) = (events::load(region), pool(vfs, region)) else {
            return Self::default();
        };

        let options = options(vfs, region);

        let mut offered: Vec<_> = events
            .entries
            .iter()
            .filter(|entry| entry.is_rare())
            .flat_map(|entry| entry.sets.iter().map(move |set| (entry, set)))
            .filter_map(|(entry, set)| Some((u32::try_from(set.id).ok()?, entry, set)))
            .collect();

        offered.sort_by_key(|(id, entry, _)| (*id, entry.starts(), entry.ends(), Reverse(entry.max_version)));
        offered.dedup_by_key(|(id, entry, _)| (*id, entry.starts(), entry.ends()));

        let mut listings: Vec<Listing> = offered
            .into_iter()
            .filter_map(|(id, entry, set)| {
                let units: Vec<u32> = pool.pool(id as usize).collect();

                if units.is_empty() {
                    debug!(set = id, "A banner from the event list has no pool in the game data");
                    return None;
                }

                Some(Listing {
                    set: id,
                    message: set.message.clone(),
                    starts: entry.starts(),
                    ends: entry.ends(),
                    section: Section::of(entry.starts(), entry.ends(), now),
                    special: options.get(&set.id).and_then(special),
                    tickets: options.get(&set.id).is_some_and(GatyaOption::takes_rare_ticket),
                    banner: set.banner(units, &tier),
                    image: image(vfs, region, options.get(&set.id).map_or(set.id, GatyaOption::art)),
                })
            })
            .collect();

        listings.sort_by_key(|listing| (listing.section, listing.special.is_none(), listing.special, Reverse(listing.starts), listing.set));

        let mut seen = HashSet::new();
        listings.retain(|listing| listing.special.is_none_or(|special| seen.insert((listing.section, special))));

        Self { listings }
    }
}

pub fn now() -> i64 {
    stamp(Local::now().naive_local())
}

pub fn calendar(stamp: i64) -> (i32, u32, u32) {
    let date = stamp / TIME_SCALE;

    (i32::try_from(date / 10_000).unwrap_or(0), u32::try_from(date / 100 % 100).unwrap_or(1), u32::try_from(date % 100).unwrap_or(1))
}

pub fn days_in(year: i32, month: u32) -> u32 {
    let next = if month >= 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1) } else { NaiveDate::from_ymd_opt(year, month + 1, 1) };

    next.and_then(|first| first.pred_opt()).map_or(28, |last| last.day())
}

pub fn date_stamp(typed: &str, closing: bool) -> Option<i64> {
    let mut parts = typed.trim().split('-').map(|part| part.parse::<u32>().ok());
    let (Some(Some(year)), Some(Some(month)), Some(Some(day)), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return None;
    };

    let date = NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day)?;
    let at = if closing { date.and_hms_opt(23, 59, 0)? } else { date.and_hms_opt(0, 0, 0)? };

    Some(stamp(at))
}

fn stamp(at: NaiveDateTime) -> i64 {
    let date = i64::from(at.year()) * 10_000 + i64::from(at.month()) * 100 + i64::from(at.day());

    date * TIME_SCALE + i64::from(at.hour()) * 100 + i64::from(at.minute())
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    #[test]
    fn a_local_time_becomes_the_event_files_stamp() {
        let at = NaiveDate::from_ymd_opt(2026, 11, 27).and_then(|day| day.and_hms_opt(10, 59, 30)).unwrap();

        assert_eq!(stamp(at), 202_611_271_059);
    }

    #[test]
    fn a_typed_date_opens_at_midnight_and_closes_at_its_last_minute() {
        assert_eq!(date_stamp("2026-12-09", false), Some(202_612_090_000));
        assert_eq!(date_stamp("2026-12-09", true), Some(202_612_092_359));
        assert_eq!(date_stamp("2026-13-01", false), None);
    }

    #[test]
    fn a_stamp_splits_into_its_calendar_day() {
        assert_eq!(calendar(202_612_091_100), (2026, 12, 9));
        assert_eq!(days_in(2028, 2), 29);
        assert_eq!(days_in(2026, 12), 31);
    }
}
