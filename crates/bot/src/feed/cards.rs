use std::collections::BTreeSet;

use serde::Deserialize;

use crate::library::Arrivals;

use super::board::{Region, Wanted};

pub(crate) const ACCENT: u32 = 2_058_496;
const PARTNERS: [Region; 3] = [Region::En, Region::Ko, Region::Tw];
const FOLD: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Feed {
    Discoveries,
    Uploads,
}

impl Feed {
    pub(crate) fn file(self) -> &'static str {
        match self {
            Feed::Discoveries => "state/discoveries.json",
            Feed::Uploads => "state/uploads.json",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Share {
    code: String,
    version: String,
    uploaded: u64,
    replaced: u64,
}

impl Share {
    fn region(&self) -> Option<Region> {
        Region::read(&self.code)
    }

    fn label(&self) -> String {
        self.region().map_or_else(|| self.code.to_uppercase(), |region| region.label().to_owned())
    }

    fn brought(&self) -> bool {
        self.uploaded + self.replaced > 0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct Notice {
    pub(crate) at: u64,
    date: String,
    link: String,
    pub(crate) payload: String,
    regions: Vec<Share>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Told {
    notices: Vec<Notice>,
}

pub(crate) fn read(bytes: &[u8]) -> Result<Vec<Notice>, String> {
    let told: Told = serde_json::from_slice(bytes).map_err(|err| err.to_string())?;
    let mut notices = told.notices;

    notices.sort_by_key(|notice| notice.at);

    Ok(notices)
}

fn ordered(version: &str) -> Vec<u32> {
    version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);

    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }

        grouped.push(digit);
    }

    grouped
}

fn section(title: &str, lines: Vec<String>) -> Option<String> {
    (!lines.is_empty()).then(|| format!("{title}:\n{}", lines.join("\n")))
}

fn moved(verb: &str, count: u64, kind: &str, share: &Share) -> Option<String> {
    let files = if count == 1 { "file" } else { "files" };

    (count > 0).then(|| format!("- {verb} **{}** {kind} {files} from **{} v{}**.", grouped(count), share.label(), share.version))
}

fn counted(verb: &str, count: usize, one: &str, many: &str) -> Option<String> {
    (count > 0).then(|| format!("- {verb} **{}** new {}.", grouped(count as u64), if count == 1 { one } else { many }))
}

pub(crate) fn link(found: &[Notice]) -> Option<&str> {
    found.iter().rev().map(|notice| notice.link.as_str()).find(|link| !link.is_empty())
}

pub(crate) fn leaked(enemies: usize, maps: usize, link: &str, now: u64) -> Option<Card> {
    let body = section("Additions", [counted("Found", enemies, "enemy", "enemies"), counted("Found", maps, "map", "maps")].into_iter().flatten().collect())?;
    let header = if link.is_empty() { "## Leaks".to_owned() } else { format!("## [Leaks]({link})") };

    Some(Card { description: format!("{header}\n**{}**\n\n{body}", Region::Ja.label()), footer: format!("Leak Date: {}", day(now)) })
}

pub(crate) fn day(unix: u64) -> String {
    let days = i64::try_from(unix / 86_400).unwrap_or(0) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);

    format!("{year:04}-{month:02}-{day:02}")
}

pub(crate) fn due(found: &[&Notice], wanted: &BTreeSet<Region>, posted: &BTreeSet<Region>, now: u64, flush: bool) -> BTreeSet<Region> {
    let present: BTreeSet<Region> = found.iter().flat_map(|notice| notice.regions.iter().filter_map(Share::region)).collect();
    let pending: BTreeSet<Region> = present.iter().filter(|region| wanted.contains(region) && !posted.contains(region)).copied().collect();
    let partnered = pending.iter().any(|region| PARTNERS.contains(region));
    let missing = PARTNERS.iter().any(|region| wanted.contains(region) && !present.contains(region));
    let started = found.iter().filter(|notice| notice.carries(wanted)).map(|notice| notice.at).min();
    let holding = !flush && partnered && missing && started.is_some_and(|started| now.saturating_sub(started) < FOLD);

    if holding { BTreeSet::new() } else { pending }
}

pub(crate) fn found(found: &[&Notice], regions: &BTreeSet<Region>) -> Option<Card> {
    let picked: Vec<(&Notice, &Share)> = regions
        .iter()
        .filter_map(|region| found.iter().flat_map(|notice| notice.regions.iter().filter(|share| share.region() == Some(*region)).map(move |share| (*notice, share))).max_by_key(|(notice, share)| (ordered(&share.version), notice.at)))
        .collect();
    let latest = picked.iter().map(|(notice, _)| *notice).max_by_key(|notice| notice.at)?;
    let shares: Vec<&Share> = picked.iter().map(|(_, share)| *share).collect();
    let lines = shares.iter().map(|share| format!("- Discovered new game update **{} v{}**.", share.label(), share.version)).collect();

    latest.headed("Game", true, &shares, section("Updates", lines).unwrap_or_default(), format!("Discovery Date: {}", latest.date))
}

pub(crate) struct Card {
    pub(crate) description: String,
    pub(crate) footer: String,
}

impl Notice {
    fn shares(&self, wanted: impl Fn(&Share) -> bool) -> Vec<&Share> {
        let mut shares: Vec<&Share> = self.regions.iter().filter(|share| wanted(share)).collect();

        shares.sort_by_key(|share| (share.region(), share.code.as_str()));
        shares
    }

