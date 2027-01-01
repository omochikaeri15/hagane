use crate::discord::plates::MARKS;

pub(super) const GENERAL: &str = "general";
const GENERAL_LABEL: &str = "General";
const FLAGS: &str = "Flags";
const KEYWORDS: &str = "Keywords";

pub(super) struct Part {
    pub(super) key: &'static str,
    pub(super) label: &'static str,
    pub(super) header: &'static str,
    pub(super) about: String,
    pub(super) lists: Vec<(&'static str, Vec<(&'static str, &'static str)>)>,
    pub(super) examples: Vec<&'static str>,
}

impl Part {
    fn general(header: &'static str, about: impl Into<String>) -> Self {
        Self::named(GENERAL, GENERAL_LABEL, header, about)
    }

    fn named(key: &'static str, label: &'static str, header: &'static str, about: impl Into<String>) -> Self {
        Self { key, label, header, about: about.into(), lists: Vec::new(), examples: Vec::new() }
    }

    fn list(mut self, title: &'static str, entries: &[(&'static str, &'static str)]) -> Self {
        self.lists.push((title, entries.to_vec()));
        self
    }

    fn flags(self, entries: &[(&'static str, &'static str)]) -> Self {
        self.list(FLAGS, entries)
    }

    fn keywords(self, entries: &[(&'static str, &'static str)]) -> Self {
        self.list(KEYWORDS, entries)
    }

