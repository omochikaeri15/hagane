mod manual;

use poise::{CreateReply, serenity_prelude as serenity};

use crate::people::prefs;
use crate::people::whitelist;
use crate::prose;

use super::{Context, Error, prose_of};
use super::prefix::{prefix_of, unprefixed};
use super::voice::{say, send};
use super::widgets::{page, untitled};

use manual::{GENERAL, HOME_HELP, HOME_LINES, HOME_UPDATE, HOME_WHITELIST, Part, parts};

pub(super) async fn explain(ctx: Context<'_>, command: Option<&str>) -> Result<(), Error> {
    let asked = command.map(str::trim).filter(|asked| !asked.is_empty());
    let owner = ctx.author().id.get();
    let prefix = prefix_of(ctx.data(), owner);
    let lowered = asked.map(str::to_lowercase).unwrap_or_default();
    let mut words = lowered.split_whitespace();
    let named = words.next().map(|word| unprefixed(ctx.data(), owner, word));
    let rank = Rank::of(owner);
    let page = named.map_or(Some(HOME), |named| canonical(named, rank));

    match page {
        Some(page) => {
            let section = section_of(page, words.next().unwrap_or_default());

            send(ctx, CreateReply::default().embed(help_page(page, section, &prefix, rank)).components(help_rows(owner, page, section))).await?
        }
        None => say(ctx, prose::NO_PAGE.filled(prose_of(ctx), &[("name", asked.unwrap_or_default()), ("prefix", &prefix)])).await?,
    };

    Ok(())
}

pub(super) const HOME: &str = "home";
const PAGES: [(&str, &str); 15] = [(HOME, "Home"), ("cat", "Cat"), ("enemy", "Enemy"), ("stage", "Stage"), ("map", "Map"), ("background", "Background"), ("audio", "Audio"), ("transmute", "Transmute"), ("popular", "Popular"), ("settings", "Settings"), ("feed", "Feed"), ("website", "Website"), ("invite", "Invite"), ("legal", "Legal"), ("help", "Help")];
pub(super) const HELP: &str = "help|";
const ADMIN_PAGE: (&str, &str) = ("whitelist", "Whitelist");
const TRUSTED_PAGE: (&str, &str) = ("update", "Update");
const LEAD: &str = "#";
const PART: &str = "##";
const LIST: &str = "###";
const EXAMPLES: &str = "Examples";

fn sections(page: &str) -> Vec<(&'static str, &'static str)> {
    parts(page).iter().map(|part| (part.key, part.label)).collect()
}

fn shortened(header: &str, asked: &str) -> bool {
    let forms = header.split_once('(').and_then(|(_, rest)| rest.strip_suffix(')')).unwrap_or_default();

    !asked.is_empty() && forms.split(", ").any(|form| form.trim_start_matches('-') == asked.trim_start_matches('-'))
}

pub(super) fn section_of(page: &str, asked: &str) -> &'static str {
    let held = parts(page);
    let exact = held.iter().find(|part| part.key == asked);
    let short = || held.iter().skip(1).find(|part| shortened(part.header, asked));
    let close = || held.iter().find(|part| part.key.starts_with(asked) && !asked.is_empty());

    exact.or_else(short).or_else(close).or(held.first()).map_or(GENERAL, |part| part.key)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rank {
    Anyone,
    Trusted,
    Admin,
}

impl Rank {
    pub(super) fn of(user: u64) -> Self {
        match (whitelist::admin(user), whitelist::trusts(user)) {
            (true, _) => Rank::Admin,
            (false, true) => Rank::Trusted,
            (false, false) => Rank::Anyone,
        }
    }

    fn trusted(self) -> bool {
        self != Rank::Anyone
    }

    fn admin(self) -> bool {
        self == Rank::Admin
    }
}

fn pages(rank: Rank) -> Vec<(&'static str, &'static str)> {
    let (help, rest) = PAGES.split_last().map_or((None, &PAGES[..]), |(help, rest)| (Some(*help), rest));

    rest.iter().copied().chain(rank.trusted().then_some(TRUSTED_PAGE)).chain(rank.admin().then_some(ADMIN_PAGE)).chain(help).collect()
}

