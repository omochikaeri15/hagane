use std::fmt;
#[cfg(feature = "disk")]
use std::fs;
#[cfg(feature = "disk")]
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const LINEUP_OPEN: &str = "{{Lineup";
const YAML_INDICATORS: [char; 19] = ['-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`'];
const DOCUMENT_BREAK: &str = "\n---\n";
const TREASURE_HEADS: [&str; 3] = ["EoC Treasures", "ItF Treasures", "CotC Treasures"];
const DEFAULT_CANNON: &str = "Default";
const UNNAMED_LINEUP: &str = "Lineup";
const UNSAFE_NAME: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
const LINEUP_CLOSE: &str = "}}";
const LEVEL_JOIN: char = '+';
pub const ENGLISH: &str = "en";
pub const TOP_LEVEL: u8 = u8::MAX;
const WIKI_NAMES: [&str; 2] = ["lineup", "template:lineup"];
const WIKI_PIPE: &str = "{{!}}";
const LEVEL_MARKS: [&str; 5] = ["lvl.", "lvl", "lv.", "lv", "level"];
const FREE_SLOT: &str = "?";
const FENCE: &str = "```";
const DOCUMENT_MARK: &str = "---";
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const PNG_HEAD: usize = 33;
const PNG_TEXT: &[u8; 4] = b"iTXt";
const PNG_KEY: &str = "yaml";
const CRC_POLYNOMIAL: u32 = 0xedb8_8320;
#[cfg(feature = "disk")]
const EXPORTS: &str = "exports";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    #[default]
    File,
    Copy,
}

impl Action {
    pub const ALL: [Action; 2] = [Action::File, Action::Copy];

    pub fn label(self) -> &'static str {
        match self {
            Action::File => "File",
            Action::Copy => "Copy",
        }
    }

    pub fn named(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.label() == label)
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Image,
    Yaml,
    WikiText,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Image, Format::Yaml, Format::WikiText];

    pub fn label(self) -> &'static str {
        match self {
            Format::Image => "Image",
            Format::Yaml => "YAML",
            Format::WikiText => "WikiText",
        }
    }

    pub fn named(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.label() == label)
    }

    pub fn language(self) -> Option<&'static str> {
        match self {
            Format::WikiText => Some(ENGLISH),
            Format::Image | Format::Yaml => None,
        }
    }

    fn extension(self) -> Option<&'static str> {
        match self {
            Format::Image => Some("png"),
            Format::Yaml => Some("yaml"),
            Format::WikiText => Some("wikitext"),
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Export {
    #[default]
    Image,
    Graph,
    Yaml,
    WikiText,
}

impl Export {
    pub const CAT: [Export; 4] = [Export::Image, Export::Graph, Export::Yaml, Export::WikiText];
    pub const ENEMY: [Export; 2] = [Export::Image, Export::Graph];

    pub fn label(self) -> &'static str {
        match self {
            Export::Image => Format::Image.label(),
            Export::Graph => "Graph",
            Export::Yaml => Format::Yaml.label(),
            Export::WikiText => Format::WikiText.label(),
        }
    }

    pub fn named(label: &str) -> Option<Self> {
        Self::CAT.into_iter().find(|export| export.label() == label)
    }

    pub fn text(self) -> Option<Format> {
        match self {
            Export::Yaml => Some(Format::Yaml),
            Export::WikiText => Some(Format::WikiText),
            Export::Image | Export::Graph => None,
        }
    }
}

