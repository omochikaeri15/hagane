use poise::{CreateReply, serenity_prelude as serenity};

use crate::people::prefs;
use crate::people::whitelist;
use crate::prose::{self, Prose};

use super::{Context, Error, prose_of};
use super::plates::MARKS;
use super::prefix::{prefix_of, unprefixed};
use super::voice::{say, send};
use super::widgets::page;

const VERSUS_OFF_HELP: &str = "An Info Block this time: base stats, every hit, nothing switched. `-v` alone means this when your Mode is Versus";
const BUTTONS_HELP: &str = "Every button from the start or none at all, this time only. `-i` goes to Interactive, or to Off when Interactive is your Buttons setting";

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

            send(ctx, CreateReply::default().embed(help_page(page, section, &prefix, prose_of(ctx), rank)).components(help_rows(owner, page, section))).await?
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
const GENERAL: &str = "general";
const CAT_SECTIONS: [(&str, &str); 6] = [(GENERAL, "General"), ("unit", "Unit"), ("stats", "Stats"), ("versus", "Versus"), ("animation", "Animation"), ("buttons", "Buttons")];
const ENEMY_SECTIONS: [(&str, &str); 5] = [(GENERAL, "General"), ("unit", "Unit"), ("stats", "Stats"), ("animation", "Animation"), ("buttons", "Buttons")];

fn sections(page: &str) -> &'static [(&'static str, &'static str)] {
    match page {
        "cat" => &CAT_SECTIONS,
        "enemy" => &ENEMY_SECTIONS,
        _ => &[],
    }
}

pub(super) fn section_of(page: &str, asked: &str) -> &'static str {
    let held = sections(page);

    held.iter().find(|(key, _)| *key == asked || key.starts_with(asked) && !asked.is_empty()).or(held.first()).map_or("", |(key, _)| key)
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
    let held = sections(current);
    let parts = (!held.is_empty()).then(|| menu(format!("{HELP}{owner}|{current}"), held, section, "Sections"));

    std::iter::once(menu(format!("{HELP}{owner}|"), &pages(Rank::of(owner)), current, "Commands")).chain(parts).collect()
}

const CLIPS: &str = "`attack` (`atk`, `a`), `idle` (`i`), `walk` (`w`), `knockback` (`kb`, `k`), `showcase` (`sh`, `sc`), `burrow` (`bur`, `b`), `surface` (`sf`, `rise`, `r`), `dig` (`d`), `spirit` (`sp`, `c`, `conjure`), `soul` (`s`, only a unique soul), `spawn` (`sn`, the unit's own entrance), `summon` (`su`, the effect it enters with), `model` (`m`, a still picture). Attack if none is given";

const MOTION_FLAGS: &str = "`--range 0~30` (`-r`): frames to export, wrapping the loop; one number is one frame (not showcases or models)
`--loop` (`-e`): walk and idle only, finds a perfect loop; `min 15`, `max 200` and `diff 30` tune it
`--format webp` (`-x`): `avif` (`a`), `webp` (`w`) or `gif` (`g`), this time only
`--background` (`-b`): solid gray instead of transparent
`--quality 90` (`-q`), `--compress 30` (`-p`): 0 to 100, 80 and 0 to start; more compression takes longer
`--cull 40` (`-u`): bounds cull %, for long beams and faint effects
`--combat` (`-c`), `--rig` (`-g`), `--world` (`-w`), `--origin` (`-o`): debug overlays";

const DEFAULT_PREFIX: &str = "{default}";

fn voiced(text: &str, prefix: &str) -> String {
    text.replace(prefs::PREFIX, prefix).replace(DEFAULT_PREFIX, prefs::PREFIX)
}

struct Voiced<'a> {
    prefix: &'a str,
    embed: serenity::CreateEmbed,
}

impl<'a> Voiced<'a> {
    fn new(prefix: &'a str, title: &str, description: &str) -> Self {
        Self { prefix, embed: page(&voiced(title, prefix), &voiced(description, prefix)) }
    }

    fn field(self, name: &str, text: &str, inline: bool) -> Self {
        Self { prefix: self.prefix, embed: self.embed.field(voiced(name, self.prefix), voiced(text, self.prefix), inline) }
    }
}

