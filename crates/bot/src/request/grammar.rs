mod motion;
mod places;
mod stats;
mod update;
mod versus;

use std::borrow::Cow;

use motion::{clip_of, clip_word, motion_flag, motion_of};
use places::placed;
use stats::{sifted, stats_of, stats_tell, talented};
use versus::breaks;

pub(crate) use motion::{Looping, Motion, Overlays};
pub(crate) use places::{Backing, Scenery, Tune, place, scenery, tune};
pub(crate) use stats::{MAX, OrbAsk, Stats, Talent, level_of, magnification_of, talents_of};
pub(crate) use update::{Crown, Gift, Section, Strength, Tuning, Update, update};
pub(crate) use versus::{Lookup, Matchup, Stance, Switched, TARGETS, Versus, gauge_of, gauge_word, hits_of, hits_word, lens_tag, lens_tagged, spirit_word, stance, switch_word, switches_of, trait_of, trait_word, versus_of, versus_picked};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Cat,
    Enemy,
    Stage,
    Map,
}

impl Kind {
    pub(crate) const ALL: [Kind; 4] = [Kind::Cat, Kind::Enemy, Kind::Stage, Kind::Map];
    pub(crate) const PLACES: [Kind; 2] = [Kind::Stage, Kind::Map];

    pub(crate) fn tag(self) -> &'static str {
        match self {
            Kind::Cat => "c",
            Kind::Enemy => "e",
            Kind::Stage => "s",
            Kind::Map => "m",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Kind::Cat => "Cat",
            Kind::Enemy => "Enemy",
            Kind::Stage => "Stage",
            Kind::Map => "Map",
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Unit {
    Id(u32, Option<usize>),
    Name(String),
    Code(String),
}

impl Unit {
    pub(crate) fn typed(&self) -> String {
        match self {
            Unit::Name(name) | Unit::Code(name) => name.clone(),
            Unit::Id(id, _) => id.to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
    Stats,
    Graph,
    Talents,
    Details,
}

impl Page {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Page::Stats => "s",
            Page::Graph => "g",
            Page::Talents => "t",
            Page::Details => "d",
        }
    }

    pub(crate) fn tagged(tag: &str) -> Option<Self> {
        [Page::Stats, Page::Graph, Page::Talents, Page::Details].into_iter().find(|page| page.tag() == tag)
    }
}

enum Asked {
    Page(Page),
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Toggle {
    On,
    Off,
    Flip,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Want {
    Stats(Stats),
    Motion(Motion),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Request {
    pub(crate) unit: Unit,
    pub(crate) want: Want,
    pub(crate) whole: Option<String>,
    pub(crate) form: Option<usize>,
    pub(crate) crowns: Option<u8>,
    pub(crate) search: Option<u32>,
    pub(crate) tail: String,
}

impl Request {
    pub(crate) fn buttons(&self) -> Option<Toggle> {
        match &self.want {
            Want::Stats(stats) => stats.buttons,
            Want::Motion(_) => None,
        }
    }
}

const BUTTONS_HINT: &str = "`--interactive` (`-i`) and `--interactive-off` go with a cat, an enemy, a stage, or a map, so leave them out here";
const MAX_CLOSENESS: u32 = 100;
const MAX_CROWNS: u8 = 4;
const CROWN_HINT: &str = "`--crowns` (`-c`) takes a number from 1 to 4";
const DASHES: [char; 2] = ['—', '–'];

fn lower(token: &str) -> String {
    token.to_lowercase()
}

pub(super) fn spelled(text: &str) -> Cow<'_, str> {
    if !text.contains(DASHES) {
        return Cow::Borrowed(text);
    }

    let mut spelled = String::with_capacity(text.len() + 2);
    let mut chars = text.chars().peekable();
    let mut before = None;

    while let Some(glyph) = chars.next() {
        if DASHES.contains(&glyph) && before.is_none_or(char::is_whitespace) && chars.peek().is_some_and(|next| next.is_alphabetic()) {
            spelled.push_str("--");
        } else {
            spelled.push(glyph);
        }

        before = Some(glyph);
    }

    Cow::Owned(spelled)
}

fn is_flag(token: &str) -> bool {
    token.starts_with("--") || token.strip_prefix('-').is_some_and(|rest| rest.chars().next().is_some_and(char::is_alphabetic))
}

const SEARCH_HINT: &str = "`--search` (`-s`) looks a name up, so give it a name instead of an ID";
const ENEMY_MARK: &str = "e";
const FORM_HINT: &str = "`--form` (`-f`) takes 1-4, n e t u, f c s u, or Normal, Evolved, True, Ultra";

fn search_flag(token: &str) -> bool {
    matches!(lower(token).as_str(), "--search" | "-s")
}

fn form_flag(token: &str) -> bool {
    matches!(lower(token).as_str(), "--form" | "-f")
}

fn form_value(token: &str) -> Option<usize> {
    match lower(token).as_str() {
        "1" | "f" | "n" | "normal" => Some(0),
        "2" | "c" | "e" | "evolved" => Some(1),
        "3" | "s" | "t" | "true" => Some(2),
        "4" | "u" | "ultra" => Some(3),
        _ => None,
    }
}

fn plain_number(token: &str) -> bool {
    !token.is_empty() && token.chars().all(|glyph| glyph.is_ascii_digit())
}

fn buttons_of(token: &str) -> Option<Toggle> {
    match lower(token).as_str() {
        "--interactive" => Some(Toggle::On),
        "--interactive-off" => Some(Toggle::Off),
        "-i" => Some(Toggle::Flip),
        _ => None,
    }
}

pub(crate) fn buttons_flag(toggle: Toggle) -> &'static str {
    match toggle {
        Toggle::On => "--interactive",
        Toggle::Off => "--interactive-off",
        Toggle::Flip => "-i",
    }
}

fn inferred(rest: &[&str], kind: Kind) -> Result<bool, String> {
    let motion = rest.first().is_some_and(|token| !is_flag(token) && clip_of(token).is_some()) || rest.iter().any(|token| motion_flag(token));
    let stats = rest.iter().any(|token| stats_tell(token, kind));

    match (motion, stats) {
        (true, true) => Err("That mixes stats and animation options; add `s` or `a` to say which".to_owned()),
        (motion, _) => Ok(motion),
    }
}

fn bare_keyword(token: &str, kind: Kind) -> bool {
    matches!(lower(token).as_str(), "a" | "s") || matches!(want_of(token, kind), Some(Asked::Page(Page::Graph | Page::Talents | Page::Details)))
}

fn carries_on(rest: &[&str], kind: Kind) -> bool {
    match rest.split_first() {
        Some((keyword, after)) => match want_of(keyword, kind) {
            Some(Asked::Motion) => motion_of(after).is_ok(),
            Some(Asked::Page(Page::Talents)) => talented(after).is_ok(),
            Some(Asked::Page(_)) => stats_of(after, kind).is_ok(),
            None => false,
        },
        None => false,
    }
}

fn want_of(token: &str, kind: Kind) -> Option<Asked> {
    match lower(token).as_str() {
        "stats" | "stat" | "s" => Some(Asked::Page(Page::Stats)),
        "graph" | "g" => Some(Asked::Page(Page::Graph)),
        "talents" | "talent" | "t" if kind == Kind::Cat => Some(Asked::Page(Page::Talents)),
        "details" | "detail" | "description" | "d" => Some(Asked::Page(Page::Details)),
        "animation" | "anim" | "a" => Some(Asked::Motion),
        _ => None,
    }
}

fn ends_a_name(token: &str, kind: Kind) -> bool {
    want_of(token, kind).is_some() || breaks(token)
}

fn enemy_id(token: &str) -> Option<u32> {
    let (id, mark) = token.split_once(['-', '_'])?;

    (lower(mark) == ENEMY_MARK).then(|| id.parse::<u32>().ok()).flatten()
}

pub(crate) fn enemy_number(text: &str) -> Option<u32> {
    text.parse().ok().or_else(|| enemy_id(text))
}

pub(crate) fn names_an_enemy(text: &str) -> bool {
    text.split_whitespace().next().is_some_and(|token| enemy_id(token).is_some())
}

fn unit_of(token: &str, kind: Kind) -> Option<Unit> {
    if let Ok(id) = token.parse::<u32>() {
        return Some(Unit::Id(id, None));
    }

    match (kind, enemy_id(token)) {
        (Kind::Enemy, id) => id.map(|id| Unit::Id(id, None)),
        (_, Some(_)) => None,
        (_, None) => {
            let (id, form) = token.split_once(['-', '_'])?;

            Some(Unit::Id(id.parse::<u32>().ok()?, Some(form_value(form)?)))
        }
    }
}

fn formed(tokens: Vec<&str>, kind: Kind) -> Result<(Vec<&str>, Option<usize>), String> {
    if kind != Kind::Cat {
        return Ok((tokens, None));
    }

    let mut kept = Vec::with_capacity(tokens.len());
    let mut form = None;
    let mut at = 0;

    while let Some(token) = tokens.get(at) {
        if at > 0 && form_flag(token) {
            form = Some(tokens.get(at + 1).and_then(|value| form_value(value)).ok_or(FORM_HINT)?);
            at += 2;
        } else {
            kept.push(*token);
            at += 1;
        }
    }

    Ok((kept, form))
}

pub(crate) fn parse(text: &str, kind: Kind) -> Result<Request, String> {
    let text = spelled(text);
    let (tokens, search) = sifted(&text);

    if matches!(kind, Kind::Stage | Kind::Map) {
        return placed(&tokens, search, &[kind]);
    }

    let (tokens, form) = formed(tokens, kind)?;

    if let Some(token) = tokens.first().filter(|token| kind == Kind::Cat && enemy_id(token).is_some()) {
        return Err(format!("`{token}` is an enemy's ID, so ask `enemy` for it. A cat's Evolved form is `-2` or `-c`"));
    }

    let mut at = 0;
    let unit = match tokens.first().and_then(|token| unit_of(token, kind)) {
        Some(unit) => {
            at = 1;
            unit
        }
        None => {
            while let Some(token) = tokens.get(at) {
                let clip_ends = clip_word(token) && motion_of(&tokens[at..]).is_ok();

                if clip_ends || (ends_a_name(token, kind) && !(bare_keyword(token, kind) && !carries_on(&tokens[at..], kind))) {
                    break;
                }

                at += 1;
            }

            Unit::Name(tokens[..at].join(" "))
        }
    };
    let whole = match &unit {
        Unit::Name(name) if !name.is_empty() && at + 1 == tokens.len() && (bare_keyword(tokens[at], kind) || clip_word(tokens[at])) => Some(tokens.join(" ")),
        _ => None,
    };

    if matches!(&unit, Unit::Name(name) if name.is_empty()) {
        return Err("Name a unit first, by ID or by name".to_owned());
    }

    if search.is_some() && matches!(unit, Unit::Id(..)) {
        return Err(SEARCH_HINT.to_owned());
    }

    let picked = form.map(|form| format!("-f {}", form + 1));
    let tail = tokens[at..].iter().copied().chain(picked.as_deref()).collect::<Vec<_>>().join(" ");

    let asked = match tokens.get(at).and_then(|token| want_of(token, kind)) {
        Some(asked) => {
            at += 1;
            asked
        }
        None if inferred(&tokens[at..], kind)? => Asked::Motion,
        None => Asked::Page(Page::Stats),
    };
    let rest = &tokens[at..];

    let want = match asked {
        Asked::Motion => Want::Motion(motion_of(rest)?),
        Asked::Page(Page::Talents) => Want::Stats(Stats { page: Page::Talents, ..talented(rest)? }),
        Asked::Page(page) => Want::Stats(Stats { page, ..stats_of(rest, kind)? }),
    };

    Ok(Request { unit, want, whole, form, crowns: None, search, tail })
}

fn plate_flag(token: &str) -> bool {
    matches!(lower(token).as_str(), "--plate" | "--nameplate" | "-p")
}

pub(crate) fn plate(text: &str) -> Option<String> {
    let text = spelled(text);
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let at = tokens.iter().position(|token| plate_flag(token))?;

    Some(tokens[..at].iter().chain(&tokens[at + 1..]).copied().collect::<Vec<_>>().join(" "))
}

fn crown_flag(token: &str) -> bool {
    matches!(lower(token).as_str(), "--crowns" | "--crown" | "-c")
}

fn numbered(token: &str, lead: &str, extension: &str) -> Option<u32> {
    let lowered = lower(token);
    let bare = lowered.strip_suffix(extension).unwrap_or(&lowered);
    let digits = bare.strip_prefix(lead).unwrap_or(bare);

    (!digits.is_empty() && digits.chars().all(|glyph| glyph.is_ascii_digit())).then(|| digits.parse().ok()).flatten()
}

#[cfg(test)]
mod tests;