impl fmt::Display for Export {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Talent {
    pub name: String,
    pub level: u8,
    pub max_level: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    pub id: String,
    pub name: String,
    pub level: String,
    pub talents: Vec<Talent>,
    pub orbs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub effect: String,
    pub name: String,
    pub set: String,
    pub level: i32,
    pub plain: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Base {
    pub cannon: Option<Part>,
    pub foundation: Option<Part>,
    pub style: Option<Part>,
    pub castle: Option<i32>,
    pub techs: Vec<(String, String)>,
    pub treasures: [Vec<(String, i32)>; 3],
    pub powerups: Vec<String>,
    pub altar: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lineup {
    pub version: String,
    pub name: String,
    pub title: Option<String>,
    pub base: Base,
    pub units: Vec<Unit>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    pub format: Format,
    pub name: Option<String>,
    pub base: Option<Base>,
    pub units: Vec<Unit>,
}

pub fn folded(text: &str) -> String {
    text.chars().filter(|glyph| glyph.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub fn address(text: &str) -> Option<(u32, usize)> {
    let (id, form) = text.trim().split_once('-')?;
    let digits = |term: &str| !term.is_empty() && term.bytes().all(|glyph| glyph.is_ascii_digit());

    if !digits(id) || !digits(form) {
        return None;
    }

    Some((id.parse().ok()?, form.parse::<usize>().ok()?.checked_sub(1)?))
}

fn bracketed(text: &str) -> (&str, Option<&str>) {
    let text = text.trim();

    text.strip_suffix(']')
        .and_then(|held| held.rsplit_once('['))
        .map_or((text, None), |(head, inner)| (head.trim_end(), Some(inner.trim())))
}

fn leveled(text: &str) -> Talent {
    let text = text.trim().trim_start_matches(['*', '-']).trim();
    let bare = text.trim_end_matches([')', ']']).trim_end();
    let digits = bare.bytes().rev().take_while(u8::is_ascii_digit).count();

    if digits == 0 {
        return Talent { name: text.to_owned(), level: TOP_LEVEL, max_level: 0 };
    }

    let (head, number) = bare.split_at(bare.len() - digits);
    let head = head.trim_end_matches(['(', '[']).trim_end();
    let lowered = head.to_ascii_lowercase();
    let cut = LEVEL_MARKS.iter().find(|mark| lowered.ends_with(*mark)).map_or(head.len(), |mark| head.len() - mark.len());
    let name = head.get(..cut).unwrap_or(head).trim_end_matches([' ', ':', ',', '(', '[', '-']);

    Talent { name: name.to_owned(), level: number.parse().unwrap_or(TOP_LEVEL), max_level: 0 }
}

fn unquoted(text: &str) -> String {
    let text = text.trim();
    let inner = |mark: char| text.strip_prefix(mark).and_then(|held| held.strip_suffix(mark)).filter(|_| text.len() >= 2);

    match (inner('"'), inner('\'')) {
        (Some(held), _) => held.replace("\\\"", "\"").replace("\\\\", "\\"),
        (None, Some(held)) => held.replace("''", "'"),
        (None, None) => text.to_owned(),
    }
}

fn is_level(text: &str) -> bool {
    text.starts_with(|glyph: char| glyph.is_ascii_digit()) && text.chars().all(|glyph| glyph.is_ascii_digit() || glyph == LEVEL_JOIN)
}

fn yaml_part(value: &str) -> Part {
    let (head, level) = bracketed(value);
    let (name, effect) = head.strip_suffix(')').and_then(|held| held.rsplit_once('(')).map_or((head, ""), |(name, effect)| (name.trim_end(), effect.trim()));

    Part { name: name.to_owned(), effect: effect.to_owned(), level: level.and_then(|level| level.parse().ok()).unwrap_or(0), ..Part::default() }
}

fn valued(items: &[String]) -> Vec<(String, i32)> {
    items
        .iter()
        .filter_map(|item| {
            let (name, value) = bracketed(item);

            Some((name.to_owned(), value?.parse().ok()?))
        })
        .collect()
}

fn read_yaml(text: &str) -> Option<Sheet> {
    let mut entries: Vec<(String, String, Vec<String>)> = Vec::new();

    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') || line.starts_with(FENCE) || line.starts_with(DOCUMENT_MARK) {
            continue;
        }

        if let Some(item) = line.strip_prefix('-') {
            if let Some((_, _, items)) = entries.last_mut() {
                items.push(unquoted(item));
            }

            continue;
        }

        if let Some((key, value)) = line.split_once(':') {
            entries.push((key.trim().to_ascii_lowercase(), unquoted(value), Vec::new()));
        }
    }

    let mut sheet = Sheet { format: Format::Yaml, ..Sheet::default() };
    let mut base = Base::default();
    let (mut based, mut known) = (false, false);

    for (key, value, items) in entries {
        let mut stated = true;

        match key.as_str() {
            "name" => {
                sheet.name = Some(value);
                stated = false;
                known = true;
            }
            "cat" => {
                let (head, tail) = bracketed(&value);
                let id = tail.filter(|tail| address(tail).is_some());

                sheet.units.push(Unit { id: id.unwrap_or_default().to_owned(), name: if id.is_some() { head.to_owned() } else { value.clone() }, ..Unit::default() });
                stated = false;
                known = true;
            }
            "level" | "talents" | "orbs" => {
                if let Some(unit) = sheet.units.last_mut() {
                    match key.as_str() {
                        "level" => unit.level = value.split_whitespace().collect(),
                        "talents" => unit.talents = items.iter().map(|item| leveled(item)).collect(),
                        _ => unit.orbs = items,
                    }
                }

                stated = false;
                known = true;
            }
            "game version" => {}
            "cannon" => base.cannon = Some(yaml_part(&value)),
            "foundation" => base.foundation = Some(yaml_part(&value)),
            "style" => base.style = Some(yaml_part(&value)),
            "cat base level" => base.castle = value.parse().ok(),
            "tech" => base.techs = items.iter().filter_map(|item| Some(bracketed(item)).and_then(|(name, level)| Some((name.to_owned(), level?.to_owned())))).collect(),
            "powerups" => base.powerups = items,
            "aku altar seal" => base.altar = value.parse().ok(),
            other => match TREASURE_HEADS.iter().position(|head| other == head.to_ascii_lowercase() || other == head.trim_end_matches('s').to_ascii_lowercase()) {
                Some(arc) => base.treasures[arc] = valued(&items),
                None => stated = false,
            },
        }

        based |= stated;
    }

    sheet.base = based.then_some(base);

    (known || based).then_some(sheet)
}

fn wiki_fields(body: &str) -> Vec<&str> {
    let bytes = body.as_bytes();
    let mut fields = Vec::new();
    let (mut start, mut at, mut braces, mut links) = (0, 0, 0usize, 0usize);

    while let Some(glyph) = bytes.get(at) {
        let paired = bytes.get(at + 1) == Some(glyph);

        match glyph {
            b'{' if paired => {
                braces += 1;
                at += 1;
            }
            b'}' if paired && braces == 0 => {
                fields.push(body.get(start..at).unwrap_or_default());

                return fields;
            }
            b'}' if paired => {
                braces -= 1;
                at += 1;
            }
            b'[' if paired => {
                links += 1;
                at += 1;
            }
            b']' if paired => {
                links = links.saturating_sub(1);
                at += 1;
            }
            b'|' if braces == 0 && links == 0 => {
                fields.push(body.get(start..at).unwrap_or_default());
                start = at + 1;
            }
            _ => {}
        }

        at += 1;
    }

    fields.push(body.get(start..).unwrap_or_default());
    fields
}

fn read_part(value: &str) -> Option<Part> {
    if value.is_empty() {
        return None;
    }

    let (name, level) = value.rsplit_once(' ').and_then(|(name, level)| Some((name.trim_end(), level.parse::<i32>().ok()?))).unwrap_or((value, 0));

    Some(Part { name: name.to_owned(), set: name.to_owned(), level, plain: name.eq_ignore_ascii_case(DEFAULT_CANNON), ..Part::default() })
}

fn read_wiki(body: &str) -> Option<Sheet> {
    let mut fields = wiki_fields(body).into_iter();

    if !WIKI_NAMES.contains(&fields.next()?.trim().to_ascii_lowercase().as_str()) {
        return None;
    }

    let mut sheet = Sheet { format: Format::WikiText, ..Sheet::default() };
    let mut seats: Vec<Option<Unit>> = Vec::new();
    let mut talents: Vec<(usize, Vec<Talent>)> = Vec::new();
    let mut notes = String::new();
    let mut base = Base::default();
    let mut based = false;

    for field in fields {
        let named = field.split_once('=').map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().replace(WIKI_PIPE, "|")));
        let seat = named.as_ref().and_then(|(key, _)| key.strip_prefix("talent")).and_then(|seat| seat.parse::<usize>().ok()).and_then(|seat| seat.checked_sub(1));
        let placed = match named.as_ref() {
            Some((key, value)) if !key.is_empty() && key.bytes().all(|glyph| glyph.is_ascii_digit()) => Some(value.as_str()),
            Some(_) => None,
            None => Some(field.trim()),
        };

        if let Some(value) = placed.filter(|value| !value.is_empty()) {
            match seats.last_mut() {
                Some(Some(unit)) if is_level(value) && unit.level.is_empty() => unit.level = value.to_owned(),
                _ if is_level(value) => {}
                _ if value == FREE_SLOT => seats.push(None),
                _ => seats.push(Some(Unit { name: value.replace(WIKI_PIPE, "|"), ..Unit::default() })),
            }

            continue;
        }

        let Some((key, value)) = named else {
            continue;
        };

        match (key.as_str(), seat) {
            (_, Some(seat)) => talents.push((seat, value.split([',', ';', '\n']).filter(|piece| !piece.trim().is_empty()).map(leveled).collect())),
            ("cannon", _) => base.cannon = read_part(&value),
            ("style", _) => base.style = read_part(&value),
            ("foundation", _) => base.foundation = read_part(&value),
            ("items", _) => base.powerups = value.split(',').map(|item| item.trim().to_owned()).filter(|item| !item.is_empty()).collect(),
            ("notes", _) => notes = value,
            ("name", _) => sheet.name = Some(value).filter(|name| !name.is_empty()),
            _ => continue,
        }

        based |= matches!(key.as_str(), "cannon" | "style" | "foundation" | "items");
    }

