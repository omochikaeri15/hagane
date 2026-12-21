use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::warn;

use super::cards::{Card, day};

const FILE: &str = "alive.json";
const PARTIAL: &str = "alive.json.partial";
pub(crate) const TICK: Duration = Duration::from_secs(5);
const FROZEN: u64 = 20;
const SETTLE: u64 = 60;
const WORTH: u64 = 60;
const DAY: u64 = 86_400;
const UNITS: [(u64, &str); 4] = [(DAY, "day"), (3_600, "hour"), (60, "minute"), (1, "second")];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Cause {
    Lost,
    Froze,
    Restarted,
    Unlisted,
}

impl Cause {
    fn told(self) -> &'static str {
        match self {
            Cause::Lost => "I lost my connection to Discord.",
            Cause::Froze => "My server froze, so I lost my connection to Discord.",
            Cause::Restarted => "I was restarted.",
            Cause::Unlisted => "My whitelist couldn't be read, so I turned every server away.",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Outage {
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) cause: Cause,
}

impl Outage {
    pub(crate) fn card(&self) -> Card {
        let style = if self.end - self.start >= DAY { 'f' } else { 't' };
        let lines = [
            format!("- Offline for **{}**, from <t:{}:{style}> to <t:{}:{style}>.", lasted(self.end - self.start), self.start, self.end),
            format!("- {}", self.cause.told()),
            "- If I didn't answer you in that time, ask again.".to_owned(),
        ];

        Card { description: format!("## Back Online\n\nDowntime:\n{}", lines.join("\n")), footer: format!("Outage Date: {}", day(self.start)) }
    }
}

pub(crate) fn lasted(seconds: u64) -> String {
    let mut left = seconds;
    let counted: Vec<(u64, &str)> = UNITS
        .iter()
        .map(|(size, name)| {
            let count = left / size;

            left %= size;
            (count, *name)
        })
        .skip_while(|(count, _)| *count == 0)
        .take(2)
        .filter(|(count, _)| *count > 0)
        .collect();

    counted.iter().map(|(count, name)| format!("{count} {name}{}", if *count == 1 { "" } else { "s" })).collect::<Vec<String>>().join(" ")
}

#[derive(Debug)]
struct Pending {
    start: u64,
    cause: Cause,
    back: Option<u64>,
}

#[derive(Debug)]
pub(crate) struct Watch {
    fine: u64,
    last: u64,
    pending: Option<Pending>,
}

impl Watch {
    pub(crate) fn new(now: u64, stopped: Option<u64>) -> Self {
        Self { fine: now, last: now, pending: stopped.map(|start| Pending { start, cause: Cause::Restarted, back: None }) }
    }

    pub(crate) fn fine(&self) -> u64 {
        self.fine
    }

    fn begin(&mut self, start: u64, cause: Cause) {
        let pending = self.pending.get_or_insert(Pending { start, cause, back: None });

        pending.start = pending.start.min(start);
        pending.cause = pending.cause.max(cause);
        pending.back = None;
    }