    fn headed(&self, title: &str, linked: bool, shares: &[&Share], body: String, footer: String) -> Option<Card> {
        let newest = shares.iter().map(|share| share.version.as_str()).max_by_key(|version| ordered(version))?;
        let named = shares.iter().map(|share| share.label()).collect::<Vec<String>>().join(" | ");
        let header = if linked && !self.link.is_empty() { format!("## [{title} v{newest}]({})", self.link) } else { format!("## {title} v{newest}") };

        Some(Card { description: format!("{header}\n**{named}**\n\n{body}"), footer })
    }

    pub(crate) fn website(&self, wanted: &Wanted) -> Option<Card> {
        let shares = self.shares(|share| wanted.web && share.brought());
        let additions = section("Additions", shares.iter().filter_map(|share| moved("Uploaded", share.uploaded, "new", share)).collect());
        let replacements = section("Replacements", shares.iter().filter_map(|share| moved("Replaced", share.replaced, "existing", share)).collect());
        let body = [additions, replacements].into_iter().flatten().collect::<Vec<String>>().join("\n\n");

        self.headed("Cloud", true, &shares, body, format!("Upload Date: {}", self.date))
    }

    fn carries(&self, wanted: &BTreeSet<Region>) -> bool {
        self.regions.iter().filter_map(Share::region).any(|region| PARTNERS.contains(&region) && wanted.contains(&region))
    }

    pub(crate) fn bot_card(&self, arrivals: Option<&Arrivals>, now: u64) -> Option<Card> {
        let shares = self.shares(Share::brought);
        let additions = arrivals.and_then(|arrivals| section("Additions", [counted("Added", arrivals.cats, "cat", "cats"), counted("Added", arrivals.enemies, "enemy", "enemies"), counted("Added", arrivals.stages, "stage", "stages")].into_iter().flatten().collect()));
        let updates = section("Updates", shares.iter().map(|share| format!("- Loaded new game data from **{} v{}**.", share.label(), share.version)).collect());
        let body = [additions, updates].into_iter().flatten().collect::<Vec<String>>().join("\n\n");

        self.headed("Bot", false, &shares, body, format!("Update Date: {}", day(now)))
    }
}

#[cfg(test)]
mod tests {
    use crate::feed::board::Topic;

    use super::*;

