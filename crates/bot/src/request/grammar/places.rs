use codex::chapter::Category;

use crate::export::render::Format;

use super::{BUTTONS_HINT, CROWN_HINT, Kind, MAX_CROWNS, Request, SEARCH_HINT, Unit, Want, buttons_of, crown_flag, is_flag, lower, numbered, spelled};
use super::motion::{format_of, percent_flag, range_of};
use super::stats::{Stats, sifted};

#[derive(Debug, PartialEq)]
pub(crate) enum Tune {
    Track(u32, String),
    Place(Box<Request>, bool),
}

#[derive(Debug, PartialEq)]
pub(crate) enum Backing {
    Id(u32, String),
    Place(Box<Request>),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Scenery {
    pub(crate) subject: Backing,
    pub(crate) seed: Option<u32>,
    pub(crate) range: Option<(i32, i32)>,
    pub(crate) offset: Option<(i32, i32)>,
    pub(crate) size: Option<(u32, u32)>,
    pub(crate) format: Option<Format>,
    pub(crate) quality: Option<u32>,
    pub(crate) compression: Option<u32>,
}

const GRAFT: &str = "i";
const TRACK_HINT: &str = "Give me a track's ID, like `5`, its name, or the name of a stage or a map";
const BOSS_HINT: &str = "`--boss` (`-b`) goes with a stage or a map, not a track's ID";
const SCENERY_HINT: &str = "Give me a background's ID first, like `12`, or the name of a stage or a map";
const OFFSET_HINT: &str = "`--offset` takes two whole numbers, like `100 50` or `-200,0`";
const SIZE_HINT: &str = "`--dimensions` takes a width and a height, like `800x600`, `800×600`, or `800 600`";
const PAIR_MARKS: [char; 5] = ['x', 'X', '×', ',', '*'];

pub(crate) fn code_of(named: &[&str], kind: Kind) -> Option<String> {
    let joined = named.join(" ");
    let mut parts = joined.split(|glyph: char| glyph.is_whitespace() || matches!(glyph, '-' | '_')).filter(|part| !part.is_empty());
    let lead = parts.next()?;
    let prefix: String = lead.chars().take_while(char::is_ascii_alphabetic).collect();
    let glued = lead.get(prefix.len()..).filter(|rest| !rest.is_empty());
    let numbers: Vec<&str> = glued.into_iter().chain(parts).collect();
    let digits = |text: &str| !text.is_empty() && text.chars().all(|glyph| glyph.is_ascii_digit());
    let category = match lower(&prefix).as_str() {
        "sol" => Category::StoriesOfLegend,
        "ul" => Category::UncannyLegends,
        "zl" => Category::ZeroLegends,
        _ => Category::from_prefix(&prefix),
    };

    if prefix.is_empty() || matches!(category, Category::Unknown(_)) {
        return None;
    }

    match (kind, numbers.as_slice()) {
        (Kind::Map, [map]) => {
            let (map, graft) = map.strip_suffix(['i', 'I']).map_or((*map, ""), |bare| (bare, GRAFT));

            digits(map).then(|| Some(format!("{}{:03}{graft}", category.map_prefix(), map.parse::<u32>().ok()?))).flatten()
        }
        (Kind::Stage, [map, stage]) => {
            let (stage, graft) = stage.strip_suffix(['i', 'I']).map_or((*stage, ""), |bare| (bare, GRAFT));

            (digits(map) && digits(stage)).then(|| Some(format!("{}{:03}-{:02}{graft}", category.map_prefix(), map.parse::<u32>().ok()?, stage.parse::<u32>().ok()?))).flatten()
        }
        _ => None,
    }
}

pub(crate) fn place(text: &str) -> Result<Request, String> {
    let text = spelled(text);
    let (tokens, search) = sifted(&text);

    placed(&tokens, search, &Kind::PLACES)
}

pub(super) fn placed(tokens: &[&str], search: Option<u32>, kinds: &[Kind]) -> Result<Request, String> {
    let flag = tokens.iter().position(|token| crown_flag(token) || buttons_of(token).is_some());
    let named = &tokens[..flag.unwrap_or(tokens.len())];
    let mut crowns = None;
    let mut buttons = None;
    let mut at = named.len();

    while let Some(token) = tokens.get(at) {
        at += 1;

        if crown_flag(token) {
            crowns = Some(tokens.get(at).and_then(|next| next.parse::<u8>().ok()).filter(|crowns| (1..=MAX_CROWNS).contains(crowns)).ok_or(CROWN_HINT)?);
            at += 1;
        } else if buttons_of(token).is_some() {
            buttons = buttons_of(token);
        } else {
            return Err(format!("I don't understand `{token}`"));
        }
    }

    let unit = match (named, kinds.iter().find_map(|kind| code_of(named, *kind))) {
        ([], _) => return Err(match kinds {
            [Kind::Map] => "Name a map first",
            [Kind::Stage] => "Name a stage first",
            _ => "Name a stage or a map first",
        }
        .to_owned()),
        (_, Some(code)) => Unit::Code(code),
        (_, None) => Unit::Name(named.join(" ")),
    };

    if search.is_some() && matches!(unit, Unit::Code(_)) {
        return Err(SEARCH_HINT.to_owned());
    }

    Ok(Request { unit, want: Want::Stats(Stats { buttons, ..Stats::default() }), whole: None, form: None, crowns, search, tail: tokens[named.len()..].join(" ") })
}

fn pair_of<T: std::str::FromStr>(tokens: &[&str], at: &mut usize) -> Option<(T, T)> {
    let first = tokens.get(*at)?;

    if let Some((across, down)) = first.split_once(PAIR_MARKS) {
        *at += 1;

        return Some((across.parse().ok()?, down.parse().ok()?));
    }

    let pair = (first.parse().ok()?, tokens.get(*at + 1)?.parse().ok()?);

    *at += 2;
    Some(pair)
}

pub(crate) fn tune(text: &str) -> Result<Tune, String> {
    let text = spelled(text);
    let typed: Vec<&str> = text.split_whitespace().collect();
    let boss = typed.iter().any(|token| boss_flag(token));
    let tokens: Vec<&str> = typed.into_iter().filter(|token| !boss_flag(token)).collect();

    if let [only] = tokens.as_slice()
        && let Some(id) = numbered(only, "snd", ".ogg")
    {
        return if boss { Err(BOSS_HINT.to_owned()) } else { Ok(Tune::Track(id, (*only).to_owned())) };
    }

    if tokens.is_empty() {
        return Err(TRACK_HINT.to_owned());
    }

    let request = place(&tokens.join(" "))?;

    if request.buttons().is_some() {
        return Err(BUTTONS_HINT.to_owned());
    }

    match request.crowns {
        Some(_) => Err("A stage plays the same music at every crown, so leave `--crowns` out".to_owned()),
        None => Ok(Tune::Place(Box::new(request), boss)),
    }
}

fn boss_flag(token: &str) -> bool {
    matches!(lower(token).as_str(), "--boss" | "-b")
}

pub(crate) fn scenery(text: &str) -> Result<Scenery, String> {
    let text = spelled(text);
    let (sifted, search) = sifted(&text);
    let (named, tokens) = sifted.split_at(sifted.iter().position(|token| is_flag(token)).unwrap_or(sifted.len()));
    let subject = match (named, named.first().and_then(|token| numbered(token, "bg", ".png"))) {
        ([], _) => return Err(SCENERY_HINT.to_owned()),
        ([_], Some(_)) if search.is_some() => return Err(SEARCH_HINT.to_owned()),
        ([only], Some(id)) => Backing::Id(id, (*only).to_owned()),
        _ => Backing::Place(Box::new(Request { tail: tokens.join(" "), ..placed(named, search, &Kind::PLACES)? })),
    };
    let mut scenery = Scenery { subject, seed: None, range: None, offset: None, size: None, format: None, quality: None, compression: None };
    let mut at = 0;

    while let Some(token) = tokens.get(at) {
        at += 1;

        match lower(token).as_str() {
            "--seed" | "-e" => {
                scenery.seed = Some(tokens.get(at).and_then(|next| next.parse::<u32>().ok()).ok_or("`--seed` takes a whole number, 0 or higher")?);
                at += 1;
            }
            "--range" | "-r" => scenery.range = Some(range_of(tokens, &mut at)?),
            "--offset" | "-o" => scenery.offset = Some(pair_of(tokens, &mut at).ok_or(OFFSET_HINT)?),
            "--dimensions" | "--dimension" | "-d" => scenery.size = Some(pair_of(tokens, &mut at).ok_or(SIZE_HINT)?),
            "--format" | "-x" => {
                scenery.format = Some(format_of(tokens.get(at))?);
                at += 1;
            }
            "--quality" | "-q" => {
                scenery.quality = Some(percent_flag(tokens.get(at), "--quality")?);
                at += 1;
            }
            "--compress" | "--compression" | "-p" => {
                scenery.compression = Some(percent_flag(tokens.get(at), "--compress")?);
                at += 1;
            }
            _ => return Err(format!("I don't understand `{token}`")),
        }
    }

    Ok(scenery)
}