    for (seat, listed) in talents {
        if let Some(Some(unit)) = seats.get_mut(seat) {
            unit.talents = listed;
        }
    }

    for line in notes.lines().map(|line| line.trim().trim_start_matches('*').trim()) {
        let worn = |unit: &Unit| {
            let (head, rest) = line.split_at_checked(unit.name.len())?;

            rest.strip_prefix(':').filter(|_| head.to_lowercase() == unit.name.to_lowercase())
        };

        if let Some((unit, worn)) = seats.iter_mut().flatten().find_map(|unit| worn(unit).map(|worn| (unit, worn))) {
            unit.orbs.extend(worn.split(',').map(|orb| orb.trim().to_owned()).filter(|orb| !orb.is_empty()));
        }
    }

    sheet.units = seats.into_iter().flatten().collect();
    sheet.base = based.then_some(base);

    Some(sheet)
}

pub fn read(text: &str) -> Option<Sheet> {
    let text = text.trim_start_matches('\u{feff}');
    let lowered = text.to_ascii_lowercase();
    let opened = lowered.match_indices("{{").find(|(at, _)| {
        let rest = lowered.get(at + 2..).unwrap_or_default().trim_start();

        WIKI_NAMES.iter().any(|name| rest.strip_prefix(name).is_some_and(|rest| rest.trim_start().starts_with(['|', '}'])))
    });

    match opened {
        Some((at, _)) => read_wiki(text.get(at + 2..).unwrap_or_default()),
        None => read_yaml(text),
    }
}

fn crc(parts: &[&[u8]]) -> u32 {
    let mut held = u32::MAX;

    for byte in parts.iter().flat_map(|part| part.iter()) {
        held ^= u32::from(*byte);

        for _ in 0..8 {
            held = if held & 1 == 1 { (held >> 1) ^ CRC_POLYNOMIAL } else { held >> 1 };
        }
    }

    !held
}

pub fn embed(png: &[u8], text: &str) -> Option<Vec<u8>> {
    let (head, rest) = png.split_at_checked(PNG_HEAD).filter(|_| png.starts_with(&PNG_SIGNATURE))?;
    let mut data = Vec::with_capacity(PNG_KEY.len() + text.len() + 5);

    data.extend_from_slice(PNG_KEY.as_bytes());
    data.extend_from_slice(&[0, 0, 0, 0, 0]);
    data.extend_from_slice(text.as_bytes());

    let mut held = Vec::with_capacity(png.len() + data.len() + 12);

    held.extend_from_slice(head);
    held.extend_from_slice(&u32::try_from(data.len()).ok()?.to_be_bytes());
    held.extend_from_slice(PNG_TEXT);
    held.extend_from_slice(&data);
    held.extend_from_slice(&crc(&[PNG_TEXT, &data]).to_be_bytes());
    held.extend_from_slice(rest);

    Some(held)
}

pub fn embedded(png: &[u8]) -> Option<String> {
    let mut rest = png.strip_prefix(&PNG_SIGNATURE)?;

    while let Some((head, after)) = rest.split_at_checked(8) {
        let size = usize::try_from(u32::from_be_bytes(head.get(..4)?.try_into().ok()?)).ok()?;
        let (data, tail) = after.split_at_checked(size)?;

        if head.get(4..) == Some(PNG_TEXT)
            && let Some(body) = data.strip_prefix(PNG_KEY.as_bytes()).and_then(|body| body.strip_prefix(&[0, 0, 0]))
        {
            let mut fields = body.splitn(3, |byte| *byte == 0);

            return fields.nth(2).and_then(|text| String::from_utf8(text.to_vec()).ok());
        }

        rest = tail.get(4..)?;
    }

    None
}

pub fn text_of(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&PNG_SIGNATURE) {
        return embedded(bytes);
    }