    pub(crate) fn tick(&mut self, now: u64, connected: bool, listed: bool) -> Option<Outage> {
        let last = std::mem::replace(&mut self.last, now);

        if now.saturating_sub(last) >= FROZEN {
            self.begin(last, Cause::Froze);
        }

        if let Some(cause) = [(!connected, Cause::Lost), (!listed, Cause::Unlisted)].into_iter().filter(|(down, _)| *down).map(|(_, cause)| cause).max() {
            self.begin(self.fine, cause);
            return None;
        }

        self.fine = now;

        let pending = self.pending.as_mut()?;
        let back = *pending.back.get_or_insert(now);

        if now.saturating_sub(back) < SETTLE {
            return None;
        }

        let pending = self.pending.take()?;

        (back.saturating_sub(pending.start) >= WORTH).then_some(Outage { start: pending.start, end: back, cause: pending.cause })
    }
}

#[derive(Serialize, Deserialize)]
struct Alive {
    fine: u64,
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

pub(crate) fn stopped() -> Option<u64> {
    let bytes = fs::read(FILE).ok()?;

    serde_json::from_slice::<Alive>(&bytes).map(|alive| alive.fine).inspect_err(|err| warn!("The last moment I was online could not be read: {}", err)).ok()
}

pub(crate) fn remember(fine: u64) -> Result<(), String> {
    let bytes = serde_json::to_vec(&Alive { fine }).map_err(|err| err.to_string())?;

    fs::write(PARTIAL, bytes).and_then(|()| fs::rename(PARTIAL, FILE)).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticked(watch: &mut Watch, from: u64, to: u64, connected: bool) -> Vec<Outage> {
        (from..=to).step_by(5).filter_map(|now| watch.tick(now, connected, true)).collect()
    }

    // The night of 2026-12-20: the server stops for 51 seconds, the connection drops a little later, and only one notice comes of it.
    #[test]
    fn a_freeze_and_the_drop_after_it_are_one_outage() {
        let mut watch = Watch::new(1_000, None);

        assert!(ticked(&mut watch, 1_005, 1_100, true).is_empty());
        assert_eq!(watch.tick(1_151, true, true), None, "the first tick after the freeze");
        assert!(ticked(&mut watch, 1_156, 1_171, true).is_empty());
        assert!(ticked(&mut watch, 1_176, 1_256, false).is_empty());
        assert_eq!(ticked(&mut watch, 1_261, 1_400, true), [Outage { start: 1_100, end: 1_261, cause: Cause::Froze }]);
        assert!(ticked(&mut watch, 1_405, 1_600, true).is_empty(), "it is told once");
    }

    // A reconnect that is over in under a minute is not news, and a restart counts from the last moment saved before it.
    #[test]
    fn short_drops_pass_and_restarts_count_from_the_last_save() {
        let mut watch = Watch::new(1_000, None);

        assert!(ticked(&mut watch, 1_005, 1_040, false).is_empty());
        assert!(ticked(&mut watch, 1_045, 1_300, true).is_empty());

        let mut restarted = Watch::new(5_000, Some(4_700));

        assert_eq!(ticked(&mut restarted, 5_005, 5_100, true), [Outage { start: 4_700, end: 5_005, cause: Cause::Restarted }]);

        let mut deployed = Watch::new(5_000, Some(4_994));

        assert!(ticked(&mut deployed, 5_005, 5_200, true).is_empty(), "a deploy is a few seconds");
    }

    // A whitelist that can't be read turns every server away, so the time until it can be is an outage too, even across a restart.
    #[test]
    fn an_unreadable_whitelist_counts_as_offline() {
        let mut watch = Watch::new(5_000, Some(4_990));
        let unlisted: Vec<Outage> = (5_005..=5_200).step_by(5).filter_map(|now| watch.tick(now, true, false)).collect();

        assert!(unlisted.is_empty());
        assert_eq!(ticked(&mut watch, 5_205, 5_300, true), [Outage { start: 4_990, end: 5_205, cause: Cause::Unlisted }]);
    }

    #[test]
    fn the_status_notice_reads_as_agreed() {
        let card = Outage { start: 1_797_810_180, end: 1_797_810_315, cause: Cause::Froze }.card();
        let expected = [
            "## Back Online",
            "",
            "Downtime:",
            "- Offline for **2 minutes 15 seconds**, from <t:1797810180:t> to <t:1797810315:t>.",
            "- My server froze, so I lost my connection to Discord.",
            "- If I didn't answer you in that time, ask again.",
        ];

        assert_eq!((card.description.as_str(), card.footer.as_str()), (expected.join("\n").as_str(), "Outage Date: 2026-12-20"));
        assert_eq!((lasted(60), lasted(61), lasted(3_840), lasted(3_600 * 51 + 5)), ("1 minute".to_owned(), "1 minute 1 second".to_owned(), "1 hour 4 minutes".to_owned(), "2 days 3 hours".to_owned()));
        assert!(Outage { start: 0, end: DAY, cause: Cause::Restarted }.card().description.contains("from <t:0:f> to <t:86400:f>"));
    }
}
