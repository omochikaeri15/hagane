const EVERY: &[Front] = &[Front::Desktop, Front::Mobile, Front::Website];
const WEBSITE: &[Front] = &[Front::Website];

const SHOWN_ON: &[Front] = EVERY;
const TITLE: &str = "Hagane 1st Anniversary!";
const EXPIRES: Option<Date> = Some((2027, 1, 1));
const TRACK: Option<&str> = Some("005.ogg");
const LINES: &[Line] = &[
    (EVERY, "Hagane turned 1 year old on 25/12/2026!"),
    (EVERY, "A track from Cat Game has been chosen to celebrate! Feel free to play it with the Music button in the bottom right."),
    (WEBSITE, "The website has gotten a **major** update due to the occasion; this website can now be used to **create mods!** Assuming Hagane is given the proper information required to do so, that is. Aside from that, \"Studio\" has been ported over from another client, allowing desktop users to additionally **create animations** within the website as well!"),
    (EVERY, "I would also like to dedicate this section to thanking the OGs and playtesters for Hagane, whom I will not name; you know who you are, and I appreciate you going through the struggle of an app that works basically through miracle so other newer users can start with a smooth and pristine experience."),
    (EVERY, "Happy mod making!"),
];

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
const BOLD: &str = "**";

pub const ACKNOWLEDGE_LABEL: &str = "Acknowledge";
pub const NOTE: &str = "\u{266A}";

pub type Date = (i32, u32, u32);
pub type Line = (&'static [Front], &'static str);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Front {
    Desktop,
    Mobile,
    Website,
}

#[derive(Clone, Copy)]
pub struct Notice {
    pub front: Front,
    pub shown_on: &'static [Front],
    pub title: &'static str,
    pub lines: &'static [Line],
    pub expires: Option<Date>,
    pub track: Option<&'static str>,
}

pub const fn on(front: Front) -> Notice {
    Notice { front, shown_on: SHOWN_ON, title: TITLE, lines: LINES, expires: EXPIRES, track: TRACK }
}

impl Notice {
    pub fn paragraphs(&self) -> impl Iterator<Item = &'static str> + use<> {
        let front = self.front;
        let shown = self.shown_on.contains(&front);

        self.lines.iter().filter(move |(fronts, words)| shown && fronts.contains(&front) && !words.trim().is_empty()).map(|(_, words)| *words)
    }

    pub fn hash(&self) -> String {
        let mixed = std::iter::once(self.title)
            .chain(self.paragraphs())
            .flat_map(|part| part.bytes().chain([0]))
            .fold(FNV_OFFSET, |held, byte| (held ^ u64::from(byte)).wrapping_mul(FNV_PRIME));

        format!("{mixed:016x}")
    }

    pub fn lapsed(&self, today: Date) -> bool {
        self.expires.is_some_and(|last| today >= last)
    }

    pub fn due(&self, today: Date, acknowledged: &[String]) -> bool {
        self.paragraphs().next().is_some() && !self.lapsed(today) && !acknowledged.contains(&self.hash())
    }
}

pub fn spans(line: &str) -> Vec<(bool, &str)> {
    line.split(BOLD).enumerate().filter(|(_, held)| !held.is_empty()).map(|(at, held)| (at % 2 == 1, held)).collect()
}

pub fn plain(line: &str) -> String {
    line.split(BOLD).collect()
}

#[cfg(any(feature = "mods", feature = "seedtrack"))]
pub fn today() -> Date {
    use chrono::Datelike;

    let now = chrono::Local::now();

    (now.year(), now.month(), now.day())
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPS: &[Front] = &[Front::Desktop, Front::Mobile];

    fn sample(front: Front) -> Notice {
        Notice { front, shown_on: EVERY, title: "T", lines: &[(EVERY, "one"), (WEBSITE, "two"), (APPS, "three")], expires: Some((2027, 1, 1)), track: None }
    }

    #[test]
    fn bold_marks_split_a_line_into_plain_and_strong_runs() {
        assert_eq!(spans("a **major** update"), [(false, "a "), (true, "major"), (false, " update")]);
        assert_eq!(spans("**create mods!** Assuming"), [(true, "create mods!"), (false, " Assuming")]);
        assert_eq!(plain("a **major** update"), "a major update");
    }

    // a line only reaches the front ends it names, and a front end left out of the list gets no notice at all
    #[test]
    fn each_front_end_reads_its_own_lines() {
        assert_eq!(sample(Front::Website).paragraphs().collect::<Vec<_>>(), ["one", "two"]);
        assert_eq!(sample(Front::Mobile).paragraphs().collect::<Vec<_>>(), ["one", "three"]);

        let apps_only = Notice { shown_on: APPS, ..sample(Front::Website) };

        assert_eq!(apps_only.paragraphs().count(), 0);
        assert!(!apps_only.due((2026, 12, 26), &[]));
        assert!(Notice { shown_on: APPS, ..sample(Front::Desktop) }.due((2026, 12, 26), &[]));
    }

    // shown through the last day before its date, never from that date on, and never once acknowledged
    #[test]
    fn a_notice_shows_until_it_lapses_or_is_acknowledged() {
        let held = sample(Front::Desktop);

        assert!(held.due((2026, 12, 31), &[]));
        assert!(!held.due((2027, 1, 1), &[]));
        assert!(!held.due((2026, 12, 31), &[held.hash()]));
        assert!(Notice { expires: None, ..held }.due((2031, 5, 5), &[]), "a notice with no date never lapses");
        assert!(!Notice { lines: &[(EVERY, " ")], ..held }.due((2026, 1, 1), &[]), "empty text shows nothing");
    }

    // acknowledging is remembered by the text a front end shows, so new text shows again
    #[test]
    fn the_hash_follows_the_text() {
        assert_eq!(sample(Front::Desktop).hash(), sample(Front::Mobile).hash());
        assert_ne!(sample(Front::Desktop).hash(), sample(Front::Website).hash());
        assert_ne!(sample(Front::Desktop).hash(), Notice { title: "U", ..sample(Front::Desktop) }.hash());
    }
}