    Some(String::from_utf8_lossy(bytes).into_owned())
}

pub fn level(base: u32, plus: u32) -> String {
    if plus > 0 { format!("{base}{LEVEL_JOIN}{plus}") } else { base.to_string() }
}

pub fn yaml(unit: &Unit) -> String {
    let mut lines = vec![format!("Cat: {} [{}]", unit.name, unit.id), format!("Level: {}", unit.level)];

    if !unit.talents.is_empty() {
        lines.push("Talents:".to_owned());
        lines.extend(unit.talents.iter().map(|talent| match talent.max_level > 1 {
            true => format!("- {} [{}]", talent.name, talent.level),
            false => format!("- {}", talent.name),
        }));
    }

    if !unit.orbs.is_empty() {
        lines.push("Orbs:".to_owned());
        lines.extend(unit.orbs.iter().map(|orb| format!("- {}", scalar(&orb.replace(": ", " ")))));
    }

    lines.join("\n")
}

fn talent_note(talent: &Talent) -> String {
    if talent.max_level > 1 { format!("{} Lv. {}", talent.name, talent.level) } else { talent.name.clone() }
}

fn orb_note(unit: &Unit) -> Option<String> {
    (!unit.orbs.is_empty()).then(|| format!("{}: {}", unit.name, unit.orbs.join(", ")))
}