    const UPLOADS: &str = r#"{"notices":[
        {"at":20,"date":"2026-11-17","link":"https://hagane.app","payload":"abc","regions":[
            {"code":"en","version":"15.8.0","uploaded":59175,"replaced":97},
            {"code":"ja","version":"16.1.0","uploaded":1,"replaced":2},
            {"code":"tw","version":"15.8.0","uploaded":40,"replaced":0},
            {"code":"ko","version":"15.8.0","uploaded":0,"replaced":0}]},
        {"at":10,"date":"2026-11-01","link":"https://hagane.app","regions":[{"code":"ja","version":"16.0.3","uploaded":12,"replaced":0}]}]}"#;
    const DISCOVERIES: &str = r#"{"notices":[{"at":30,"date":"2026-11-24","link":"https://discord.example/channel","regions":[
        {"code":"en","version":"15.7.1"},{"code":"ko","version":"15.7.1"},{"code":"tw","version":"15.7.1"},{"code":"ja","version":"16.1.0"}]}]}"#;

    fn wanting(topics: &[Topic]) -> Wanted {
        let mut wanted = Wanted::default();

        for topic in topics {
            match topic {
                Topic::Web => wanted.web = true,
                Topic::Region(region) => {
                    wanted.game.insert(*region);
                }
                _ => {}
            }
        }

        wanted
    }

    // The same words the webhooks used to post, cut down to what the channel asked for.
    #[test]
    fn website_and_game_notices_read_like_the_old_posts() {
        let uploads = read(UPLOADS.as_bytes()).unwrap();
        let discovered = read(DISCOVERIES.as_bytes()).unwrap();
        let card = uploads[1].website(&wanting(&[Topic::Web])).unwrap();
        let expected = [
            "## [Cloud v16.1.0](https://hagane.app)",
            "**EN | JP | TW**",
            "",
            "Additions:",
            "- Uploaded **59,175** new files from **EN v15.8.0**.",
            "- Uploaded **1** new file from **JP v16.1.0**.",
            "- Uploaded **40** new files from **TW v15.8.0**.",
            "",
            "Replacements:",
            "- Replaced **97** existing files from **EN v15.8.0**.",
            "- Replaced **2** existing files from **JP v16.1.0**.",
        ];

        assert_eq!(uploads.iter().map(|notice| notice.at).collect::<Vec<u64>>(), [10, 20], "oldest first");
        assert_eq!((card.description.as_str(), card.footer.as_str()), (expected.join("\n").as_str(), "Upload Date: 2026-11-17"));
        assert!(uploads[1].website(&wanting(&[Topic::Region(Region::En)])).is_none(), "game notices alone get no website post");

        let two = found(&discovered.iter().collect::<Vec<&Notice>>(), &BTreeSet::from([Region::Ko, Region::En])).unwrap();

        assert_eq!(two.description, "## [Game v15.7.1](https://discord.example/channel)\n**EN | KR**\n\nUpdates:\n- Discovered new game update **EN v15.7.1**.\n- Discovered new game update **KR v15.7.1**.");
        assert_eq!(two.footer, "Discovery Date: 2026-11-24");
    }

    // A channel gets each region the moment it is listed, unless it also wants a partner of it that hasn't shown up yet; then it waits a minute at most.
    #[test]
    fn each_channel_waits_only_for_the_partners_it_wants() {
        let listed = |at: u64, code: &str| Notice { at, date: "2026-12-21".to_owned(), regions: vec![Share { code: code.to_owned(), version: "16.1.0".to_owned(), ..Share::default() }], ..Notice::default() };
        let (en, kr, jp) = (listed(100, "en"), listed(130, "ko"), listed(100, "ja"));
        let wants = |regions: &[Region]| regions.iter().copied().collect::<BTreeSet<Region>>();
        let none = BTreeSet::new();
        let three = wants(&[Region::En, Region::Ko, Region::Tw]);

        assert_eq!(due(&[&en], &wants(&[Region::En]), &none, 100, false), wants(&[Region::En]), "EN alone goes out at once");
        assert_eq!(due(&[&jp], &wants(&[Region::Ja, Region::En]), &none, 100, false), wants(&[Region::Ja]), "and so does Japan");
        assert!(due(&[&en], &three, &none, 100, false).is_empty(), "the three wait for each other");
        assert!(due(&[&en, &kr], &three, &none, 159, false).is_empty());
        assert_eq!(due(&[&en, &kr], &three, &none, 160, false), wants(&[Region::En, Region::Ko]), "a minute after the first, what is listed goes");
        assert_eq!(due(&[&en, &kr], &three, &none, 130, true), wants(&[Region::En, Region::Ko]), "an upload notice never goes out ahead of its game notice");
        assert!(due(&[&en, &kr], &three, &wants(&[Region::En, Region::Ko]), 300, false).is_empty(), "nothing goes out twice");
        assert!(due(&[&en], &wants(&[Region::Tw]), &none, 100, false).is_empty());
    }

    // The bot's own notice names what it can show now, and leaves out the counts when it has nothing to compare with.
    #[test]
    fn the_bot_notice_says_what_it_loaded() {
        let uploads = read(UPLOADS.as_bytes()).unwrap();
        let counted = uploads[1].bot_card(Some(&Arrivals { cats: 3, enemies: 1, stages: 0 }), 1_797_811_200).unwrap();
        let expected = [
            "## Bot v16.1.0",
            "**EN | JP | TW**",
            "",
            "Additions:",
            "- Added **3** new cats.",
            "- Added **1** new enemy.",
            "",
            "Updates:",
            "- Loaded new game data from **EN v15.8.0**.",
            "- Loaded new game data from **JP v16.1.0**.",
            "- Loaded new game data from **TW v15.8.0**.",
        ];

        assert_eq!((counted.description.as_str(), counted.footer.as_str()), (expected.join("\n").as_str(), "Update Date: 2026-12-21"));
        assert_eq!(uploads[0].bot_card(None, 0).unwrap().description, "## Bot v16.0.3\n**JP**\n\nUpdates:\n- Loaded new game data from **JP v16.0.3**.");
        assert_eq!(uploads[1].payload, "abc");
    }

    // A leak only says that something showed up and how much: no version, no pictures, and the game notice's link on top.
    #[test]
    fn the_leak_notice_only_counts() {
        let discovered = read(DISCOVERIES.as_bytes()).unwrap();
        let card = leaked(5, 1, link(&discovered).unwrap(), 1_797_811_200).unwrap();

        assert_eq!(card.description, "## [Leaks](https://discord.example/channel)\n**JP**\n\nAdditions:\n- Found **5** new enemies.\n- Found **1** new map.");
        assert_eq!(card.footer, "Leak Date: 2026-12-21");
        assert_eq!(leaked(0, 2, "", 0).unwrap().description, "## Leaks\n**JP**\n\nAdditions:\n- Found **2** new maps.");
        assert!(leaked(0, 0, "", 0).is_none());
        assert_eq!(link(&[]), None);
    }

    #[test]
    fn numbers_and_dates_read_plainly() {
        assert!(read(b"{}").unwrap().is_empty());
        assert!(read(b"<html>").is_err());
        assert!(ordered("15.10.0") > ordered("15.9.2") && ordered("16.0.3") > ordered("15.10.0"));
        assert_eq!((grouped(7), grouped(1204), grouped(1_000_000)), ("7".to_owned(), "1,204".to_owned(), "1,000,000".to_owned()));
        assert_eq!((day(0), day(1_794_873_600), day(1_709_164_800)), ("1970-01-01".to_owned(), "2026-11-17".to_owned(), "2024-02-29".to_owned()));
    }
}
