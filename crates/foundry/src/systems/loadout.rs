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
const ENGLISH: &str = "en";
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
            Format::Image => None,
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Talent {
    pub name: String,
    pub level: u8,
    pub max_level: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Orb {
    pub effect: String,
    pub grade: String,
    pub target: Option<String>,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    pub id: String,
    pub name: String,
    pub level: String,
    pub talents: Vec<Talent>,
    pub orbs: Vec<Orb>,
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
        lines.extend(unit.orbs.iter().map(|orb| {
            let parts: Vec<&str> = [orb.effect.as_str(), orb.grade.as_str()].into_iter().chain(orb.target.as_deref()).collect();

            format!("- {}", parts.join("; "))
        }));
    }

    lines.join("\n")
}

fn talent_note(talent: &Talent) -> String {
    if talent.max_level > 1 { format!("{} Lv. {}", talent.name, talent.level) } else { talent.name.clone() }
}

fn orb_note(unit: &Unit) -> Option<String> {
    (!unit.orbs.is_empty()).then(|| format!("{}: {}", unit.name, unit.orbs.iter().map(|orb| orb.title.as_str()).collect::<Vec<_>>().join(", ")))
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
    let safe: String = lineup.name.chars().filter(|glyph| !UNSAFE_NAME.contains(glyph) && !glyph.is_control()).collect();
    let safe = safe.trim();
    let stem = if safe.is_empty() { UNNAMED_LINEUP } else { safe };

    format.extension().map(|extension| format!("{stem}.{extension}"))
}

pub fn file_name(unit: &Unit, format: Format) -> Option<String> {
    let safe: String = unit.level.chars().filter(|glyph| glyph.is_ascii_alphanumeric() || *glyph == LEVEL_JOIN).collect();

    format.extension().map(|extension| format!("{}.Lv{safe}.{extension}", unit.id))
}

#[cfg(feature = "disk")]
pub fn save(body: &str, file_name: &str) -> Result<PathBuf, String> {
    let folder = Path::new(EXPORTS);

    fs::create_dir_all(folder).map_err(|err| err.to_string())?;

    let path = folder.join(file_name);

    fs::write(&path, format!("{body}\n")).map_err(|err| err.to_string())?;

    Ok(path)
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
            orbs: vec![Orb { effect: "Attack Up".to_owned(), grade: "S".to_owned(), target: Some("Alien".to_owned()), title: "Attack Up S: Alien".to_owned() }],
        }
    }

    // The owner's reference, line for line, with the ID moved to the end so a parser reads the
    // line as plain text instead of the start of a list.
    #[test]
    fn yaml_matches_the_reference() {
        let expected = "Cat: Li'l King Dragon Cat [312-3]\nLevel: 50+60\nTalents:\n- Mini-Wave [10]\n- Survive [10]\n- Immune to Surge\n- HP Buff [10]\n- Attack Buff [10]\nOrbs:\n- Attack Up; S; Alien";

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
        let dojo = Unit { orbs: vec![Orb { effect: "Resist Waves".to_owned(), grade: "D".to_owned(), target: None, title: "Resist Waves D".to_owned() }], ..plain.clone() };

        assert_eq!(wikitext(&[dragon()]), expected);
        assert_eq!(wikitext(&[plain]), "{{Lineup\n|Cat|20\n}}");
        assert_eq!(yaml(&dojo), "Cat: Cat [000-1]\nLevel: 20\nOrbs:\n- Resist Waves; D");
        assert!(wikitext(&[dragon(), dojo]).ends_with("|notes =\n* Li'l King Dragon Cat: Attack Up S: Alien\n* Cat: Resist Waves D\n}}"));
    }
}