fn plate_help(place: &str) -> String {
    format!("Draws the text as a custom {place} nameplate instead of finding a {place}: a 256x64 PNG lettered like the game's, with a long name squished the way the game squishes one. English letters, digits and `{MARKS}` only")
}

const NAMES: &str = "Spaces are fine and close spellings match. A unit with no English name also answers to its Battle Cats Wiki name";
const SEARCHING: &str = "After a name: the closest matches to pick from, 24 to a page. A number after it, 1 to 100, sets how close a name must be (86 to start, lower finds more)";

pub(super) fn help_page(page_name: &str, section: &str, prefix: &str, prose: Prose, rank: Rank) -> serenity::CreateEmbed {
    let voiced = match (page_name, section) {
        ("cat", "unit") => Voiced::new(prefix, "hg!cat (c) • Unit", "What goes where `<unit>` is in `hg!cat <unit> ...`")
            .field("ID", "`25-3`, `25_t` or `25_s`: an ID and a form (1-4, n t u or f c s u)\n`25` or `025`: your default form, or the next one down\nAn ID ending in `-e` is an enemy, so Evolved is `-2` or `-c`", false)
            .field("Name", NAMES, false)
            .field("`--search` (`-s`)", SEARCHING, false)
            .field("`--form` (`-f`)", "After an ID or a name: 1-4, n e t u, f c s u, or Normal, Evolved, True, Ultra, like `-f ultra`\nWithout it, and without a form on the ID, a level you give picks the furthest form that level has unlocked", false),
        ("cat", "stats") => Voiced::new(prefix, "hg!cat (c) • Stats", "`hg!cat <unit> [s | g | t | d] ...`")
            .field("Pages", "`stats` (`s`): the statblock, the default\n`graph` (`g`): DPS at every range, out past both ends of what the unit reaches. Level, talents, orbs and Versus count as they do on stats\n`talents` (`t`): every talent, its level and what it does; lifts Normal or Evolved to True. Words after it are talents: `t all`, `t 10 10 5`, `t attack buff 5`\n`details` (`d`): description, evolve costs and combos", false)
            .field("`--level` (`-l`)", "`-l 50` or `-l 50+70`. Without it, a typical level for its rarity", false)
            .field("`--talents` (`-t`)", "`all`, `standard`, `ultra`, `none`, levels in order (`10 10 5`) or names (`Attack Buff 5`). Lifts Normal or Evolved to True", false)
            .field("Orbs", "Go with the talents: `orb` (`o`, `o:`) starts one, a grade, a trait and an effect in any order, like `t all orb S Red Attack Up o:Cash Back`\nThey fill the slots in order; `o1` or `o2` picks one. No grade is S, no trait is the first one the unit can use. A second slot opens at Lv60. Lifts Normal or Evolved to True. They show on every block and count in Versus Mode", false)
            .field("Uptime", "Freeze, Slow, Weaken and Curse show how much of the time they hold a target. A unit that dies after attacking goes by its recharge", false)
            .field("`--interactive` (`-i`), `--interactive-off`", BUTTONS_HELP, false),
        ("cat", "versus") => Voiced::new(prefix, "hg!cat (c) • Versus", "`hg!cat <unit> --versus ...`")
            .field("`--versus` (`-v`)", "Versus Mode. Alone it asks what against with a menu, with words it goes straight there. `-v` alone flips your Mode setting", false)
            .field("Against", "Traits (`red`, `black metal`), an enemy's name (`teacher bear`), `targets` (every trait the cat has something for), `traits`, `subtraits`, `all` or `none`\nAnything else is looked up as an enemy", false)
            .field("Hits and stats", "`hits` (`h`): `1`, `2`, `3`, `avg` or `all`\n`stats` (`s`): `base`, `avg` or `max` (`b`, `a`, `m`)\nAvg Stats averages procs in, Max Stats lands them all plus Strengthen, the kill boost and Weaken on a targeted foe", false)
            .field("Abilities", "An ability with a toggle turns it on: crit, savage, wave, surge, explosion, strengthen, kills, weaken, intensity, orb 1, orb 2\n`conjure:` (`c:`) in front turns on the spirit's instead, like `c:weaken`\n`orb:` (`o:`) in front turns on an orb by its name, like `o:berserker` or `o:cash back`", false)
            .field("`ask`", "The menu, with the rest filled in", false)
            .field("What changes", "Hitpoints become what it takes to kill the cat. Non-crit hits deal 1 to Metal. A Sage cuts crowd control unless the cat has Sage Slayer\nOutlines: green works, red doesn't or holds the cat back, orange means it has nothing for that trait; half and half works partly", false)
            .field("`--versus-off`", VERSUS_OFF_HELP, false)
            .field("Examples", "`hg!c 25 -v red relic hits all stats base strengthen`\n`hg!c bahamut cat -v teacher bear`\n`hg!c 25 -v ask red`", false),
        ("cat", "animation") => Voiced::new(prefix, "hg!cat (c) • Animation", "`hg!cat <unit> [a | anim] [type] ...`").field("Types", CLIPS, false).field("Flags", MOTION_FLAGS, false),
        ("cat", "buttons") => Voiced::new(prefix, "hg!cat (c) • Buttons", "To start, one blue Press to Customize This Card button sits under the card, and pressing it opens the rest. With Buttons on Interactive, or `-i`, they are there from the start. Three rows: the forms, the pages (Stats, Graph, Talents, Details), and Level, Build and Versus. Build and Versus open a panel only you can see: Build changes the talents and each orb's trait, effect and grade, Versus has an enemy search, the traits, the hits, the stats and which abilities and orbs count, and switches between Versus Mode and an Info Block. Green is what's set or shown, gray isn't available. Only you can press them"),
        ("cat", _) => Voiced::new(prefix, "hg!cat (c)", "`hg!cat <unit> [stats | animation] ...`")
            .field("Stats or animation", "An animation name or flag means animation, `--level` or `--talents` stats, and `s` or `a` decides outright. `g`, `t` and `d` open Graph, Talents and Details, so the dig animation is `dig` or `a d`, and the soul is `soul` or `a s`", false)
            .field("Examples", "`hg!c 137_u -l 50+70 -t all`\n`hg!c 44 t 10 5 -l 40`\n`hg!c bahamut cat d`\n`hg!c kasa jizo g -v targets`\n`hg!c bahamut cat -f normal`\n`hg!c jamiera cat a showcase -x webp`\n`hg!c 008 a walk -e -r 10~120`", false),
        ("enemy", "unit") => Voiced::new(prefix, "hg!enemy (e) • Unit", "What goes where `<unit>` is in `hg!enemy <unit> ...`")
            .field("ID", "`763`, `0763`, `763-e` or `763_E`. Without a command, the `e` says enemy", false)
            .field("Name", NAMES, false)
            .field("`--search` (`-s`)", SEARCHING, false),
        ("enemy", "stats") => Voiced::new(prefix, "hg!enemy (e) • Stats", "`hg!enemy <unit> [s | g | d] ...`")
            .field("Pages", "`stats` (`s`): the statblock, the default\n`graph` (`g`): DPS at every range, out past both ends of what the enemy reaches. Magnification and Versus count as they do on stats\n`details` (`d`): its description", false)
            .field("`--magnification` (`-m`)", "`-m 400` or `-m 400%`, and `-m 400/200` for hitpoints and attack", false)
            .field("`--versus` (`-v`)", "Versus Mode. Alone it asks with a menu, with words it goes straight there: `-v hits all stats max crit`\n`hits` (`h`): `1`, `2`, `3`, `avg` or `all`\n`stats` (`s`): `base`, `avg` or `max` (`b`, `a`, `m`)\nAn ability with a toggle turns it on: crit, savage, wave, surge, explosion, strengthen, weaken\n`ask`: the menu, with the rest filled in", false)
            .field("`--versus-off`", VERSUS_OFF_HELP, false)
            .field("`--interactive` (`-i`), `--interactive-off`", BUTTONS_HELP, false),
        ("enemy", "animation") => Voiced::new(prefix, "hg!enemy (e) • Animation", "`hg!enemy <unit> [a | anim] [type] ...`").field("Types", CLIPS, false).field("Flags", MOTION_FLAGS, false),
        ("enemy", "buttons") => Voiced::new(prefix, "hg!enemy (e) • Buttons", "To start, one blue Press to Customize This Card button sits under the card, and pressing it opens the rest. With Buttons on Interactive, or `-i`, they are there from the start. Two rows: the pages (Stats, Graph, Details), and Magnification and Versus. Versus works as it does for cats, without the traits. Green is what's set or shown. Only you can press them"),
        ("enemy", _) => Voiced::new(prefix, "hg!enemy (e)", "`hg!enemy <unit> [stats | animation] ...`")
            .field("Stats or animation", "An animation name or flag means animation, `--magnification` stats, and `s` or `a` decides outright. `g` and `d` open Graph and Details, so the dig animation is `dig` or `a d`, and the soul is `soul` or `a s`", false)
            .field("Examples", "`hg!e akaza -m 400`\n`hg!e akaza d`\n`hg!e kory g`\n`hg!e 763 a attack -c -w`", false),
        ("stage", _) => Voiced::new(prefix, "hg!stage (s)", "`hg!stage <name> ...`")
            .field("What you get", prose::PAGE_STAGE.said(prose), false)
            .field("Name", "Spaces are fine and close spellings match; a name several stages share lists them. `--search` (`-s`) lists the closest, 24 to a page, and a number after it, 1 to 100, sets how close", false)
            .field("ID", "Prefix, map and stage: `R 001 02`, `R-1-2`, `r001_02` and `R1 2` are the same. A file's prefix works too, so `RN 0 7` is `N 0 7`. `SOL`, `UL` and `ZL` are the legend sagas: `ZL 24 2`", false)
            .field("`--crowns 2` (`-c`)", "1 to 4; the lowest open one without it", false)
            .field("`--interactive` (`-i`), `--interactive-off`", "Its buttons from the start or none at all, this time only. To start, one blue Press to Customize This Card button opens them: the crowns, and ◀ ▶ to walk the map's stages. The count between the arrows asks which stage, in a list only you can see. Only you can press them", false)
            .field("`--plate Steel Forge` (`-p`, `--nameplate`)", &plate_help("stage"), false)
            .field("Examples", "`hg!stage earthshaker`\n`hg!s sleeping lion -c 4`\n`hg!s moon -s`\n`hg!s -p Steel Forge Lv.7`", false),
        ("map", _) => Voiced::new(prefix, "hg!map (m)", "`hg!map <name | ID> ...`")
            .field("What you get", prose::PAGE_MAP.said(prose), false)
            .field("Name", "Spaces are fine and close spellings match; a name several maps share lists them. `--search` (`-s`) lists the closest, 24 to a page", false)
            .field("ID", "Prefix and map: `R 100`, `R-100`, `r100`. `RN 0` is `N 0`. `SOL`, `UL` and `ZL` are the legend sagas: `ZL 24`", false)
            .field("`--crowns 2` (`-c`)", "1 to 4, for the stage you pick", false)
            .field("`--interactive` (`-i`), `--interactive-off`", "The stage you pick comes with its buttons from the start or with none at all, this time only", false)
            .field("Invasions", "An invasion is a map of its own, marked Invasion: `hg!map laboratory of relics` offers both", false)
            .field("`--plate Steel Foundry` (`-p`, `--nameplate`)", &plate_help("map"), false)
            .field("Examples", "`hg!map the legend begins`\n`hg!m N 0 -c 4`\n`hg!m empire of cats ch. 1`\n`hg!m -p Steel Foundry`", false),
        ("background", _) => Voiced::new(prefix, "hg!background (bg, b)", "`hg!background <ID | stage | map> ...`")
            .field("What you get", prose::PAGE_BACKGROUND.said(prose), false)
            .field("Flags", "`--seed 100` (`-e`): which random run a moving background plays\n`--range 0~299` (`-r`): frames of a moving one; one number is one frame\n`--offset 100 50` (`-o`): moves the view right and up; negatives go left and down\n`--dimensions 800x600` (`-d`): the size, 960x640 to start, up to 4096 a side and 4 megapixels\n`--format webp` (`-x`), `--quality 90` (`-q`), `--compress 30` (`-p`): as for animations", false)
            .field("Stage or map", "A stage's name or ID (`N 0 7`) sends its background; a map's name or ID (`N 0`) lists its stages first. Your flags carry over, and `--search` (`-s`) works here too", false)
            .field("Examples", "`hg!bg 0`\n`hg!bg 12 -x gif -d 1920x640`\n`hg!bg 197 -e 7 -r 0~149`\n`hg!bg 2 -o 400 100 -d 800x600`\n`hg!bg earthshaker -x webp`\n`hg!bg the legend begins`", false),
        ("audio", _) => Voiced::new(prefix, "hg!audio (a)", "`hg!audio <ID | name | stage | map> ...`")
            .field("What you get", prose::PAGE_AUDIO.said(prose), false)
            .field("Track name", "A track answers to every name the wiki lists for it: `apollo kessen`, `apollo showdown` and `アポロ決戦` are all track 49", false)
            .field("Stage or map", "A stage's name or ID (`N 0 7`) sends the music it starts with; a map's lists its stages first. `--search` (`-s`) works here too", false)
            .field("`--boss` (`-b`)", "The boss theme instead. A stage with both gets Standard and Boss buttons", false)
            .field("Examples", "`hg!audio 5`\n`hg!a 7`\n`hg!a apollo showdown`\n`hg!a earthshaker`\n`hg!a earthshaker -b`\n`hg!a the legend begins`", false),
        ("transmute", _) => Voiced::new(prefix, "hg!transmute (t)", "`hg!transmute [png | yaml | wikitext] ...`")
            .field("What you get", prose::PAGE_TRANSMUTE.said(prose), false)
            .field("File", "Attach a lineup's PNG, YAML or WikiText, or reply to a message that has one. A PNG must be the file Hagane exported, not a screenshot", false)
            .field("Format", "`png` (`image`, `img`, `p`), `yaml` (`yml`, `y`) or `wikitext` (`wiki`, `wt`, `w`). Without one, a PNG becomes YAML and text becomes a PNG", false)
            .field("`--text` (`-t`)", "YAML or WikiText as a message instead of a file; a long one still comes as a file", false)
            .field("WikiText", "Keeps no tech, treasures, Cat Base level or Aku Altar Seal", false)
            .field("Examples", "`hg!transmute yaml`\n`hg!t wikitext -t`\n`hg!t`", false),
        ("settings", _) => Voiced::new(prefix, "hg!settings (set)", prose::PAGE_SETTINGS.said(prose))
            .field("Language", "Every language the game data has; it also sets which names searches match", false)
            .field("Format", "AVIF (to start, and smallest), WebP or GIF, for animations", false)
            .field("Default form", "What a bare ID gets. True to start, or the next form down", false)
            .field("Search", "Preferred (to start): a name gets your default form, or a higher one if you type that form's name. Exact: a form's exact name gets that form", false)
            .field("Buttons", "Dormant (to start): one button under a card opens the rest. Interactive: every button from the start. Off: cards come alone", false)
            .field("Mode", "Info (to start): base stats and every hit. Versus: Versus Mode every time, at Avg Stats and Avg Hits. `-v` turns it around for one request", false)
            .field("Prefix", "What goes before a command, `hg!` for you now. Up to 16 characters, no spaces, and an emoji counts as one. From chat any emoji works: `hg!settings prefix 🐱`. The form reads a server emoji typed as `:name:`. Leave it empty to go back to `{default}`, which always works, and so do mentioning me and `/`", false)
            .field("Prose", "Human (to start) or Tsundere: how I word things. The facts stay the same", false)
            .field("Aliases", "Your own names for things, up to 50, like `Dasli` for `Kasli the Bane`. An alias beats a real name and keeps what follows it. Show lists them; Remove takes one out or resets them", false)
            .field("From chat", "`hg!settings <setting> <value>` changes one without the buttons, and the setting alone says what it can be: `hg!settings format webp`, `hg!settings language ja`, `hg!settings form evolved`. Aliases go `hg!settings alias add Dasli = Kasli the Bane`, `alias remove Dasli` and `alias show`", false),
        ("popular", _) => Voiced::new(prefix, "hg!popular (p)", prose::PAGE_POPULAR.said(prose))
            .field("One list", "`hg!popular enemy`, `stage` or `audio`, or short: `hg!p e`, `s` or `a`. Cats if none is given", false)
            .field("One rank", "`hg!popular Bahamut`, or short: `hg!p Bahamut`. Put the kind first to be sure: `hg!p c Bahamut`, `hg!p e Doge`, `hg!p a 5`. A map (`m`) lists its stages to pick from. IDs, aliases and `--search` (`-s`) work too, and a name that fits more than one thing asks which. `#?` means nobody asked for it yet", false),
        ("feed", _) => Voiced::new(prefix, "hg!feed (f)", "`hg!feed [set | remove] <notice> [channel]`")
            .field("What you get", prose::PAGE_FEED.said(prose), false)
            .field("Notice", "`website` (`web`, `w`): new game data on the website\n`bot` (`b`): the same data once I've loaded it, with what's new in me\n`status` (`st`): I'm back after a minute or more offline, and for how long\n`leaks` (`leak`, `l`): new enemies or maps on the Japanese game server, which fills up about two hours before an update\n`all` (`a`): a new game version in any region\n`en` (`global`, `english`, `e`, `g`), `jp` (`japanese`, `ja`, `j`), `kr` (`korean`, `ko`, `k`), `tw` (`taiwan`, `t`): a new game version in that region", false)
            .field("`set` (`s`)", "Starts a notice in a channel, and is what happens when you leave the word out. Link the channel, or type part of its name to pick from the ones that match. With nothing after the notice, you pick from every channel I can see", false)
            .field("`remove` (`r`)", "Stops a notice in a channel. Link the channels, type part of a name, or leave it empty to pick from the channels that get it. `all` after the notice stops it in every channel of the server", false)
            .field("Permissions", "You need Manage Webhooks in the channel. I need View Channel, Send Messages and Embed Links there", false)
            .field("Examples", "`hg!feed`\n`hg!f w #updates`\n`hg!f s b #updates`\n`hg!f set all`\n`hg!f s status bot-status`\n`hg!f leaks #updates`\n`hg!f r kr`\n`hg!f remove all all`", false),
        ("update", _) if rank.trusted() => Voiced::new(prefix, "hg!update (u)", "`hg!update <cats | forms | talents | enemies | story | all> [--region jp | global] ...`")
            .field("What it does", prose::PAGE_UPDATE.said(prose), false)
            .field("`cats` (`c`)", "Every new cat, in its highest form at a typical level\n`--form` (`-f`): that form, or the next one down\n`--level` (`-l`): `50`, `50+70` or `max`\n`--page` (`-p`): `abilities` (`a`), `graph` (`g`), `talents` (`t`) or `details` (`d`)", false)
            .field("`forms` (`f`)", "Every new True and Ultra form, with all its talents\n`--talents` (`-t`): `all` (`a`), `standard` (`s`), `ultra` (`u`) or `none` (`n`)\n`--level` (`-l`) and `--page` (`-p`) as for cats", false)
            .field("`talents` (`t`)", "The talents page of every unit that gained talents, in its highest form\n`--level` (`-l`) and `--page` (`-p`) as for cats, so `-p abilities` is the statblock with every talent on", false)
            .field("`enemies` (`e`)", "Every new enemy at 100%\n`--magnification` (`-m`): `400`, `400%/200%` or `max`, the strongest a stage sends it at\n`--page` (`-p`): `abilities` (`a`), `graph` (`g`) or `description` (`d`)", false)
            .field("`story` (`s`)", "Every new chapter of Stories of Legend, Uncanny Legends and Zero Legends, one message a chapter with every stage\n`--crown` (`-c`): only the chapters that gained that crown, drawn at it. 2 to 4, or nothing for the highest new one", false)
            .field("`all` (`a`)", "Every part above in that order. It only takes `--region`", false)
            .field("`--region` (`-r`)", "`jp` (`ja`, `japan`) or `global` (`gl`, `en`, `kr`, `tw`), on any part. Japan and the global version each keep their own update. Without it, the one that began last", false)
            .field("What counts as new", "Japan: new to the game data, or named in Japanese for the first time\nGlobal: named for the first time in English, Korean or Taiwanese, so a unit Japan already had is new here once it is localized\nA reworded name does not count. New talents and crowns are Japan's, since the game data keeps one copy for every region\nA patch release adds to its region's update, and the next minor version starts a new one", false)
            .field("Examples", "`hg!update cats`\n`hg!u c -p details`\n`hg!u f -t none -l max`\n`hg!u t -p abilities`\n`hg!u e -m max -r jp`\n`hg!u s -c`\n`hg!u all -r global`", false),
        ("whitelist", _) if rank.admin() => Voiced::new(prefix, "hg!whitelist (wl)", "`hg!whitelist [add | remove | list] [server | user] <ID, mention or name>`")
            .field("What it does", prose::PAGE_WHITELIST.said(prose), false)
            .field("Order", "`add` (`a`), `remove` (`r`) and `server` (`s`), `user` (`u`) go in either order. Leave the verb out and it's `add`; leave the kind out and I work it out: a mention is a user, an ID is a server I'm in or a user Discord knows, and removing looks in both lists", false)
            .field("`add`", "Takes an ID or a mention. A server I'm not in yet needs `server` said, since I can't look it up", false)
            .field("`remove`", "Takes an ID, a mention or a name as `list` shows it. With only `server` or `user` after it you pick from a list. Removing a server I'm in makes me leave it", false)
            .field("`list` (`l`)", "Every server and user on the whitelist, 20 lines to a page. It's also what you get with nothing after the command", false)
            .field("Examples", "`hg!wl`\n`hg!wl @someone`\n`hg!wl a 1456204440951455786`\n`hg!wl server add 1456204440951455786`\n`hg!wl r Hagane`\n`hg!wl r u`", false),
        ("website", _) => Voiced::new(prefix, "hg!website (web, w)", prose::PAGE_WEBSITE.said(prose)),
        ("invite", _) => Voiced::new(prefix, "hg!invite (inv, i)", prose::PAGE_INVITE.said(prose)),
        ("legal", _) => Voiced::new(prefix, "hg!legal (license, l)", prose::PAGE_LEGAL.said(prose)),
        ("help", _) => Voiced::new(prefix, "hg!help (h)", prose::PAGE_HELP.said(prose)),
        _ => {
            let home = Voiced::new(prefix, "Hagane", prose::HELP_HOME.said(prose))
                .field("`hg!cat` (`c`)", prose::HOME_CAT.said(prose), false)
                .field("`hg!enemy` (`e`)", prose::HOME_ENEMY.said(prose), false)
                .field("`hg!stage` (`s`)", prose::HOME_STAGE.said(prose), false)
                .field("`hg!map` (`m`)", prose::HOME_MAP.said(prose), false)
                .field("`hg!background` (`bg`, `b`)", prose::HOME_BACKGROUND.said(prose), false)
                .field("`hg!audio` (`a`)", prose::HOME_AUDIO.said(prose), false)
                .field("`hg!transmute` (`t`)", prose::HOME_TRANSMUTE.said(prose), false)
                .field("`hg!popular` (`p`)", prose::HOME_POPULAR.said(prose), false)
                .field("`hg!settings` (`set`)", prose::HOME_SETTINGS.said(prose), false)
                .field("`hg!feed` (`f`)", prose::HOME_FEED.said(prose), false)
                .field("`hg!website` (`web`, `w`)", prose::HOME_WEBSITE.said(prose), false)
                .field("`hg!invite` (`inv`, `i`)", prose::HOME_INVITE.said(prose), false)
                .field("`hg!legal` (`license`, `l`)", prose::HOME_LEGAL.said(prose), false);
            let home = if rank.trusted() { home.field("`hg!update` (`u`)", prose::HOME_UPDATE.said(prose), false) } else { home };
            let home = if rank.admin() { home.field("`hg!whitelist` (`wl`)", prose::HOME_WHITELIST.said(prose), false) } else { home };

            home.field("`hg!help` (`h`)", prose::HOME_HELP.said(prose), false)
        }
    };

    voiced.embed
}