pub(super) fn canonical(asked: &str, rank: Rank) -> Option<&'static str> {
    match asked {
        "whitelist" | "wl" if rank.admin() => Some(ADMIN_PAGE.0),
        "update" | "u" if rank.trusted() => Some(TRUSTED_PAGE.0),
        "home" | "general" => Some(HOME),
        "cat" | "c" => Some("cat"),
        "enemy" | "e" => Some("enemy"),
        "stage" | "s" => Some("stage"),
        "map" | "m" => Some("map"),
        "background" | "bg" | "b" => Some("background"),
        "audio" | "a" => Some("audio"),
        "transmute" | "t" => Some("transmute"),
        "popular" | "p" => Some("popular"),
        "settings" | "set" => Some("settings"),
        "feed" | "f" => Some("feed"),
        "website" | "web" | "w" => Some("website"),
        "invite" | "i" | "inv" => Some("invite"),
        "legal" | "l" | "license" => Some("legal"),
        "help" | "h" => Some("help"),
        _ => None,
    }
}

pub(super) fn help_rows(owner: u64, current: &str, section: &str) -> Vec<serenity::CreateActionRow> {
    let menu = |custom: String, held: &[(&str, &str)], shown: &str, placeholder: &str| {
        let options = held.iter().map(|(key, label)| serenity::CreateSelectMenuOption::new(*label, *key).default_selection(*key == shown)).collect();

        serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(custom, serenity::CreateSelectMenuKind::String { options }).placeholder(placeholder))
    };

    vec![menu(format!("{HELP}{owner}|"), &pages(Rank::of(owner)), current, "Commands"), menu(format!("{HELP}{owner}|{current}"), &sections(current), section_of(current, section), "Parts")]
}

const DEFAULT_PREFIX: &str = "{default}";

fn voiced(text: &str, prefix: &str) -> String {
    text.replace(prefs::PREFIX, prefix).replace(DEFAULT_PREFIX, prefs::PREFIX)
}

fn written(part: &Part, lead: bool) -> String {
    let lists = part.lists.iter().map(|(title, entries)| format!("\n{LIST} {title}\n{}", entries.iter().map(|(name, told)| format!("- {name}: {told}")).collect::<Vec<_>>().join("\n")));
    let examples = (!part.examples.is_empty()).then(|| format!("\n{LIST} {EXAMPLES}\n{}", part.examples.iter().map(|example| format!("- `{example}`")).collect::<Vec<_>>().join("\n")));

    std::iter::once(format!("{} {}\n{}", if lead { LEAD } else { PART }, part.header, part.about)).chain(lists).chain(examples).collect()
}

#[cfg(test)]
pub(super) fn examples(page: &str) -> Vec<(&'static str, &'static str)> {
    parts(page).into_iter().flat_map(|part| part.examples.into_iter().map(move |example| (part.key, example))).collect()
}

fn home(prefix: &str, rank: Rank) -> serenity::CreateEmbed {
    let about = parts(HOME).first().map(|part| voiced(&part.about, prefix)).unwrap_or_default();
    let lines = HOME_LINES.into_iter().chain(rank.trusted().then_some(HOME_UPDATE)).chain(rank.admin().then_some(HOME_WHITELIST)).chain([HOME_HELP]);

    lines.fold(page("Hagane", &about), |embed, (name, told)| embed.field(voiced(name, prefix), voiced(told, prefix), false))
}