fn listed(lines: &mut Vec<String>, head: &str, items: Vec<String>) {
    if items.is_empty() {
        return;
    }

    lines.push(format!("{head}:"));
    lines.extend(items.into_iter().map(|item| format!("- {item}")));
}

fn scalar(text: &str) -> String {
    let plain = !text.is_empty()
        && text.trim() == text
        && !text.starts_with(YAML_INDICATORS)
        && !text.ends_with(':')
        && !text.contains(": ")
        && !text.contains(" #");

    match plain {
        true => text.to_owned(),
        false => format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")),
    }
}

fn base_yaml(lineup: &Lineup) -> String {
    let base = &lineup.base;
    let part = |label: &str, part: Option<&Part>| part.map(|part| format!("{label}: {} ({}) [{}]", part.name, part.effect, part.level));
    let mut lines = vec![format!("Name: {}", scalar(&lineup.name)), format!("Game Version: {}", lineup.version)];

    lines.extend(part("Cannon", base.cannon.as_ref()));
    lines.extend(part("Foundation", base.foundation.as_ref()));
    lines.extend(part("Style", base.style.as_ref()));
    lines.extend(base.castle.map(|level| format!("Cat Base Level: {level}")));
    listed(&mut lines, "Tech", base.techs.iter().map(|(name, level)| format!("{name} [{level}]")).collect());

    for (head, sets) in TREASURE_HEADS.iter().zip(&base.treasures) {
        listed(&mut lines, head, sets.iter().map(|(name, value)| format!("{name} [{value}]")).collect());
    }

    listed(&mut lines, "Powerups", base.powerups.clone());
    lines.extend(base.altar.map(|level| format!("Aku Altar Seal: {level}")));
    lines.join("\n")
}

pub fn lineup_yaml(lineup: &Lineup) -> String {
    std::iter::once(base_yaml(lineup)).chain(lineup.units.iter().map(yaml)).collect::<Vec<_>>().join(DOCUMENT_BREAK)
}

fn wiki_part(head: &str, part: Option<&Part>) -> Option<String> {
    let part = part?;

    Some(if part.plain { format!("|{head} = {DEFAULT_CANNON}") } else { format!("|{head} = {} {}", part.set, part.level) })
}

pub fn lineup_wikitext(lineup: &Lineup) -> String {
    let base = &lineup.base;
    let mut gear: Vec<String> = [("cannon", base.cannon.as_ref()), ("style", base.style.as_ref()), ("foundation", base.foundation.as_ref())]
        .into_iter()
        .filter_map(|(head, part)| wiki_part(head, part))
        .collect();

    if !base.powerups.is_empty() {
        gear.push(format!("|items = {}", base.powerups.join(", ")));
    }

    wiki(&lineup.units, gear, lineup.title.as_deref())
}

pub fn wikitext(units: &[Unit]) -> String {
    wiki(units, Vec::new(), None)
}

fn wiki(units: &[Unit], gear: Vec<String>, name: Option<&str>) -> String {
    let mut lines = vec![LINEUP_OPEN.to_owned()];

    for (slot, unit) in units.iter().enumerate() {
        lines.push(format!("|{}|{}", unit.name, unit.level));

        if !unit.talents.is_empty() {
            lines.push(format!("|talent{} = {}", slot + 1, unit.talents.iter().map(talent_note).collect::<Vec<_>>().join(", ")));
        }
    }

    lines.extend(gear);

    let notes: Vec<String> = units.iter().filter_map(orb_note).collect();

    match notes.as_slice() {
        [] => {}
        [only] => lines.push(format!("|notes = {only}")),
        several => {
            lines.push("|notes =".to_owned());
            lines.extend(several.iter().map(|note| format!("* {note}")));
        }
    }

    if let Some(name) = name {
        lines.push(format!("|name = {}", name.replace('|', "{{!}}")));
    }

    lines.push(LINEUP_CLOSE.to_owned());
    lines.join("\n")
}