#[cfg(test)]
mod tests {
    use super::*;

    // Help speaks in the reader's own prefix, and only names hg! where it means the default.
    #[test]
    fn help_uses_the_readers_prefix() {
        let voiced = |page: &str, section: &str, prefix: &str, prose: Prose| serde_json::to_string(&help_page(page, section, prefix, prose, Rank::Admin)).unwrap();
        let shown = |page: &str, prefix: &str| voiced(page, section_of(page, ""), prefix, Prose::Human);

        for (page, _) in pages(Rank::Admin) {
            for section in sections(page).iter().map(|(key, _)| *key).chain([""]) {
                for prose in Prose::ALL {
                    assert!(!voiced(page, section, "hg!", prose).contains(DEFAULT_PREFIX), "{page} {section}");
                    assert_eq!(voiced(page, section, "hagane", prose).matches("hg!").count(), usize::from(page == "settings"), "{page} {section}");
                }
            }
        }

        assert!(voiced(HOME, "", "hagane", Prose::Tsundere).contains("Use `hagane`, mention me, reply to me, DM me, or use `/`. I-It's not like I'm happy when you do!"));

        assert!(shown("cat", "hagane").contains("`haganecat <unit>"));
        assert!(shown("cat", "hg!").contains("`hg!cat <unit>"));
        assert!(shown("settings", "hagane").contains("go back to `hg!`"));
    }