    fn examples(mut self, examples: &[&'static str]) -> Self {
        self.examples = examples.to_vec();
        self
    }
}

const SEARCH: (&str, &str) = ("`--search` (`-s`)", "Lists the closest names to pick from, 24 to a page. A number after it, 1 to 100, sets how close a name must be, 86 to start.");
const VERSUS_ON: (&str, &str) = ("`--versus` (`-v`)", "Turns Versus Mode on. Alone it asks what against with a menu, and `-v` alone flips your Mode setting.");
const VERSUS_OFF: (&str, &str) = ("`--versus-off`", "An Info Block this time: base stats, every hit, nothing switched.");
const VERSUS_SEE: (&str, &str) = ("`--versus` (`-v`)", "Versus Mode, which has its own part of this page.");
const BUTTONS_ON: (&str, &str) = ("`--interactive` (`-i`)", "Every button from the start, this time only. `-i` goes to Interactive, or to Off when Interactive is your Buttons setting.");
const BUTTONS_OFF: (&str, &str) = ("`--interactive-off`", "No buttons at all, this time only.");
const FORMAT: (&str, &str) = ("`--format` (`-x`)", "`avif` (`a`), `webp` (`w`), or `gif` (`g`), this time only.");
const QUALITY: (&str, &str) = ("`--quality` (`-q`)", "0 to 100, 80 to start.");
const COMPRESS: (&str, &str) = ("`--compress` (`-p`)", "0 to 100, 0 to start. More compression makes a smaller file and takes longer.");
const HITS: (&str, &str) = ("`hits` (`h`)", "Which hits count: `1`, `2`, `3`, `avg`, or `all`.");
const ASK: (&str, &str) = ("`ask`", "Opens the menu with the rest filled in.");

const TYPES: [(&str, &str); 8] = [
    ("`attack` (`atk`, `a`)", "The attack, and what you get when you name no type."),
    ("`idle` (`i`), `walk` (`w`), `knockback` (`kb`, `k`)", "The other three everyday animations."),
    ("`showcase` (`sh`, `sc`)", "Walk, idle, attack, and knockback one after the other."),
    ("`burrow` (`bur`, `b`), `dig` (`d`), `surface` (`sf`, `rise`, `r`)", "Going underground, moving there, and coming back up."),
    ("`spirit` (`sp`, `c`, `conjure`)", "The spirit the unit conjures."),
    ("`soul` (`s`)", "The unit's soul, only when it has a unique one."),
    ("`spawn` (`sn`), `summon` (`su`)", "The unit's own entrance, and the effect it enters with."),
    ("`model` (`m`)", "A still picture of the unit."),
];

const MOTION: [(&str, &str); 8] = [
    ("`--range` (`-r`)", "The frames to export, like `0~30`, wrapping around the loop. One number is one frame, and showcases and models take none."),
    ("`--loop` (`-e`)", "Finds a perfect loop, for walk and idle only. `min 15`, `max 200`, and `diff 30` after it tune the search."),
    FORMAT,
    ("`--background` (`-b`)", "Solid gray behind the unit instead of transparent."),
    QUALITY,
    COMPRESS,
    ("`--cull` (`-u`)", "The bounds cull in percent, like `40`, for long beams and faint effects."),
    ("`--combat` (`-c`), `--rig` (`-g`), `--world` (`-w`), `--origin` (`-o`)", "Debug overlays drawn over the animation."),
];

fn animation() -> Part {
    Part::named("animation", "Animation", "Animation (a, anim)", "An animation of the unit, sent as a file. Name a type after it, or none for the attack. A type or an animation flag on its own also means animation. Since `s`, `g`, `t`, and `d` open pages, the soul is `soul` or `a s`, and the dig is `dig` or `a d`.").list("Types", &TYPES).flags(&MOTION)
}

fn nameplate(place: &str) -> Part {
    Part::named("nameplate", "Nameplate", "Nameplate (-p, --plate, --nameplate)", format!("Draws text as a custom {place} nameplate instead of finding a {place}. It is a 256x64 PNG lettered like the game's, with a long name squished the way the game squishes one. English letters, digits, and `{MARKS}` only.")).flags(&[("`--plate` (`-p`, `--nameplate`)", "Everything after it is the text to letter.")])
}

fn cat() -> Vec<Part> {
    vec![
        Part::general("hg!cat (c)", "A cat's card or animation, by ID or by name. An ID takes a form, like `25-3` or `25_t`, and a bare ID gets your default form or the next one down. A name takes spaces and close spellings, and a unit with no English name also answers to its Battle Cats Wiki name. Name a part after the unit, or none for its stats.")
            .flags(&[("`--form` (`-f`)", "Picks the form: 1-4, `n e t u`, `f c s u`, or Normal, Evolved, True, Ultra. Without it, a level you give picks the furthest form that level has unlocked."), SEARCH])
            .examples(&["hg!c 25", "hg!c 25-3", "hg!c bahamut cat -f normal", "hg!c kasli -s", "hg!bahamut"]),
        Part::named("stats", "Stats", "Stats (s, stat)", "The statblock: every stat and ability at one level. It is what you get when you name no part. Freeze, Slow, Weaken, and Curse show how much of the time they hold a target.")
            .flags(&[
                ("`--level` (`-l`)", "The level, like `50`, `50+70`, or `max`. Without it, a typical level for the unit's rarity."),
                ("`--talents` (`-t`)", "Turns talents on: `all`, `standard`, `ultra`, `none`, levels in order (`10 10 5`), or names (`Attack Buff 5`). Lifts Normal or Evolved to True."),
                VERSUS_SEE,
                VERSUS_OFF,
            ])
            .keywords(&[("`orb` (`o`, `o:`)", "Goes after the talents and starts an orb: a grade, a trait, and an effect in any order. Orbs fill the slots in order, and `o1` or `o2` picks one.")])
            .examples(&["hg!c 25 -l 50", "hg!c 44 -l max", "hg!c 137 -l 50+70 -t all", "hg!c 137 -t attack buff 5", "hg!c 137 -t all orb S Red Attack Up"]),
        Part::named("graph", "Graph", "Graph (g)", "DPS at every range, out past both ends of what the unit reaches. Level, talents, orbs, and Versus count as they do on Stats.")
            .flags(&[("`--level` (`-l`)", "The level the graph is drawn at, as on Stats."), ("`--talents` (`-t`)", "The talents and orbs that count, as on Stats."), ("`--versus` (`-v`)", "Draws the graph against a trait or an enemy.")])
            .examples(&["hg!c 25 g", "hg!c kasa jizo g -l 40", "hg!c kasa jizo g -v targets"]),
        Part::named("talents", "Talents", "Talents (t)", "Every talent, its level, and what it does. Words after it are talents: presets, levels in order, or names. It lifts Normal or Evolved to True.").flags(&[("`--level` (`-l`)", "The level the card is drawn at, like `50+70` or `max`.")]).examples(&["hg!c 44 t", "hg!c 137 t all", "hg!c 44 t 10 5 -l 40"]),
        Part::named("details", "Details", "Details (d, description)", "The unit's description, evolve costs, and combos.").examples(&["hg!c bahamut cat d", "hg!c 25 details", "hg!c 137_u d"]),
        Part::named("versus", "Versus", "Versus (-v)", "Versus Mode: the card against what you name after `--versus`. Hitpoints become what it takes to kill the cat, non-crit hits deal 1 to Metal, and a Sage cuts crowd control unless the cat has Sage Slayer. Outlines: green works, red doesn't or holds the cat back, orange has nothing for that trait, half and half works partly.")
            .flags(&[VERSUS_ON, VERSUS_OFF])
            .keywords(&[
                ("Traits", "`red`, `black metal`, and so on. `targets` is every trait the cat has something for, and `traits`, `subtraits`, `all`, and `none` work too."),
                ("An enemy", "Anything that is not a trait is looked up as an enemy, like `teacher bear`."),
                HITS,
                ("`stats` (`s`)", "`base`, `avg`, or `max` (`b`, `a`, `m`). Avg averages procs in, and Max lands them all plus Strengthen, the kill boost, and Weaken on a targeted foe."),
                ("Abilities", "Naming one the unit has turns it on: crit, savage, wave, surge, explosion, strengthen, kills, weaken, intensity, orb 1, orb 2. One the unit lacks does nothing."),
                ("`conjure:` (`c:`)", "In front of an ability it turns on the spirit's instead, like `c:weaken`."),
                ("`orb:` (`o:`)", "Turns on an orb the cat is wearing by its name, like `o:berserker` or `o:cash back`."),
                ASK,
            ])
            .examples(&["hg!c 25 -v red", "hg!c 25 -v red relic hits all stats base", "hg!c bahamut cat -v teacher bear", "hg!c 441 -v black strengthen", "hg!c 728 -v c:weaken"]),
        animation().examples(&["hg!c 25 a", "hg!c jamiera cat a showcase -x webp", "hg!c 008 a walk -e -r 10~120", "hg!c 728 a spirit", "hg!c 204 sn"]),
        Part::named("buttons", "Buttons", "Buttons", "One blue Press to Customize This Card button sits under a card and opens the rest. Three rows: the forms, the pages, and Level, Build, and Versus. Build and Versus open a panel only you can see: Build changes talents and orbs, Versus picks what the card is against. Green is set or shown, gray isn't available, and only you can press them.").flags(&[BUTTONS_ON, BUTTONS_OFF]).examples(&["hg!c 25 -i", "hg!c 25 g -i", "hg!c 25 --interactive-off"]),
    ]
}

fn enemy() -> Vec<Part> {
    vec![
        Part::general("hg!enemy (e)", "An enemy's card or animation, by ID or by name. An ID is `763`, `0763`, `763-e`, or `763_E`, and without a command the `e` is what says enemy. A name takes spaces and close spellings, and an enemy with no English name also answers to its Battle Cats Wiki name. Name a part after the unit, or none for its stats.").flags(&[SEARCH]).examples(&["hg!e akaza", "hg!e 763", "hg!e teacher bear -s", "hg!763-e"]),
        Part::named("stats", "Stats", "Stats (s, stat)", "The statblock: every stat and ability at one magnification. It is what you get when you name no part.")
            .flags(&[("`--magnification` (`-m`)", "The strength, like `400`, `400%`, or `400/200` for hitpoints and attack. `max` is the strongest any stage sends it at."), VERSUS_SEE, VERSUS_OFF])
            .examples(&["hg!e akaza -m 400", "hg!e akaza -m 400/200", "hg!e akaza -m max"]),
        Part::named("graph", "Graph", "Graph (g)", "DPS at every range, out past both ends of what the enemy reaches. Magnification and Versus count as they do on Stats.")
            .flags(&[("`--magnification` (`-m`)", "The strength the graph is drawn at, as on Stats."), ("`--versus` (`-v`)", "Draws the graph in Versus Mode.")])
            .examples(&["hg!e kory g", "hg!e akaza g -m 400", "hg!e kory g -v hits all"]),
        Part::named("details", "Details", "Details (d, description)", "The enemy's description.").examples(&["hg!e akaza d", "hg!e 763 details", "hg!e kory d"]),
        Part::named("versus", "Versus", "Versus (-v)", "Versus Mode for an enemy: which hits and which stats the card shows, with no traits to pick.")
            .flags(&[VERSUS_ON, VERSUS_OFF])
            .keywords(&[HITS, ("`stats` (`s`)", "`base`, `avg`, or `max` (`b`, `a`, `m`)."), ("Abilities", "Naming one the enemy has turns it on: crit, savage, wave, surge, explosion, strengthen, weaken. One it lacks does nothing."), ASK])
            .examples(&["hg!e akaza -v hits 1", "hg!e kory -v wave", "hg!e manic island cat -v hits all stats max crit", "hg!e akaza -v ask"]),
        animation().examples(&["hg!e 763 a attack -c -w", "hg!e akaza a idle -x gif", "hg!e doge a walk -e", "hg!e 284 a burrow", "hg!e 427 a surface"]),
        Part::named("buttons", "Buttons", "Buttons", "One blue Press to Customize This Card button sits under a card and opens the rest. Two rows: the pages, and Magnification and Versus. Versus works as it does for cats, without the traits. Green is set or shown, and only you can press them.").flags(&[BUTTONS_ON, BUTTONS_OFF]).examples(&["hg!e akaza -i", "hg!e kory g -i", "hg!e akaza --interactive-off"]),
    ]
}

fn stage() -> Vec<Part> {
    vec![
        Part::general("hg!stage (s)", "A stage's page as a card: its information, drops, and every enemy it sends. A long one comes as several cards, with the enemies after the first. Find it by name, where close spellings match and a shared name lists the stages, or by ID: prefix, map, and stage, so `R 001 02`, `R-1-2`, and `r001_02` are the same. A file's prefix works too (`RN 0 7` is `N 0 7`), and `SOL`, `UL`, and `ZL` are the legend sagas.")
            .flags(&[("`--crowns` (`-c`)", "The crown to draw it at, 1 to 4. Without it, the lowest one that is open."), SEARCH])
            .examples(&["hg!s earthshaker", "hg!s sleeping lion -c 4", "hg!s N 0 7", "hg!s ZL 24 2", "hg!s moon -s"]),
        nameplate("stage").examples(&["hg!s -p Steel Forge", "hg!s -p Steel Forge Lv.7", "hg!s --plate What's Next?"]),
        Part::named("buttons", "Buttons", "Buttons", "One blue Press to Customize This Card button opens them: the crowns, and ◀ ▶ to walk the map's stages. The count between the arrows asks which stage, in a list only you can see. Only you can press them.").flags(&[BUTTONS_ON, BUTTONS_OFF]).examples(&["hg!s earthshaker -i", "hg!s sleeping lion -c 4 -i", "hg!s earthshaker --interactive-off"]),
    ]
}

fn map() -> Vec<Part> {
    vec![
        Part::general("hg!map (m)", "Finds a map and lists its stages for you to pick from. The stage you pick comes the way `hg!stage` sends it. Find the map by name or by ID: prefix and map, so `R 100`, `R-100`, and `r100` are the same, `RN 0` is `N 0`, and `SOL`, `UL`, and `ZL` are the legend sagas. An invasion is a map of its own, marked Invasion, so a name both share offers both.")
            .flags(&[("`--crowns` (`-c`)", "The crown for the stage you pick, 1 to 4."), SEARCH, ("`--interactive` (`-i`), `--interactive-off`", "The stage you pick comes with its buttons from the start, or with none at all, this time only.")])
            .examples(&["hg!m the legend begins", "hg!m N 0 -c 4", "hg!m ZL 24", "hg!m legend -s"]),
        nameplate("map").examples(&["hg!m -p Steel Foundry", "hg!m -p Area 22", "hg!m --nameplate Cats & Dogs"]),
    ]
}

fn background() -> Vec<Part> {
    vec![
        Part::general("hg!background (bg, b)", "The background with that ID, as the game shows it on a 960 by 640 screen. One that moves comes as an animation, and one that doesn't comes as a single picture. A stage's name or ID (`N 0 7`) sends its background, and a map's lists its stages first.")
            .flags(&[
                ("`--seed` (`-e`)", "Which random run a moving background plays, like `100`."),
                ("`--range` (`-r`)", "The frames of a moving one, like `0~299`. One number is one frame."),
                ("`--offset` (`-o`)", "Moves the view right and up, like `100 50`. Negatives go left and down."),
                ("`--dimensions` (`-d`)", "The size, like `800x600`. It starts at 960x640 and goes up to 4096 a side and 4 megapixels."),
                FORMAT,
                QUALITY,
                COMPRESS,
                ("`--search` (`-s`)", "Lists the closest stage and map names to pick from."),
            ])
            .examples(&["hg!bg 0", "hg!bg 12 -x gif -d 1920x640", "hg!bg 197 -e 7 -r 0~149", "hg!bg 2 -o 400 100 -d 800x600", "hg!bg earthshaker -x webp"]),
    ]
}

fn audio() -> Vec<Part> {
    vec![
        Part::general("hg!audio (a)", "The music track or sound effect with that ID or name. A track answers to every name the wiki lists for it, so `apollo kessen`, `apollo showdown`, and `アポロ決戦` are all track 49. A stage's name or ID (`N 0 7`) sends the music it starts with, and a map's lists its stages first.")
            .flags(&[("`--boss` (`-b`)", "The stage's boss theme instead. A stage with both gets Standard and Boss buttons."), ("`--search` (`-s`)", "Lists the closest stage and map names to pick from.")])
            .examples(&["hg!a 5", "hg!a apollo showdown", "hg!a earthshaker", "hg!a earthshaker -b", "hg!a the legend begins"]),
    ]
}

fn transmute() -> Vec<Part> {
    let text = ("`--text` (`-t`)", "Sends it as a message instead of a file. A long one still comes as a file.");

    vec![
        Part::general("hg!transmute (t)", "A lineup file from Hagane, sent back in another format. Attach the file, or reply to a message that has one. Name the format you want, or none: a PNG then becomes YAML, and text becomes a PNG.").examples(&["hg!transmute", "hg!t", "hg!t yaml"]),
        Part::named("png", "PNG", "PNG (png, image, img, p)", "The lineup as a picture. A PNG you send in must be the file Hagane exported, not a screenshot.").examples(&["hg!t png", "hg!t image", "hg!t p"]),
        Part::named("yaml", "YAML", "YAML (yaml, yml, y)", "The lineup as a YAML file.").flags(&[text]).examples(&["hg!t yaml", "hg!t yml", "hg!t y -t"]),
        Part::named("wikitext", "WikiText", "WikiText (wikitext, wiki, wt, w)", "The lineup as WikiText. It keeps no tech, treasures, Cat Base level, or Aku Altar Seal.").flags(&[text]).examples(&["hg!t wikitext", "hg!t wiki -t", "hg!t w"]),
    ]
}

fn popular() -> Vec<Part> {
    vec![
        Part::general("hg!popular (p)", "The top 10 cats, enemies, stages, and tracks right now. The rank goes by how many people asked lately: each person counts once every 12 hours, and old requests slowly stop counting. The small numbers are every request so far."),
        Part::named("list", "List", "List (cat, enemy, stage, audio)", "One kind's top 10. Cats if none is given.").examples(&["hg!popular", "hg!p e", "hg!popular stage", "hg!p a"]),
        Part::named("rank", "Rank", "Rank", "One thing's rank. Put the kind first to be sure, and a map (`m`) lists its stages to pick from. IDs and aliases work too, and a name that fits more than one thing asks which. `#?` means nobody asked for it yet.").flags(&[SEARCH]).examples(&["hg!p Bahamut", "hg!p c Bahamut", "hg!p e Doge", "hg!p a 5", "hg!p kasli -s"]),
    ]
}

fn settings() -> Vec<Part> {
    vec![
        Part::general("hg!settings (set)", "Your own defaults, changed with buttons or from chat. `/settings` opens them just for you, and `hg!settings` gives a button that opens yours privately. From chat, `hg!settings <setting> <value>` changes one, and the setting alone says what it can be.").examples(&["hg!settings", "hg!settings format", "hg!settings format webp"]),
        Part::named("language", "Language", "Language (lang)", "The language names and text come in, out of every language the game data has. It also sets which names a search matches.").examples(&["hg!settings language", "hg!settings language ja", "hg!set lang en"]),
        Part::named("format", "Format", "Format (fmt)", "The file animations come in: AVIF, which is the smallest and what you start with, WebP, or GIF.").examples(&["hg!settings format", "hg!settings format webp", "hg!set fmt gif"]),
        Part::named("form", "Form", "Form (form)", "The form a bare ID gets. True to start, or the next form down when a unit has no True form.").examples(&["hg!settings form", "hg!settings form evolved", "hg!set form ultra"]),
        Part::named("search", "Search", "Search (search)", "What a name finds. Preferred, to start, gives your default form, or a higher one if you type that form's name. Exact gives the form whose exact name you typed.").examples(&["hg!settings search", "hg!settings search exact", "hg!set search preferred"]),
        Part::named("buttons", "Buttons", "Buttons (buttons)", "What sits under a card. Dormant, to start, is one button that opens the rest. Interactive is every button from the start, and Off is none.").examples(&["hg!settings buttons", "hg!settings buttons interactive", "hg!set buttons off"]),
        Part::named("mode", "Mode", "Mode (block)", "What a card shows. Info, to start, is base stats and every hit. Versus is Versus Mode every time, at Avg Stats and Avg Hits, and `-v` turns it around for one request.").examples(&["hg!settings mode", "hg!settings mode versus", "hg!set block info"]),
        Part::named("prefix", "Prefix", "Prefix (prefix)", "What goes before a command, `hg!` for you now. Up to 16 characters with no spaces, and an emoji counts as one. The form reads a server emoji typed as `:name:`. Leave it empty to go back to `{default}`, which always works, and so do mentioning me and `/`.").examples(&["hg!settings prefix ?", "hg!settings prefix 🐱", "hg!settings prefix"]),
        Part::named("prose", "Prose", "Prose (prose)", "How I word things: Human, to start, or Tsundere. The facts stay the same, and these help pages stay plain either way.").examples(&["hg!settings prose", "hg!settings prose tsundere", "hg!set prose human"]),
        Part::named("aliases", "Aliases", "Aliases (alias)", "Your own names for things, up to 50. An alias beats a real name and keeps what follows it. `add` takes a name, `=`, and what it stands for; `remove` takes one out; `show` lists them.").examples(&["hg!settings alias add Dasli = Kasli the Bane", "hg!settings alias remove Dasli", "hg!settings alias show"]),
    ]
}

fn feed() -> Vec<Part> {
    vec![
        Part::general("hg!feed (f)", "Posts notices in a channel of your server: new game data, new game versions, leaks, and my own status. `hg!feed` on its own lists what this server gets. You need Manage Webhooks in the channel, and I need View Channel, Send Messages, and Embed Links there."),
        Part::named("set", "Set", "Set (set, s)", "Starts a notice in a channel, and is what happens when you leave the word out. Link the channel, or type part of its name to pick from the ones that match. With nothing after the notice, you pick from every channel I can see.").examples(&["hg!f w #updates", "hg!feed set bot #updates", "hg!f s status bot-status", "hg!f leaks"]),
        Part::named("remove", "Remove", "Remove (remove, r)", "Stops a notice in a channel. Link the channels, type part of a name, or leave it empty to pick from the channels that get it. `all` after the notice stops it in every channel of the server.").examples(&["hg!f r kr", "hg!feed remove website #updates", "hg!f remove all all"]),
        Part::named("notices", "Notices", "Notices", "What a channel can get. Name one after `set` or `remove`.")
            .list(
                "Notices",
                &[
                    ("`website` (`web`, `w`)", "New game data on the website."),
                    ("`bot` (`b`)", "The same data once I've loaded it, with what's new in me."),
                    ("`status` (`st`)", "I'm back after a minute or more offline, and for how long."),
                    ("`leaks` (`leak`, `l`)", "New enemies or maps on the Japanese game server, which fills up about two hours before an update."),
                    ("`all` (`a`)", "A new game version in any region."),
                    ("`en` (`global`, `english`, `e`, `g`), `jp` (`japanese`, `ja`, `j`), `kr` (`korean`, `ko`, `k`), `tw` (`taiwan`, `t`)", "A new game version in that region."),
                ],
            )
            .examples(&["hg!f all", "hg!f jp #updates", "hg!f leaks #updates", "hg!f st bot-status"]),
    ]
}

fn update() -> Vec<Part> {
    let level = ("`--level` (`-l`)", "The level every card is drawn at: `50`, `50+70`, or `max`. Without it, a typical level for each unit's rarity.");

    vec![
        Part::general("hg!update (u)", "Cards for everything the latest game update brought, one part at a time. Japan and the global version each keep their own update, and a patch release adds to it while the next minor version starts a new one. Its cards go ahead of every other card in the queue. Only my admins and whitelisted users can use it, and only they see this page.")
            .flags(&[("`--region` (`-r`)", "`jp` (`ja`, `japan`) or `global` (`gl`, `en`, `kr`, `tw`), on any part. Without it, the update that began last.")])
            .examples(&["hg!u cats", "hg!u cats -r jp", "hg!u all -r global"]),
        Part::named("cats", "Cats", "Cats (cats, c)", "Every new cat, in its highest form at a typical level. For Japan that is a cat new to the game data or named in Japanese for the first time. For the global version it is one named for the first time in English, Korean, or Taiwanese. A reworded name does not count.")
            .flags(&[
                ("`--form` (`-f`)", "That form, or the next one down when a cat doesn't have it."),
                level,
                ("`--page` (`-p`)", "`abilities` (`a`), `graph` (`g`), `talents` (`t`), or `details` (`d`). Abilities, the statblock, is what you get without it."),
            ])
            .examples(&["hg!u c", "hg!u c -p details", "hg!u c -f true -l max"]),
        Part::named("forms", "Forms", "Forms (forms, f)", "Every new True and Ultra form, with all its talents on.")
            .flags(&[("`--talents` (`-t`)", "`all` (`a`), `standard` (`s`), `ultra` (`u`), or `none` (`n`). All to start, since a late form is usually judged with its talents."), level, ("`--page` (`-p`)", "`abilities` (`a`), `graph` (`g`), `talents` (`t`), or `details` (`d`).")])
            .examples(&["hg!u f", "hg!u f -t none", "hg!u forms -l max -p graph"]),
        Part::named("talents", "Talents", "Talents (talents, t)", "The talents page of every unit that gained talents or ultra talents, in its highest form. New talents are always Japan's, since the game data keeps one copy of them for every region.")
            .flags(&[level, ("`--page` (`-p`)", "`abilities` (`a`) is the statblock with every talent on. `graph` (`g`) and `details` (`d`) work too.")])
            .examples(&["hg!u t", "hg!u t -p abilities", "hg!u talents -l 60"]),
        Part::named("enemies", "Enemies", "Enemies (enemies, e)", "Every new enemy at 100%.")
            .flags(&[("`--magnification` (`-m`)", "The strength, like `400` or `400%/200%`. `max` is the strongest any stage sends each enemy at."), ("`--page` (`-p`)", "`abilities` (`a`), `graph` (`g`), or `description` (`d`).")])
            .examples(&["hg!u e", "hg!u e -m max", "hg!u enemies -m 400 -p description"]),
        Part::named("story", "Story", "Story (story, s)", "Every new chapter of Stories of Legend, Uncanny Legends, and Zero Legends, one message a chapter with every stage.")
            .flags(&[("`--crown` (`-c`)", "Only the chapters that gained that crown, drawn at it: 2 to 4, or nothing after it for the highest new one. New crowns are always Japan's.")])
            .examples(&["hg!u s", "hg!u s -c", "hg!u story -c 2"]),
        Part::named("all", "All", "All (all, a)", "Every part in order: cats, forms, talents, enemies, story. It takes `--region` and nothing else.").examples(&["hg!u all", "hg!u a -r jp", "hg!u all -r global"]),
    ]
}

fn whitelist() -> Vec<Part> {
    vec![
        Part::general("hg!whitelist (wl)", "The servers I stay in, and the users who get new encodes in DMs, their own installs, and `hg!update`. Only my admins can use it, and only they see this page. The verb and `server` (`s`) or `user` (`u`) go in either order. Leave the kind out and I work it out: a mention is a user, and an ID is a server I'm in or a user Discord knows."),
        Part::named("add", "Add", "Add (add, a)", "Adds a server or a user, and is what happens when you leave the verb out. It takes an ID or a mention. A server I'm not in yet needs `server` said, since I can't look it up.").examples(&["hg!wl @someone", "hg!wl a 1456204440951455786", "hg!wl server add 1456204440951455786"]),
        Part::named("remove", "Remove", "Remove (remove, r)", "Takes an ID, a mention, or a name as the list shows it, and looks in both lists. With only `server` or `user` after it you pick from a list. Removing a server I'm in makes me leave it.").examples(&["hg!wl r Hagane", "hg!wl r u", "hg!wl remove @someone"]),
        Part::named("list", "List", "List (list, l)", "Every server and user on the whitelist, 20 lines to a page. It is also what you get with nothing after the command.").examples(&["hg!wl", "hg!wl l", "hg!whitelist list"]),
    ]
}

pub(super) fn parts(page: &str) -> Vec<Part> {
    match page {
        "cat" => cat(),
        "enemy" => enemy(),
        "stage" => stage(),
        "map" => map(),
        "background" => background(),
        "audio" => audio(),
        "transmute" => transmute(),
        "popular" => popular(),
        "settings" => settings(),
        "feed" => feed(),
        "update" => update(),
        "whitelist" => whitelist(),
        "website" => vec![Part::general("hg!website (web, w)", "A link to the Hagane website.")],
        "invite" => vec![Part::general("hg!invite (inv, i)", "How to get me into another server, with my invite link.")],
        "legal" => vec![Part::general("hg!legal (license, l)", "The licenses for everything I'm built from, and who I'm not affiliated with.")],
        "help" => vec![Part::general("hg!help (h)", "`hg!help` lists every command. `hg!help <command>` opens one, aliases included, and a part's name after it opens that part. The two lists below switch between commands and their parts.").examples(&["hg!help", "hg!help c", "hg!help cat versus", "hg!h settings prefix"])],
        _ => vec![Part::general("Hagane", "Use `hg!`, `/`, a mention, a reply, or a DM.\nWithout a command I search cats, enemies, stages, and maps")],
    }
}

pub(super) const HOME_LINES: [(&str, &str); 13] = [
    ("`hg!cat` (`c`)", "A cat's card or animation, by ID or name"),
    ("`hg!enemy` (`e`)", "An enemy's card or animation, by ID or name"),
    ("`hg!stage` (`s`)", "A stage's details by name, as a card"),
    ("`hg!map` (`m`)", "A map by name, to pick one of its stages"),
    ("`hg!background` (`bg`, `b`)", "A background by ID, or a stage's by its name, as a picture or an animation if it moves"),
    ("`hg!audio` (`a`)", "A music track or sound effect by ID or name, or a stage's theme by its name"),
    ("`hg!transmute` (`t`)", "A lineup file turned into a PNG, YAML, or WikiText"),
    ("`hg!popular` (`p`)", "What people ask for the most, or one thing's rank"),
    ("`hg!settings` (`set`)", "Your language, image format, default form, prefix, and aliases"),
    ("`hg!feed` (`f`)", "Update and status notices, posted in a channel of your server"),
    ("`hg!website` (`web`, `w`)", "A link to the Hagane website"),
    ("`hg!invite` (`inv`, `i`)", "How to get me into a server"),
    ("`hg!legal` (`license`, `l`)", "Licenses, and who I'm not affiliated with"),
];
pub(super) const HOME_UPDATE: (&str, &str) = ("`hg!update` (`u`)", "What the latest game update brought, as cards. Only my admins and whitelisted users see this");
pub(super) const HOME_WHITELIST: (&str, &str) = ("`hg!whitelist` (`wl`)", "Which servers and users I work for. Only my admins see this");
pub(super) const HOME_HELP: (&str, &str) = ("`hg!help` (`h`)", "This list, or one command's page");
