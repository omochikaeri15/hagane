use serde::Deserialize;

use crate::library::Arrivals;

use super::board::{Cursor, Region, Wanted};

pub(crate) const ACCENT: u32 = 2_058_496;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Feed {
    Discoveries,
    Uploads,
}

impl Feed {
    pub(crate) const ALL: [Feed; 2] = [Feed::Discoveries, Feed::Uploads];

    pub(crate) fn file(self) -> &'static str {
        match self {
            Feed::Discoveries => "state/discoveries.json",
            Feed::Uploads => "state/uploads.json",
        }
    }

    pub(crate) fn cursor(self) -> Cursor {
        match self {
            Feed::Discoveries => Cursor::Discoveries,
            Feed::Uploads => Cursor::Uploads,
        }
    }

    pub(crate) fn what(self) -> &'static str {
        match self {
            Feed::Discoveries => "game",
            Feed::Uploads => "website",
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

fn added(count: usize, one: &str, many: &str) -> Option<String> {
    (count > 0).then(|| format!("- Added **{}** new {}.", grouped(count as u64), if count == 1 { one } else { many }))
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

    pub(crate) fn card(&self, feed: Feed, wanted: &Wanted) -> Option<Card> {
        match feed {
            Feed::Uploads => {
                let shares = self.shares(|share| wanted.web && share.brought());
                let additions = section("Additions", shares.iter().filter_map(|share| moved("Uploaded", share.uploaded, "new", share)).collect());
                let replacements = section("Replacements", shares.iter().filter_map(|share| moved("Replaced", share.replaced, "existing", share)).collect());
                let body = [additions, replacements].into_iter().flatten().collect::<Vec<String>>().join("\n\n");

                self.headed("Cloud", true, &shares, body, format!("Upload Date: {}", self.date))
            }
            Feed::Discoveries => {
                let shares = self.shares(|share| share.region().is_some_and(|region| wanted.game.contains(&region)));
                let lines = shares.iter().map(|share| format!("- Discovered new game update **{} v{}**.", share.label(), share.version)).collect();

                self.headed("Game", true, &shares, section("Updates", lines).unwrap_or_default(), format!("Discovery Date: {}", self.date))
            }
        }
    }

    pub(crate) fn bot_card(&self, arrivals: Option<&Arrivals>, now: u64) -> Option<Card> {
        let shares = self.shares(Share::brought);
        let additions = arrivals.and_then(|arrivals| section("Additions", [added(arrivals.cats, "cat", "cats"), added(arrivals.enemies, "enemy", "enemies"), added(arrivals.stages, "stage", "stages")].into_iter().flatten().collect()));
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
        let found = read(DISCOVERIES.as_bytes()).unwrap();
        let card = uploads[1].card(Feed::Uploads, &wanting(&[Topic::Web])).unwrap();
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
        assert!(uploads[1].card(Feed::Uploads, &wanting(&[Topic::Region(Region::En)])).is_none(), "game notices alone get no website post");

        let two = found[0].card(Feed::Discoveries, &wanting(&[Topic::Region(Region::Ko), Topic::Region(Region::En), Topic::Web])).unwrap();

        assert_eq!(two.description, "## [Game v15.7.1](https://discord.example/channel)\n**EN | KR**\n\nUpdates:\n- Discovered new game update **EN v15.7.1**.\n- Discovered new game update **KR v15.7.1**.");
        assert_eq!(two.footer, "Discovery Date: 2026-11-24");
        assert!(found[0].card(Feed::Discoveries, &wanting(&[Topic::Web])).is_none());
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

    #[test]
    fn numbers_and_dates_read_plainly() {
        assert!(read(b"{}").unwrap().is_empty());
        assert!(read(b"<html>").is_err());
        assert!(ordered("15.10.0") > ordered("15.9.2") && ordered("16.0.3") > ordered("15.10.0"));
        assert_eq!((grouped(7), grouped(1204), grouped(1_000_000)), ("7".to_owned(), "1,204".to_owned(), "1,000,000".to_owned()));
        assert_eq!((day(0), day(1_794_873_600), day(1_709_164_800)), ("1970-01-01".to_owned(), "2026-11-17".to_owned(), "2024-02-29".to_owned()));
    }
}