    // Every help page carries the list of commands with its own page picked, and Cat and Enemy add a list of their sections under it.
    #[test]
    fn help_pages_are_switched_from_lists() {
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

        assert_eq!(lists(HOME, ""), [("help|1|".to_owned(), commands.clone(), vec!["Home".to_owned()])]);
        assert_eq!(lists("audio", ""), [("help|1|".to_owned(), commands.clone(), vec!["Audio".to_owned()])]);
        assert_eq!(
            lists("cat", "stats"),
            [("help|1|".to_owned(), commands.clone(), vec!["Cat".to_owned()]), ("help|1|cat".to_owned(), ["General", "Unit", "Stats", "Versus", "Animation", "Buttons"].map(str::to_owned).to_vec(), vec!["Stats".to_owned()])]
        );
        assert_eq!(lists("enemy", GENERAL)[1], ("help|1|enemy".to_owned(), ["General", "Unit", "Stats", "Animation", "Buttons"].map(str::to_owned).to_vec(), vec!["General".to_owned()]));
        assert_eq!((section_of("cat", ""), section_of("cat", "stats"), section_of("cat", "anim"), section_of("cat", "nonsense"), section_of("enemy", "buttons"), section_of("audio", "unit")), (GENERAL, "stats", "animation", GENERAL, "buttons", ""));
        assert_eq!((section_of("cat", "versus"), section_of("cat", "v"), section_of("enemy", "versus")), ("versus", "versus", GENERAL), "enemies keep Versus on their stats page");

        for (page, _) in pages(Rank::Admin) {
            for section in sections(page).iter().map(|(key, _)| *key).chain([""]) {
                let embed = serde_json::to_value(help_page(page, section_of(page, section), "hg!", Prose::Tsundere, Rank::Admin)).unwrap();
                let fields = embed["fields"].as_array().cloned().unwrap_or_default();

                assert!(embed["description"].as_str().is_some_and(|text| !text.is_empty() && text.len() <= 4096), "{page} {section}");
                assert!(fields.iter().all(|field| field["value"].as_str().is_some_and(|text| !text.is_empty() && text.len() <= 1024)), "{page} {section}");
                assert!(help_rows(1, page, section).len() <= 5);
            }
        }
    }

