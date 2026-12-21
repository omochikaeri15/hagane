use std::fmt;
#[cfg(feature = "disk")]
use std::fs;
#[cfg(feature = "disk")]
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const LINEUP_OPEN: &str = "{{Lineup";
const LINEUP_CLOSE: &str = "}}";
const LEVEL_JOIN: char = '+';
const ENGLISH: &str = "en";
#[cfg(feature = "disk")]
const EXPORTS: &str = "exports";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    #[default]
    Export,
    Copy,
}

impl Action {
    pub const ALL: [Action; 2] = [Action::Export, Action::Copy];

    pub fn label(self) -> &'static str {
        match self {
            Action::Export => "Export",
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

pub fn level(base: u32, plus: u32) -> String {
    if plus > 0 { format!("{base}{LEVEL_JOIN}{plus}") } else { base.to_string() }
}

pub fn yaml(unit: &Unit) -> String {
    let mut lines = vec![format!("Cat: {} [{}]", unit.name, unit.id), format!("Level: {}", unit.level)];

    if !unit.talents.is_empty() {
        lines.push("Talents:".to_owned());
        lines.extend(unit.talents.iter().map(|talent| format!("- {} [{}]", talent.name, talent.level)));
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

pub fn wikitext(units: &[Unit]) -> String {
    let mut lines = vec![LINEUP_OPEN.to_owned()];

    for (slot, unit) in units.iter().enumerate() {
        lines.push(format!("|{}|{}", unit.name, unit.level));

        if !unit.talents.is_empty() {
            lines.push(format!("|talent{} = {}", slot + 1, unit.talents.iter().map(talent_note).collect::<Vec<_>>().join(", ")));
        }
    }

    let notes: Vec<String> = units.iter().filter_map(orb_note).collect();

    match notes.as_slice() {
        [] => {}
        [only] => lines.push(format!("|notes = {only}")),
        several => {
            lines.push("|notes =".to_owned());
            lines.extend(several.iter().map(|note| format!("* {note}")));
        }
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
        let expected = "Cat: Li'l King Dragon Cat [312-3]\nLevel: 50+60\nTalents:\n- Mini-Wave [10]\n- Survive [10]\n- Immune to Surge [1]\n- HP Buff [10]\n- Attack Buff [10]\nOrbs:\n- Attack Up; S; Alien";

        assert_eq!(yaml(&dragon()), expected);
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