pub(super) fn help_page(page_name: &str, section: &str, prefix: &str, rank: Rank) -> serenity::CreateEmbed {
    let open = match page_name {
        "update" => rank.trusted(),
        "whitelist" => rank.admin(),
        HOME => false,
        _ => true,
    };

    if !open {
        return home(prefix, rank);
    }

    let held = parts(page_name);
    let at = held.iter().position(|part| part.key == section).unwrap_or(0);

    held.get(at).map_or_else(|| home(prefix, rank), |part| untitled(&voiced(&written(part, at == 0), prefix)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONGEST: usize = 4096;
    const SENTENCES: usize = 4;

    fn every() -> Vec<(&'static str, &'static str)> {
        pages(Rank::Admin).into_iter().flat_map(|(page, _)| sections(page).into_iter().map(move |(section, _)| (page, section))).collect()
    }

    fn shown(page: &str, section: &str, prefix: &str) -> String {
        serde_json::to_string(&help_page(page, section, prefix, Rank::Admin)).unwrap()
    }

    // Help speaks in the reader's own prefix, and only names hg! where it means the default.
    #[test]
    fn help_uses_the_readers_prefix() {
        for (page, section) in every() {
            assert!(!shown(page, section, "hg!").contains(DEFAULT_PREFIX), "{page} {section}");
            assert_eq!(shown(page, section, "hagane").matches("hg!").count(), usize::from((page, section) == ("settings", "prefix")), "{page} {section}");
        }

        assert!(shown(HOME, GENERAL, "hagane").contains("Use `hagane`, `/`, a mention, a reply, or a DM."));
        assert!(shown("cat", GENERAL, "hagane").contains("# haganecat (c)"));
        assert!(shown("cat", GENERAL, "hg!").contains("# hg!cat (c)"));
        assert!(shown("settings", "prefix", "hagane").contains("go back to `hg!`"));
    }

    // Every page carries the list of commands and a list of its own parts, even a page with one part, so the
    // message keeps its height from page to page.
    #[test]
    fn help_pages_are_switched_from_two_lists() {
        let lists = |page: &str, section: &str| -> Vec<(String, Vec<String>, Vec<String>)> {
            serde_json::to_value(help_rows(1, page, section))
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    let menu = &row["components"][0];
                    let options = menu["options"].as_array().unwrap();
                    let labels = |picked: bool| options.iter().filter(|option| !picked || option["default"].as_bool() == Some(true)).map(|option| option["label"].as_str().unwrap().to_owned()).collect();

                    (menu["custom_id"].as_str().unwrap().to_owned(), labels(false), labels(true))
                })
                .collect()
        };
        let commands = ["Home", "Cat", "Enemy", "Stage", "Map", "Background", "Audio", "Transmute", "Popular", "Settings", "Feed", "Website", "Invite", "Legal", "Help"].map(str::to_owned).to_vec();
        let general = vec!["General".to_owned()];

        assert_eq!(lists(HOME, ""), [("help|1|".to_owned(), commands.clone(), vec!["Home".to_owned()]), ("help|1|home".to_owned(), general.clone(), general.clone())]);
        assert_eq!(lists("help", "")[1], ("help|1|help".to_owned(), general.clone(), general.clone()));
        assert_eq!(
            lists("cat", "stats"),
            [("help|1|".to_owned(), commands.clone(), vec!["Cat".to_owned()]), ("help|1|cat".to_owned(), ["General", "Stats", "Graph", "Talents", "Details", "Versus", "Animation", "Buttons"].map(str::to_owned).to_vec(), vec!["Stats".to_owned()])]
        );
        assert_eq!(lists("enemy", GENERAL)[1], ("help|1|enemy".to_owned(), ["General", "Stats", "Graph", "Details", "Versus", "Animation", "Buttons"].map(str::to_owned).to_vec(), general));
        assert_eq!((section_of("cat", ""), section_of("cat", "stats"), section_of("cat", "anim"), section_of("cat", "nonsense"), section_of("enemy", "buttons"), section_of("audio", "unit")), (GENERAL, "stats", "animation", GENERAL, "buttons", GENERAL));
        assert!(pages(Rank::Admin).iter().all(|(page, _)| help_rows(1, page, "").len() == 2 && sections(page).len() <= 25));
        assert_eq!([section_of("cat", "versus"), section_of("cat", "v"), section_of("cat", "-v"), section_of("enemy", "versus")], ["versus"; 4], "hg!help cat versus opens the part");
        assert_eq!([section_of("cat", "g"), section_of("cat", "t"), section_of("cat", "d"), section_of("cat", "a"), section_of("cat", "s")], ["graph", "talents", "details", "animation", "stats"], "a part answers to its short forms");
        assert_eq!([section_of("stage", "p"), section_of("update", "c"), section_of("update", "s"), section_of("settings", "lang"), section_of("feed", "r")], ["nameplate", "cats", "story", "language", "remove"]);
    }

    // The shape every page keeps: the command's own header on its first part and a smaller one on the rest,
    // at most four sentences under it, then the lists, each entry one or two sentences.
    #[test]
    fn every_part_keeps_the_same_shape() {
        let sentences = |text: &str| text.split(". ").count();

        for (page, _) in pages(Rank::Admin).into_iter().filter(|(page, _)| *page != HOME) {
            for (at, part) in parts(page).iter().enumerate() {
                let text = written(part, at == 0);

                assert!(text.starts_with(if at == 0 { "# hg!" } else { "## " }), "{page} {}", part.key);
                assert!(text.len() <= LONGEST, "{page} {}", part.key);
                assert!(sentences(&part.about) <= SENTENCES, "{page} {}: {}", part.key, part.about);
                assert!(part.lists.iter().flat_map(|(_, entries)| entries).all(|(name, told)| !name.is_empty() && told.ends_with('.') && sentences(told) <= 2), "{page} {}", part.key);
                assert!(part.examples.is_empty() || (3..=5).contains(&part.examples.len()), "{page} {}", part.key);
                assert!(part.examples.iter().all(|example| example.starts_with("hg!")), "{page} {}", part.key);
            }
        }
    }

    // An example has to be something its own command reads. Whether it finds what it shows is checked on the
    // game data, outside this crate; the settings, popular and whitelist pages check theirs beside their parsers.
    #[test]
    fn every_example_is_read_by_its_command() {
        use crate::feed::board;
        use crate::request::grammar::{self, Kind};
        use crate::request::lineup;

        for (page, _) in pages(Rank::Admin) {
            for (part, example) in examples(page) {
                let text = example.strip_prefix("hg!").unwrap_or(example);
                let (word, rest) = text.split_once(' ').unwrap_or((text, ""));
                let read = match (canonical(word, Rank::Admin), page) {
                    (None, "cat") => grammar::parse(text, Kind::Cat).is_ok(),
                    (None, "enemy") => grammar::parse(text, Kind::Enemy).is_ok(),
                    (Some(named), _) if named != page => false,
                    (_, "cat") => grammar::parse(rest, Kind::Cat).is_ok(),
                    (_, "enemy") => grammar::parse(rest, Kind::Enemy).is_ok(),
                    (_, "stage") => grammar::plate(rest).is_some() || grammar::parse(rest, Kind::Stage).is_ok(),
                    (_, "map") => grammar::plate(rest).is_some() || grammar::parse(rest, Kind::Map).is_ok(),
                    (_, "background") => grammar::scenery(rest).is_ok(),
                    (_, "audio") => grammar::tune(rest).is_ok(),
                    (_, "transmute") => lineup::parse(rest).is_ok(),
                    (_, "update") => grammar::update(rest).is_ok(),
                    (_, "feed") => board::ask(rest).is_ok(),
                    (_, "help") => {
                        let mut words = rest.split_whitespace();
                        let named = words.next().map(|word| canonical(word, Rank::Admin));
                        let section = words.next();

                        named.is_none_or(|named| named.is_some_and(|named| section.is_none_or(|section| section_of(named, section) == section)))
                    }
                    _ => true,
                };

                assert!(read, "{page} {part}: {example}");
            }
        }
    }

    // The whitelist page is only there for an admin: in the list, on the home page, and when asked for by name.
    #[test]
    fn only_admins_see_the_whitelist_page() {
        let owner = 1360862647578394704;
        let listed = |asker: u64| serde_json::to_string(&help_rows(asker, HOME, "")).unwrap().contains(r#""label":"Whitelist""#);
        let home = |rank: Rank| serde_json::to_string(&help_page(HOME, "", "hg!", rank)).unwrap().contains("hg!whitelist");

        assert!(listed(owner) && home(Rank::Admin) && canonical("wl", Rank::Admin) == Some("whitelist"));
        assert!(!listed(1) && !home(Rank::Trusted) && canonical("whitelist", Rank::Trusted).is_none());
        assert_eq!(pages(Rank::Admin).last(), Some(&("help", "Help")), "Help stays last");
        assert_eq!(serde_json::to_string(&help_page("whitelist", "", "hg!", Rank::Anyone)).unwrap(), serde_json::to_string(&help_page(HOME, "", "hg!", Rank::Anyone)).unwrap());
    }

    // The update page is for the people who may draw one: admins and whitelisted users, nobody else.
    #[test]
    fn only_trusted_people_see_the_update_page() {
        let home = |rank: Rank| serde_json::to_string(&help_page(HOME, "", "hg!", rank)).unwrap().contains("hg!update");
        let listed = |rank: Rank| pages(rank).contains(&TRUSTED_PAGE);

        assert!([Rank::Trusted, Rank::Admin].into_iter().all(|rank| home(rank) && listed(rank) && canonical("u", rank) == Some("update")));
        assert!(!home(Rank::Anyone) && !listed(Rank::Anyone) && canonical("update", Rank::Anyone).is_none());
        assert_eq!(serde_json::to_string(&help_page("update", "cats", "hg!", Rank::Anyone)).unwrap(), serde_json::to_string(&help_page(HOME, "", "hg!", Rank::Anyone)).unwrap());
    }
}