    // The whitelist page is only there for an admin: in the list, on the home page, and when asked for by name.
    #[test]
    fn only_admins_see_the_whitelist_page() {
        let owner = 1360862647578394704;
        let listed = |asker: u64| serde_json::to_string(&help_rows(asker, HOME, "")).unwrap().contains(r#""label":"Whitelist""#);
        let home = |rank: Rank| serde_json::to_string(&help_page(HOME, "", "hg!", Prose::Human, rank)).unwrap().contains("hg!whitelist");

        assert!(listed(owner) && home(Rank::Admin) && canonical("wl", Rank::Admin) == Some("whitelist"));
        assert!(!listed(1) && !home(Rank::Trusted) && canonical("whitelist", Rank::Trusted).is_none());
        assert_eq!(pages(Rank::Admin).last(), Some(&("help", "Help")), "Help stays last");
        assert_eq!(serde_json::to_string(&help_page("whitelist", "", "hg!", Prose::Human, Rank::Anyone)).unwrap(), serde_json::to_string(&help_page(HOME, "", "hg!", Prose::Human, Rank::Anyone)).unwrap());
    }

    // The update page is for the people who may draw one: admins and whitelisted users, nobody else.
    #[test]
    fn only_trusted_people_see_the_update_page() {
        let home = |rank: Rank| serde_json::to_string(&help_page(HOME, "", "hg!", Prose::Human, rank)).unwrap().contains("hg!update");
        let listed = |rank: Rank| pages(rank).contains(&TRUSTED_PAGE);

        assert!([Rank::Trusted, Rank::Admin].into_iter().all(|rank| home(rank) && listed(rank) && canonical("u", rank) == Some("update")));
        assert!(!home(Rank::Anyone) && !listed(Rank::Anyone) && canonical("update", Rank::Anyone).is_none());
    }
}
