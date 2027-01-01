use std::mem;

use crate::request::fuzzy::CLOSENESS;

use super::{Kind, MAX_CLOSENESS, Page, Toggle, buttons_of, lower, plain_number, search_flag};
use super::versus::{Bout, Matchup, VERSUS_OFF_HINT, breaks, matchup_of, switches_of, versus_flag};

#[derive(Debug, PartialEq)]
pub(crate) enum Talent {
    All,
    Standard,
    Ultra,
    None,
    Level(u32),
    Named(String, Option<u32>),
}

#[derive(Debug, PartialEq)]
pub(crate) struct OrbAsk {
    pub(crate) slot: Option<usize>,
    pub(crate) words: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Stats {
    pub(crate) page: Page,
    pub(crate) buttons: Option<Toggle>,
    pub(crate) level: Option<String>,
    pub(crate) magnification: Option<(i32, i32)>,
    pub(crate) peak: bool,
    pub(crate) talents: Option<Vec<Talent>>,
    pub(crate) versus: Option<Bout>,
    pub(crate) orbs: Vec<OrbAsk>,
}

pub(super) const STATS_HINT: &str = "`stats` (`s`) takes base, avg, or max, or b, a, or m";
pub(super) const LEVEL_HINT: &str = "`--level` (`-l`) takes a level like `50` or `50+70`, or `max`";
pub(super) const MAGNIFICATION_HINT: &str = "`--magnification` (`-m`) takes a percentage like `400`, `400%`, or `400%/200%`, or `max`";
pub(crate) const MAX: &str = "max";

fn orb_token(token: &str, next: Option<&&str>) -> Option<(Option<usize>, usize)> {
    match (lower(token).as_str(), next.map(|next| lower(next)).as_deref()) {
        ("orb" | "o", Some("1")) => Some((Some(0), 2)),
        ("orb" | "o", Some("2")) => Some((Some(1), 2)),
        ("orb" | "o", _) => Some((None, 1)),
        ("orb1" | "o1", _) => Some((Some(0), 1)),
        ("orb2" | "o2", _) => Some((Some(1), 1)),
        _ => None,
    }
}

fn orb_lead(token: &str) -> Option<(Option<usize>, &str)> {
    let (head, rest) = token.split_once(':')?;

    orb_token(head, None).map(|(slot, _)| (slot, rest))
}

fn orbed<'a>(words: &[&'a str]) -> (Vec<&'a str>, Vec<OrbAsk>) {
    let mut talents = Vec::new();
    let mut orbs: Vec<OrbAsk> = Vec::new();
    let mut at = 0;

    while let Some(word) = words.get(at) {
        if let Some((slot, rest)) = orb_lead(word) {
            orbs.push(OrbAsk { slot, words: Some(rest).filter(|rest| !rest.is_empty()).map(str::to_owned).into_iter().collect() });
            at += 1;
            continue;
        }

        match orb_token(word, words.get(at + 1)) {
            Some((slot, step)) => {
                orbs.push(OrbAsk { slot, words: Vec::new() });
                at += step;
            }
            None => {
                match orbs.last_mut() {
                    Some(orb) => orb.words.push((*word).to_owned()),
                    None => talents.push(*word),
                }

                at += 1;
            }
        }
    }

    (talents, orbs)
}

pub(super) fn stats_tell(token: &str, kind: Kind) -> bool {
    let lowered = lower(token);
    let strength = match kind {
        Kind::Cat => matches!(lowered.as_str(), "--level" | "-l"),
        Kind::Enemy => matches!(lowered.as_str(), "--magnification" | "-m"),
        Kind::Stage | Kind::Map => false,
    };

    matches!(lowered.as_str(), "--talents" | "-t") || buttons_of(token).is_some() || versus_flag(token).is_some() || strength
}

pub(crate) fn level_of(token: &str) -> Option<String> {
    if token.eq_ignore_ascii_case(MAX) {
        return Some(MAX.to_owned());
    }

    token.split('+').all(plain_number).then(|| token.to_owned())
}

fn percent_of(token: &str) -> Option<i32> {
    token.trim_end_matches('%').parse::<i32>().ok().filter(|percent| *percent > 0)
}

pub(crate) fn magnification_of(token: &str) -> Option<(i32, i32)> {
    match token.split_once('/') {
        Some((hitpoints, attack)) => Some((percent_of(hitpoints)?, percent_of(attack)?)),
        None => percent_of(token).map(|percent| (percent, percent)),
    }
}

