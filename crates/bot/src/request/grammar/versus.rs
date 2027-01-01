use codex::combat::orb::{BERSERKER, CASH_BACK, COOLDOWN, COST_DOWN};
use codex::combat::{Entity, Foe, Hits, Identity, Mode as Gauge, Switch, Switches};
use foundry::systems::combat::lens::Lens;

use super::{Toggle, enemy_id, is_flag, lower};
use super::stats::STATS_HINT;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Matchup {
    pub(crate) ask: bool,
    pub(crate) gauge: Option<Gauge>,
    pub(crate) hits: Option<Hits>,
    pub(crate) words: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Bout {
    Off,
    Flip,
    Set(Matchup),
}

#[derive(Debug, PartialEq)]
pub(crate) enum Stance {
    Info,
    Versus(Matchup),
}

pub(crate) fn stance(bout: Option<Bout>, versus: bool) -> Stance {
    match bout {
        None if versus => Stance::Versus(Matchup::default()),
        None | Some(Bout::Off) => Stance::Info,
        Some(Bout::Flip) if versus => Stance::Info,
        Some(Bout::Flip) => Stance::Versus(Matchup { ask: true, ..Matchup::default() }),
        Some(Bout::Set(matchup)) => Stance::Versus(matchup),
    }
}

pub(crate) enum Lookup<'a> {
    Named(&'a str),
    Close(&'a str),
    Numbered(u32),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Switched {
    pub(crate) own: Vec<Switch>,
    pub(crate) spirit: Vec<Switch>,
    pub(crate) orbs: Vec<i32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Versus {
    pub(crate) foe: Foe,
    pub(crate) aimed: bool,
}

impl Versus {
    pub(crate) fn against(self, stats: &Entity) -> Foe {
        if self.aimed { self.foe.union(stats.answered().without(Identity::TraitMetal)) } else { self.foe }
    }

    pub(crate) fn bits(self) -> u32 {
        u32::from(self.foe.bits()) | if self.aimed { AIMED } else { 0 }
    }

    pub(crate) fn from_bits(bits: u32) -> Self {
        Self { foe: Foe::from_bits(u16::try_from(bits & u32::from(u16::MAX)).unwrap_or_default()), aimed: bits & AIMED != 0 }
    }
}

pub(super) const VERSUS_OFF_HINT: &str = "`--versus-off` takes nothing after it";
pub(super) const ENEMY_VERSUS_HINT: &str = "An enemy's `--versus` takes `hits`, `stats`, and abilities like crit or surge";
const EVERY: &str = "all";
pub(crate) const TARGETS: &str = "targets";
const OWN: [&str; 3] = [TARGETS, "target", "targeted"];
const PLAIN: [&str; 2] = ["traits", "trait"];
const SUBTLE: [&str; 2] = ["subtraits", "subtrait"];
const SUBTRAITS: [Identity; 5] = [Identity::TraitWitch, Identity::TraitEva, Identity::TraitColossus, Identity::TraitBehemoth, Identity::TraitSage];
const AIMED: u32 = 1 << 16;
const NO_TRAITS: &str = "none";
const SPIRIT_PREFIXES: [&str; 2] = ["conjure:", "c:"];
const SPIRIT_WORD: &str = "c:";
const SPIRIT_TAG: char = '~';
const ORB_PREFIXES: [&str; 2] = ["orb:", "o:"];
const ORB_SPAN: usize = 3;

const TRAITS: [(Identity, &[&str]); 15] = [
    (Identity::TraitRed, &["red"]),
    (Identity::TraitFloating, &["floating", "float"]),
    (Identity::TraitDark, &["dark", "black"]),
    (Identity::TraitMetal, &["metal"]),
    (Identity::TraitAngel, &["angel"]),
    (Identity::TraitAlien, &["alien"]),
    (Identity::TraitZombie, &["zombie"]),
    (Identity::TraitRelic, &["relic"]),
    (Identity::TraitAku, &["aku"]),
    (Identity::TraitTraitless, &["traitless", "white"]),
    (Identity::TraitWitch, &["witch"]),
    (Identity::TraitEva, &["eva"]),
    (Identity::TraitColossus, &["colossus", "baron"]),
    (Identity::TraitBehemoth, &["behemoth"]),
    (Identity::TraitSage, &["sage"]),
];

pub(super) const HITS_HINT: &str = "`hits` (`h`) takes 1, 2, 3, avg, or all";

pub(super) fn breaks(token: &str) -> bool {
    is_flag(token)
}

pub(super) fn versus_flag(token: &str) -> Option<Toggle> {
    match lower(token).as_str() {
        "--versus" => Some(Toggle::On),
        "--versus-off" => Some(Toggle::Off),
        "-v" => Some(Toggle::Flip),
        _ => None,
    }
}

pub(crate) fn switch_of(word: &str) -> Option<Switch> {
    match lower(word).replace('-', "").trim_end_matches('s') {
        "crit" | "critical" | "criticalhit" => Some(Switch::Critical),
        "savage" | "savageblow" => Some(Switch::Savage),
        "wave" | "miniwave" | "waveattack" => Some(Switch::Wave),
        "surge" | "minisurge" | "surgeattack" => Some(Switch::Surge),
        "explosion" | "blast" => Some(Switch::Explosion),
        "strengthen" | "strengthened" => Some(Switch::Strengthen),
        "kill" => Some(Switch::Kills),
        "weaken" | "weakened" => Some(Switch::Weaken),
        "intensity" | "intensify" | "intensified" => Some(Switch::Intensity),
        "orb" | "o" | "orb1" | "o1" => Some(Switch::Orb1),
        "orb2" | "o2" => Some(Switch::Orb2),
        _ => None,
    }
}

fn conjured(word: &str) -> Option<&str> {
    SPIRIT_PREFIXES.iter().find_map(|prefix| word.strip_prefix(prefix))
}

fn toggle_of(word: &str) -> Option<(Switch, bool)> {
    conjured(word).map_or_else(|| switch_of(word).map(|switch| (switch, false)), |rest| switch_of(rest).map(|switch| (switch, true)))
}

fn orb_named(word: &str) -> Option<i32> {
    match word.replace('-', "").trim_end_matches('s') {
        "berserker" | "berserk" => Some(BERSERKER),
        "cashback" | "cash" | "refund" => Some(CASH_BACK),
        "costdown" | "cost" => Some(COST_DOWN),
        "shortenedcooldown" | "cooldown" | "recharge" | "cd" => Some(COOLDOWN),
        _ => None,
    }
}

fn orb_at(words: &[String], at: usize) -> Option<(i32, usize)> {
    (1..=ORB_SPAN).rev().find_map(|step| {
        let joined = words.get(at..at + step)?.concat();
        let named = ORB_PREFIXES.iter().find_map(|prefix| joined.strip_prefix(prefix))?;

        orb_named(named).map(|content| (content, step))
    })
}

fn switch_at(words: &[String], at: usize) -> Option<(Switch, bool, usize)> {
    let joined = words.get(at..at + 2).map(|pair| pair.concat()).and_then(|pair| toggle_of(&pair)).map(|(switch, spirit)| (switch, spirit, 2));

    joined.or_else(|| words.get(at).and_then(|word| toggle_of(word)).map(|(switch, spirit)| (switch, spirit, 1)))
}

pub(crate) fn switches_of(words: &[String]) -> Result<Vec<Switch>, String> {
    let words: Vec<String> = words.iter().map(|word| lower(word)).collect();
    let mut switches = Vec::new();
    let mut at = 0;

    while at < words.len() {
        let (switch, step) = switch_at(&words, at).filter(|(_, spirit, _)| !spirit).map(|(switch, _, step)| (switch, step)).ok_or(ENEMY_VERSUS_HINT)?;

        switches.push(switch);
        at += step;
    }

    Ok(switches)
}

pub(super) fn matchup_of(tokens: &[&str]) -> Result<Matchup, String> {
    let mut matchup = Matchup::default();
    let mut at = 0;

    while let Some(token) = tokens.get(at) {
        at += 1;

        match lower(token).as_str() {
            "ask" => matchup.ask = true,
            "hits" | "hit" | "h" => {
                matchup.hits = Some(tokens.get(at).and_then(|word| hits_of(word)).ok_or(HITS_HINT)?);
                at += 1;
            }
            "stats" | "stat" | "s" => {
                matchup.gauge = Some(tokens.get(at).and_then(|word| gauge_of(word)).ok_or(STATS_HINT)?);
                at += 1;
            }
            _ => matchup.words.push((*token).to_owned()),
        }
    }

    Ok(matchup)
}

pub(crate) fn gauge_of(word: &str) -> Option<Gauge> {
    match lower(word).as_str() {
        "base" | "b" => Some(Gauge::Base),
        "avg" | "average" | "a" => Some(Gauge::Average),
        "max" | "maximum" | "m" => Some(Gauge::Maximum),
        _ => None,
    }
}

pub(crate) fn hits_of(word: &str) -> Option<Hits> {
    match lower(word).as_str() {
        "1" | "1st" | "first" | "one" => Some(Hits::Only(0)),
        "2" | "2nd" | "second" | "two" => Some(Hits::Only(1)),
        "3" | "3rd" | "third" | "three" => Some(Hits::Only(2)),
        "avg" | "average" => Some(Hits::Standing),
        "all" => Some(Hits::All),
        _ => None,
    }
}

pub(crate) const SWITCH_WORDS: [(Switch, &str); 11] = [
    (Switch::Critical, "crit"),
    (Switch::Savage, "savage"),
    (Switch::Wave, "wave"),
    (Switch::Surge, "surge"),
    (Switch::Explosion, "explosion"),
    (Switch::Strengthen, "strengthen"),
    (Switch::Kills, "kills"),
    (Switch::Weaken, "weaken"),
    (Switch::Intensity, "intensity"),
    (Switch::Orb1, "orb1"),
    (Switch::Orb2, "orb2"),
];

pub(crate) fn switch_word(switch: Switch) -> &'static str {
    SWITCH_WORDS.iter().find(|(held, _)| *held == switch).map_or("", |(_, word)| word)
}

pub(crate) fn spirit_word(switch: Switch) -> String {
    format!("{SPIRIT_WORD}{}", switch_word(switch))
}

pub(crate) fn hits_word(hits: Hits) -> &'static str {
    match hits {
        Hits::Only(0) => "1",
        Hits::Only(1) => "2",
        Hits::Only(_) => "3",
        Hits::Standing => "avg",
        Hits::All => "all",
    }
}

pub(crate) fn gauge_word(mode: Gauge) -> &'static str {
    match mode {
        Gauge::Base => "base",
        Gauge::Average => "avg",
        Gauge::Maximum => "max",
    }
}

pub(crate) fn lens_tag(lens: Lens) -> String {
    let block = if lens.versus { 'v' } else { 'i' };
    let gauge = match lens.mode {
        Gauge::Base => 'b',
        Gauge::Average => 'a',
        Gauge::Maximum => 'x',
    };
    let hits = match lens.hits {
        Hits::Only(0) => '1',
        Hits::Only(1) => '2',
        Hits::Only(_) => '3',
        Hits::Standing => 's',
        Hits::All => 'l',
    };

    let held = |switches: Switches| match switches.bits() {
        (0, 0) => String::new(),
        (on, off) => format!("{on:x}.{off:x}"),
    };
    let spirit = if lens.spirit.is_empty() { String::new() } else { format!("{SPIRIT_TAG}{}", held(lens.spirit)) };

    format!("{block}{gauge}{hits}{}{spirit}", held(lens.switches))
}

fn switches_tagged(tag: &str) -> Option<Switches> {
    if tag.is_empty() {
        return Some(Switches::default());
    }

    let (on, off) = tag.split_once('.')?;

    Some(Switches::from_bits(u16::from_str_radix(on, 16).ok()?, u16::from_str_radix(off, 16).ok()?))
}

pub(crate) fn lens_tagged(tag: &str) -> Option<Lens> {
    let mut chars = tag.chars();
    let versus = match chars.next()? {
        'v' => true,
        'i' => false,
        _ => return None,
    };
    let mode = match chars.next()? {
        'b' => Gauge::Base,
        'a' => Gauge::Average,
        'x' => Gauge::Maximum,
        _ => return None,
    };
    let hits = match chars.next()? {
        '1' => Hits::Only(0),
        '2' => Hits::Only(1),
        '3' => Hits::Only(2),
        's' => Hits::Standing,
        'l' => Hits::All,
        _ => return None,
    };
    let (own, spirit) = chars.as_str().split_once(SPIRIT_TAG).unwrap_or((chars.as_str(), ""));

    Some(Lens { mode, hits, switches: switches_tagged(own)?, spirit: switches_tagged(spirit)?, versus })
}

pub(crate) fn trait_of(word: &str) -> Option<Identity> {
    let named = |test: &dyn Fn(&str) -> bool| -> Vec<Identity> { TRAITS.iter().filter(|(_, names)| names.iter().any(|name| test(name))).map(|(label, _)| *label).collect() };
    let exact = named(&|name| name == word);
    let begun = named(&|name| name.starts_with(word));

    match (exact.as_slice(), begun.as_slice()) {
        ([label], _) | ([], [label]) => Some(*label),
        _ => None,
    }
}

fn group(subtle: Option<bool>) -> Foe {
    let kept = |label: &Identity| *label != Identity::TraitMetal && subtle.is_none_or(|subtle| SUBTRAITS.contains(label) == subtle);

    Foe::LABELS.into_iter().filter(kept).fold(Foe::default(), Foe::with)
}

fn read_word(versus: Versus, word: &str) -> Option<Versus> {
    let joined = |foe: Foe| Some(Versus { foe: versus.foe.union(foe), ..versus });

    match word {
        NO_TRAITS => Some(Versus::default()),
        EVERY => joined(group(None)),
        _ if PLAIN.contains(&word) => joined(group(Some(false))),
        _ if SUBTLE.contains(&word) => joined(group(Some(true))),
        _ if OWN.contains(&word) => Some(Versus { aimed: true, ..versus }),
        _ => trait_of(word).and_then(|label| joined(Foe::default().with(label))),
    }
}

fn settled(versus: Versus, pending: &mut Vec<&str>, enemy: &dyn Fn(Lookup<'_>) -> Option<Foe>) -> Result<Versus, String> {
    if pending.is_empty() {
        return Ok(versus);
    }

    let name = pending.join(" ");

    pending.clear();
    enemy(Lookup::Close(&name)).map(|foe| Versus { foe: versus.foe.union(foe), ..versus }).ok_or(name)
}

pub(crate) fn versus_of(tokens: &[&str], enemy: &dyn Fn(Lookup<'_>) -> Option<Foe>) -> Result<(Versus, Switched), String> {
    let words: Vec<String> = tokens.iter().flat_map(|token| token.split(',')).map(lower).filter(|word| !word.is_empty()).collect();
    let mut versus = Versus::default();
    let mut asked = Switched::default();
    let mut pending: Vec<&str> = Vec::new();
    let mut at = 0;

    while let Some(word) = words.get(at).map(String::as_str) {
        let spanned = (at + 2..=words.len()).rev().find_map(|end| enemy(Lookup::Named(&words[at..end].join(" "))).map(|foe| (Some(foe), end - at)));

        if spanned.is_none()
            && let Some((content, step)) = orb_at(&words, at)
        {
            versus = settled(versus, &mut pending, enemy)?;
            asked.orbs.push(content);
            at += step;
            continue;
        }

        if spanned.is_none()
            && let Some((switch, spirit, step)) = switch_at(&words, at)
        {
            versus = settled(versus, &mut pending, enemy)?;
            if spirit { asked.spirit.push(switch) } else { asked.own.push(switch) }
            at += step;
            continue;
        }

        let single = || enemy_id(word).and_then(|id| enemy(Lookup::Numbered(id))).or_else(|| enemy(Lookup::Named(word)));
        let (foe, step) = match spanned {
            Some(found) => found,
            None if read_word(Versus::default(), word).is_some() => (None, 1),
            None => match single() {
                Some(foe) => (Some(foe), 1),
                None => {
                    pending.push(word);
                    at += 1;
                    continue;
                }
            },
        };

        versus = settled(versus, &mut pending, enemy)?;
        versus = match foe {
            Some(foe) => Versus { foe: versus.foe.union(foe), ..versus },
            None => read_word(versus, word).unwrap_or(versus),
        };
        at += step;
    }

    Ok((settled(versus, &mut pending, enemy)?, asked))
}

pub(crate) fn trait_word(label: Identity) -> &'static str {
    TRAITS.iter().find(|(held, _)| *held == label).and_then(|(_, names)| names.first().copied()).unwrap_or_default()
}

pub(crate) fn versus_picked(values: &[String]) -> Versus {
    values.iter().fold(Versus::default(), |versus, value| read_word(versus, value).unwrap_or(versus))
}