pub fn text(unit: &Unit, format: Format) -> Option<String> {
    match format {
        Format::Image => None,
        Format::Yaml => Some(yaml(unit)),
        Format::WikiText => Some(wikitext(std::slice::from_ref(unit))),
    }
}

pub fn lineup_text(lineup: &Lineup, format: Format) -> Option<String> {
    match format {
        Format::Image => None,
        Format::Yaml => Some(lineup_yaml(lineup)),
        Format::WikiText => Some(lineup_wikitext(lineup)),
    }
}

pub fn lineup_file_name(lineup: &Lineup, format: Format) -> Option<String> {
    named_file(&lineup.name, format)
}

pub fn named_file(name: &str, format: Format) -> Option<String> {
    let safe: String = name.chars().filter(|glyph| !UNSAFE_NAME.contains(glyph) && !glyph.is_control()).collect();
    let safe = safe.trim();
    let stem = if safe.is_empty() { UNNAMED_LINEUP } else { safe };

    format.extension().map(|extension| format!("{stem}.{extension}"))
}

pub fn file_name(unit: &Unit, format: Format) -> Option<String> {
    let safe: String = unit.level.chars().filter(|glyph| glyph.is_ascii_alphanumeric() || *glyph == LEVEL_JOIN).collect();

    format.extension().map(|extension| format!("{}.Lv{safe}.{extension}", unit.id))
}

#[cfg(feature = "disk")]
pub fn save_bytes(body: &[u8], file_name: &str) -> Result<PathBuf, String> {
    let folder = Path::new(EXPORTS);

    fs::create_dir_all(folder).map_err(|err| err.to_string())?;

    let path = folder.join(file_name);

    fs::write(&path, body).map_err(|err| err.to_string())?;

    Ok(path)
}