pub(crate) fn talents_of(tokens: &[&str]) -> Vec<Talent> {
    let mut talents = Vec::new();
    let mut name: Vec<String> = Vec::new();

    for token in tokens {
        let preset = match lower(token).as_str() {
            "all" | "a" => Some(Talent::All),
            "standard" | "s" => Some(Talent::Standard),
            "ultra" | "u" => Some(Talent::Ultra),
            "none" | "n" => Some(Talent::None),
            _ => None,
        };

        match (token.parse::<u32>(), preset) {
            (Ok(level), _) if name.is_empty() => talents.push(Talent::Level(level)),
            (Ok(level), _) => talents.push(Talent::Named(mem::take(&mut name).join(" "), Some(level))),
            (Err(_), Some(preset)) if name.is_empty() => talents.push(preset),
            _ => name.push(token.replace(['-', '_'], " ")),
        }
    }

    if !name.is_empty() {
        talents.push(Talent::Named(name.join(" "), None));
    }

    talents
}

pub(super) fn sifted(text: &str) -> (Vec<&str>, Option<u32>) {
    let typed: Vec<&str> = text.split_whitespace().collect();
    let flagged = |at: usize| at > 0 && typed.get(at).is_some_and(|token| search_flag(token));
    let closeness = |at: usize| typed.get(at).and_then(|token| token.trim_end_matches('%').parse::<u32>().ok());
    let search = (1..typed.len()).find(|at| flagged(*at)).map(|at| closeness(at + 1).map_or(CLOSENESS, |typed| typed.clamp(1, MAX_CLOSENESS)));
    let tokens = typed.iter().enumerate().filter(|(at, _)| !flagged(*at) && !(flagged(at.wrapping_sub(1)) && closeness(*at).is_some())).map(|(_, token)| *token).collect();

    (tokens, search)
}

pub(super) fn talented(tokens: &[&str]) -> Result<Stats, String> {
    let (typed, flags) = tokens.split_at(tokens.iter().position(|token| breaks(token)).unwrap_or(tokens.len()));
    let mut stats = stats_of(flags, Kind::Cat)?;
    let (words, orbs) = orbed(typed);

    if !words.is_empty() {
        let flagged = stats.talents.take().unwrap_or_default();

        stats.talents = Some(talents_of(&words).into_iter().chain(flagged).collect());
    }

    stats.orbs.splice(0..0, orbs);

    Ok(stats)
}

pub(super) fn stats_of(tokens: &[&str], kind: Kind) -> Result<Stats, String> {
    let mut stats = Stats::default();
    let mut at = 0;

    while let Some(token) = tokens.get(at) {
        at += 1;

        match lower(token).as_str() {
            "--talents" | "-t" if kind == Kind::Cat => {
                let end = tokens[at..].iter().position(|next| breaks(next)).map_or(tokens.len(), |offset| at + offset);
                let (words, orbs) = orbed(&tokens[at..end]);

                if !(words.is_empty() && !orbs.is_empty()) {
                    stats.talents = Some(talents_of(&words));
                }

                stats.orbs.extend(orbs);
                at = end;
            }
            flag if versus_flag(flag).is_some() => {
                let end = tokens[at..].iter().position(|next| breaks(next)).map_or(tokens.len(), |offset| at + offset);
                let options = &tokens[at..end];

                stats.versus = Some(match (versus_flag(flag), options.is_empty()) {
                    (Some(Toggle::Off), true) => Bout::Off,
                    (Some(Toggle::Off), false) => return Err(VERSUS_OFF_HINT.to_owned()),
                    (Some(Toggle::Flip), true) => Bout::Flip,
                    (_, true) => Bout::Set(Matchup { ask: true, ..Matchup::default() }),
                    (_, false) => {
                        let matchup = matchup_of(options)?;

                        if kind == Kind::Enemy {
                            switches_of(&matchup.words)?;
                        }

                        Bout::Set(matchup)
                    }
                });
                at = end;
            }
            _ if buttons_of(token).is_some() => stats.buttons = buttons_of(token),
            "--level" | "-l" if kind == Kind::Cat => {
                stats.level = Some(tokens.get(at).and_then(|next| level_of(next)).ok_or(LEVEL_HINT)?);
                at += 1;
            }
            "--magnification" | "-m" if kind == Kind::Enemy => {
                stats.peak = tokens.get(at).is_some_and(|next| next.eq_ignore_ascii_case(MAX));

                if !stats.peak {
                    stats.magnification = Some(tokens.get(at).and_then(|next| magnification_of(next)).ok_or(MAGNIFICATION_HINT)?);
                }

                at += 1;
            }
            _ => return Err(format!("I don't understand `{token}`")),
        }
    }

    Ok(stats)
}