#[cfg(feature = "disk")]
pub fn save(body: &str, file_name: &str) -> Result<PathBuf, String> {
    save_bytes(format!("{body}\n").as_bytes(), file_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dragon() -> Unit {
        let talent = |name: &str, level, max_level| Talent { name: name.to_owned(), level, max_level };

        Unit {
            id: "312-3".to_owned(),
            name: "Li'l King Dragon Cat".to_owned(),
            level: level(50, 60),
            talents: vec![talent("Mini-Wave", 10, 10), talent("Survive", 10, 10), talent("Immune to Surge", 1, 1), talent("HP Buff", 10, 10), talent("Attack Buff", 10, 10)],
            orbs: vec!["Attack Up S: Alien".to_owned()],
        }
    }

    // The owner's reference, line for line, with the ID moved to the end so a parser reads the
    // line as plain text instead of the start of a list.
    #[test]
    fn yaml_matches_the_reference() {
        let expected = "Cat: Li'l King Dragon Cat [312-3]\nLevel: 50+60\nTalents:\n- Mini-Wave [10]\n- Survive [10]\n- Immune to Surge\n- HP Buff [10]\n- Attack Buff [10]\nOrbs:\n- Attack Up S Alien";

        assert_eq!(yaml(&dragon()), expected);
    }

    fn holy() -> Base {
        let part = |effect: &str, set: &str, level| Some(Part { effect: effect.to_owned(), name: set.to_owned(), set: set.to_owned(), level, plain: false });

        Base {
            cannon: part("Zombie", "Holy Blast", 30),
            foundation: part("Zombie", "Holy Blast", 20),
            style: part("Toxic", "Breakerblast", 20),
            powerups: vec!["Rich Cat".to_owned(), "Sniper the Cat".to_owned()],
            ..Base::default()
        }
    }

    // The friend's everyday reference with the version on top, then one section per cat,
    // each split by YAML's own document marker.
    #[test]
    fn a_lineup_is_its_setup_then_one_section_per_cat() {
        let lineup = Lineup { version: "16.1.0".to_owned(), name: "Holy".to_owned(), base: holy(), units: vec![dragon()], ..Lineup::default() };
        let expected = "Name: Holy\nGame Version: 16.1.0\nCannon: Holy Blast (Zombie) [30]\nFoundation: Holy Blast (Zombie) [20]\nStyle: Breakerblast (Toxic) [20]\nPowerups:\n- Rich Cat\n- Sniper the Cat\n---\nCat: Li'l King Dragon Cat [312-3]";

        assert!(lineup_yaml(&lineup).starts_with(expected));
        assert_eq!(lineup_yaml(&lineup).matches("\n---\n").count(), 1);
    }

    // Anything short of the maximum is listed and everything else is left out, so a maxed
    // account writes no tech or treasure lines at all.
    #[test]
    fn only_what_falls_short_is_listed() {
        let base = Base {
            cannon: Some(Part { effect: "Freeze".to_owned(), name: "Thunderbolt".to_owned(), set: "Thunderbolt".to_owned(), level: 10, plain: false }),
            foundation: Some(Part { effect: "Alien".to_owned(), name: "Breakerblast".to_owned(), set: "Breakerblast".to_owned(), level: 20, plain: false }),
            castle: Some(29),
            techs: vec![("Cat Cannon Attack".to_owned(), level(9, 10))],
            treasures: [vec![("Legendary Cat Sword".to_owned(), 200)], vec![("Blood Fruit".to_owned(), 200)], vec![("Cat God Mask Ch.1".to_owned(), 0)]],
            altar: Some(1),
            ..Base::default()
        };
        let lineup = Lineup { version: "16.1.0".to_owned(), base, ..Lineup::default() };
        let expected = "Name: \"\"\nGame Version: 16.1.0\nCannon: Thunderbolt (Freeze) [10]\nFoundation: Breakerblast (Alien) [20]\nCat Base Level: 29\nTech:\n- Cat Cannon Attack [9+10]\nEoC Treasures:\n- Legendary Cat Sword [200]\nItF Treasures:\n- Blood Fruit [200]\nCotC Treasures:\n- Cat God Mask Ch.1 [0]\nAku Altar Seal: 1";

        assert_eq!(lineup_yaml(&lineup), expected);

        // A name a YAML reader would misread gets quoted instead.
        assert!(lineup_yaml(&Lineup { name: "Floor 3: \"Cyclone\"".to_owned(), ..Lineup::default() }).starts_with("Name: \"Floor 3: \\\"Cyclone\\\"\"\n"));
    }

    // The template takes the cannon and parts by their cannon's name with the level after a
    // space, and the battle items as a comma list.
    #[test]
    fn lineup_wikitext_fills_the_templates_own_fields() {
        let lineup = Lineup { version: "16.1.0".to_owned(), title: Some("Holy | Zombie".to_owned()), base: holy(), units: vec![dragon()], ..Lineup::default() };
        let text = lineup_wikitext(&lineup);

        assert!(text.contains("|talent1 = Mini-Wave Lv. 10"));
        assert!(text.ends_with("|cannon = Holy Blast 30\n|style = Breakerblast 20\n|foundation = Holy Blast 20\n|items = Rich Cat, Sniper the Cat\n|notes = Li'l King Dragon Cat: Attack Up S: Alien\n|name = Holy {{!}} Zombie\n}}"));
        assert_eq!(lineup_file_name(&Lineup { name: "a/b: c".to_owned(), ..Lineup::default() }, Format::Yaml).as_deref(), Some("ab c.yaml"));
    }

    // Talents sit right under their cat, as strategy pages write them, and orbs go in the notes
    // since the template has no slot for them. A dojo orb has no trait to name.
    #[test]
    fn wikitext_puts_talents_under_the_cat_and_orbs_in_the_notes() {
        let expected = "{{Lineup\n|Li'l King Dragon Cat|50+60\n|talent1 = Mini-Wave Lv. 10, Survive Lv. 10, Immune to Surge, HP Buff Lv. 10, Attack Buff Lv. 10\n|notes = Li'l King Dragon Cat: Attack Up S: Alien\n}}";
        let plain = Unit { id: "000-1".to_owned(), name: "Cat".to_owned(), level: level(20, 0), ..Unit::default() };
        let dojo = Unit { orbs: vec!["Resist Waves D".to_owned()], ..plain.clone() };

        assert_eq!(wikitext(&[dragon()]), expected);
        assert_eq!(wikitext(&[plain]), "{{Lineup\n|Cat|20\n}}");
        assert_eq!(yaml(&dojo), "Cat: Cat [000-1]\nLevel: 20\nOrbs:\n- Resist Waves D");
        assert!(wikitext(&[dragon(), dojo]).ends_with("|notes =\n* Li'l King Dragon Cat: Attack Up S: Alien\n* Cat: Resist Waves D\n}}"));
    }

    // What the app writes, it has to read back the same, or an export could never be shared.
    #[test]
    fn an_exported_lineup_reads_back_as_written() {
        let written = Lineup { version: "16.1.0".to_owned(), name: "Floor 3: Cyclone".to_owned(), base: holy(), units: vec![dragon()], ..Lineup::default() };
        let sheet = read(&lineup_yaml(&written)).unwrap();
        let unit = &sheet.units[0];
        let base = sheet.base.unwrap();

        assert_eq!(sheet.name.as_deref(), Some("Floor 3: Cyclone"));
        assert_eq!((unit.id.as_str(), unit.name.as_str(), unit.level.as_str()), ("312-3", "Li'l King Dragon Cat", "50+60"));
        assert_eq!(unit.talents[0], Talent { name: "Mini-Wave".to_owned(), level: 10, max_level: 0 });
        assert_eq!(unit.talents[2], Talent { name: "Immune to Surge".to_owned(), level: TOP_LEVEL, max_level: 0 });
        assert_eq!(unit.orbs, ["Attack Up S Alien"]);
        assert_eq!(base.cannon.map(|part| (part.name, part.effect, part.level)), Some(("Holy Blast".to_owned(), "Zombie".to_owned(), 30)));
        assert_eq!(base.powerups, ["Rich Cat", "Sniper the Cat"]);

        let sheet = read(&lineup_wikitext(&written)).unwrap();

        assert_eq!(sheet.units[0].talents[1], Talent { name: "Survive".to_owned(), level: 10, max_level: 0 });
        assert_eq!(sheet.units[0].orbs, ["Attack Up S: Alien"]);
        assert_eq!(sheet.base.unwrap().style.map(|part| (part.name, part.level)), Some(("Breakerblast".to_owned(), 20)));
    }

    // Wiki pages are hand-written: levels are optional, "?" is a free slot, a talent line can sit
    // anywhere and still belongs to the slot it numbers, and a link may hold a pipe of its own.
    #[test]
    fn hand_written_wikitext_is_read_as_the_wiki_reads_it() {
        let page = "Intro text.\n{{lineup|Cat|Tank Cat|20|?|Dark Cat|20+90\n|notes = See [[Cat Combos|combos]].\n|talent4 = Mini-Wave (Lv 5), Survive\n|cannon = Thunderbolt\n|items = Rich Cat, Cat CPU}} After.";
        let sheet = read(page).unwrap();
        let seated: Vec<(&str, &str)> = sheet.units.iter().map(|unit| (unit.name.as_str(), unit.level.as_str())).collect();

        assert_eq!(seated, [("Cat", ""), ("Tank Cat", "20"), ("Dark Cat", "20+90")]);
        assert_eq!(sheet.units[2].talents, [Talent { name: "Mini-Wave".to_owned(), level: 5, max_level: 0 }, Talent { name: "Survive".to_owned(), level: TOP_LEVEL, max_level: 0 }]);
        assert_eq!(sheet.base.as_ref().and_then(|base| base.cannon.as_ref()).map(|part| part.name.as_str()), Some("Thunderbolt"));
        assert_eq!(sheet.base.unwrap().powerups, ["Rich Cat", "Cat CPU"]);
        assert!(read("{{Lineup|Cat|20}}").unwrap().base.is_none(), "a lineup that names no base part leaves the base alone");
        assert!(read("hello there").is_none());
    }

    // A lineup picture carries its own lineup, so the picture alone can be imported. The data must
    // not stop the file from opening as a picture anywhere else.
    #[test]
    fn a_picture_carries_its_lineup_and_still_opens() {
        let mut plain = Vec::new();

        image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255])).write_to(&mut std::io::Cursor::new(&mut plain), image::ImageFormat::Png).unwrap();

        let text = "Name: Floor 3\nCat: ネコ [000-1]";
        let carried = embed(&plain, text).unwrap();

        assert_eq!(embedded(&carried).as_deref(), Some(text));
        assert_eq!(text_of(&carried).as_deref(), Some(text));
        assert_eq!(image::load_from_memory(&carried).unwrap().to_rgba8().dimensions(), (3, 2));
        assert_eq!(text_of(&plain), None, "a picture with no lineup in it is not a lineup");
        assert_eq!(text_of(b"Cat: Cat [000-1]").as_deref(), Some("Cat: Cat [000-1]"));
        assert!(embed(b"not a picture", text).is_none());
    }
}
