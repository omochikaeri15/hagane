use std::borrow::Cow;
use std::collections::HashMap;

use codex::combat::orb::TRAITS;
use codex::combat::{get_ability, Ability, AttributeIndex, DictionaryIndex, Faction, Glossary, Identity, TraitLabels, REGISTRY};
use codex::files::Localizable;

use crate::systems::combat::registry::{get_display_def, AbilityIcon};

const TALENT_KEY: &str = "potential_skill_name";
const BONUS_KEY: &str = "BonusNameLabel";
const BONUS_KINDS: usize = 8;
const UNSHOWN: &str = "???";

#[derive(Debug)]
pub struct NameBook {
    cat: Option<Glossary>,
    enemy: Option<Glossary>,
    traits: Option<TraitLabels>,
    index: Option<DictionaryIndex>,
    attributes: Option<AttributeIndex>,
    talents: HashMap<u8, String>,
    bonuses: Vec<Option<String>>,
    cannons: HashMap<i32, String>,
    icons: Vec<(Identity, AbilityIcon)>,
    silent: bool,
}

impl Default for NameBook {
    fn default() -> Self {
        Self::new(None, None, None, None, None, HashMap::new(), &Localizable::default())
    }
}

impl NameBook {
    pub fn new(cat: Option<Glossary>, enemy: Option<Glossary>, traits: Option<TraitLabels>, index: Option<DictionaryIndex>, attributes: Option<AttributeIndex>, cannons: HashMap<i32, String>, localizable: &Localizable) -> Self {
        let talents = (1..=u8::MAX)
            .filter_map(|id| {
                let name = localizable.lookup(&format!("{TALENT_KEY}{id:02}"))?.trim();

                (!name.is_empty()).then(|| (id, name.to_owned()))
            })
            .collect();
        let bonuses = (0..BONUS_KINDS)
            .map(|index| localizable.lookup(&format!("{BONUS_KEY}{index:03}")).map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned))
            .collect();
        let icons = REGISTRY
            .iter()
            .map(|ability| {
                let listed = ability
                    .dictionary_id
                    .zip(index.as_ref())
                    .and_then(|(row, index)| index.icon(row))
                    .or_else(|| ability.attribute_id.zip(attributes.as_ref()).and_then(|(row, attributes)| attributes.icon(row)));

                (ability.identity, listed.map_or(get_display_def(ability.identity).stock, AbilityIcon::Standard))
            })
            .collect();

        Self { cat, enemy, traits, index, attributes, talents, bonuses, cannons, icons, silent: false }
    }

    pub fn plain(cat: Option<Glossary>, enemy: Option<Glossary>, index: Option<DictionaryIndex>, attributes: Option<AttributeIndex>) -> Self {
        Self { silent: true, ..Self::new(cat, enemy, None, index, attributes, HashMap::new(), &Localizable::default()) }
    }

    pub fn icon(&self, identity: Identity) -> AbilityIcon {
        self.icons.iter().find(|(held, _)| *held == identity).map_or(AbilityIcon::None, |(_, icon)| *icon)
    }

    pub fn shown_by(&self, icon: AbilityIcon) -> Option<Identity> {
        self.icons.iter().find(|(_, held)| *held == icon).map(|(identity, _)| *identity)
    }

    pub fn fallback(&self, icon: AbilityIcon) -> &'static str {
        self.shown_by(icon).map_or(UNSHOWN, |identity| get_display_def(identity).fallback)
    }

    fn cat_line(&self, ability: &Ability) -> Option<u8> {
        self.index
            .as_ref()
            .zip(self.attributes.as_ref())
            .zip(ability.dictionary_id)
            .and_then(|((index, attributes), id)| index.glossary_line(id, attributes))
    }

    fn enemy_line(&self, ability: &Ability) -> Option<u8> {
        ability
            .attribute_id
            .zip(self.attributes.as_ref())
            .and_then(|(row, attributes)| attributes.glossary_line(row))
            .or_else(|| self.cat_line(ability))
    }

    fn line(&self, ability: &Ability, faction: Faction) -> Option<(Option<&Glossary>, u8)> {
        match faction {
            Faction::Cat => self.cat_line(ability).map(|line| (self.cat.as_ref(), line)),
            Faction::Enemy => self.enemy_line(ability).map(|line| (self.enemy.as_ref(), line)),
        }
    }

    fn glossary(&self, identity: Identity, faction: Faction) -> Option<&str> {
        if self.silent {
            return None;
        }

        let ability = get_ability(identity)?;
        let told = |side: Faction| self.line(ability, side).and_then(|(glossary, line)| glossary?.name(line));

        match faction {
            Faction::Cat => told(Faction::Cat).or_else(|| told(Faction::Enemy)),
            Faction::Enemy => told(Faction::Enemy).or_else(|| told(Faction::Cat)),
        }
    }

    pub fn glossary_line(&self, identity: Identity, faction: Faction) -> Option<u8> {
        let (glossary, line) = self.line(get_ability(identity)?, faction)?;
        let blank = glossary.and_then(|glossary| glossary.entry(line)).is_some_and(|entry| entry.name.is_none() && entry.lines.is_empty());

        (!blank).then_some(line)
    }

    pub fn ability(&self, identity: Identity, faction: Faction) -> &str {
        self.glossary(identity, faction).unwrap_or(get_display_def(identity).name)
    }

    pub fn description(&self, identity: Identity, faction: Faction) -> Option<&[String]> {
        if self.silent {
            return None;
        }

        let (glossary, line) = self.line(get_ability(identity)?, faction)?;
        let lines = glossary?.entry(line)?.lines.as_slice();

        (!lines.is_empty()).then_some(lines)
    }

    fn orb_label(&self, identity: Identity) -> Option<&codex::combat::TraitLabel> {
        let row = get_ability(identity)?.orb_trait?;

        self.traits.as_ref()?.entries.get(usize::from(row)).filter(|label| !label.name.is_empty())
    }

    pub fn orb_trait(&self, row: usize) -> Option<&str> {
        self.traits
            .as_ref()
            .and_then(|traits| traits.entries.get(row))
            .map(|label| label.name.as_str())
            .filter(|name| !name.is_empty())
            .or_else(|| TRAITS.get(row).map(|identity| self.trait_label(*identity)))
    }

    pub fn trait_label(&self, identity: Identity) -> &str {
        self.orb_label(identity)
            .map(|label| label.name.as_str())
            .or_else(|| self.glossary(identity, Faction::Enemy))
            .unwrap_or(get_display_def(identity).name)
    }

    pub fn trait_plural(&self, identity: Identity) -> Cow<'_, str> {
        match self.orb_label(identity).filter(|label| !label.plural.is_empty()) {
            Some(label) => Cow::Borrowed(label.plural.as_str()),
            None => Cow::Owned(format!("{} Enemies", self.trait_label(identity))),
        }
    }

    pub fn talent(&self, id: u8) -> Option<&str> {
        self.talents.get(&id).map(String::as_str)
    }

    pub fn bonus(&self, index: usize) -> Option<&str> {
        self.bonuses.get(index)?.as_deref()
    }

    pub fn cannon(&self, part: i32) -> Option<&str> {
        self.cannons.get(&part).map(String::as_str)
    }
}





#[cfg(test)]
mod tests {
    use super::*;

    fn book(cat: &str, enemy: &str) -> NameBook {
        let index = DictionaryIndex::parse("0,0,0,1,163,195,0\n47,60,2,33,219,-1,5\n").unwrap();
        let attributes = AttributeIndex::parse("0,6,77,129,2\n").unwrap();
        let read = |text: &str| Glossary::parse(text, None).ok();

        NameBook::new(read(cat), read(enemy), None, Some(index), Some(attributes), HashMap::new(), &Localizable::default())
    }

    #[test]
    fn icons_come_from_the_tables_before_the_stock_ones() {
        let names = book("Red\n", "Red\n");

        assert_eq!(names.icon(Identity::Weaken), AbilityIcon::Standard(195));
        assert_eq!(names.icon(Identity::TraitRed), AbilityIcon::Standard(219));
        assert_eq!(names.icon(Identity::Slow), AbilityIcon::None, "a table that leaves an ability out leaves it without art");
        assert_eq!(names.icon(Identity::KillAttackUp), get_display_def(Identity::KillAttackUp).stock);
        assert_eq!(names.shown_by(AbilityIcon::Standard(195)), Some(Identity::Weaken));
        assert_eq!(NameBook::default().icon(Identity::Weaken), AbilityIcon::None);
    }

    #[test]
    fn a_line_follows_the_tables_and_hides_when_it_is_blank() {
        let names = book("Red|＠\n【Weaken】|Lowers attack.|＠\n", "Red|＠\n＠\n");

        // one trait row, so the first ability sits on line 2
        assert_eq!(names.glossary_line(Identity::Weaken, Faction::Cat), Some(2));
        assert_eq!(names.ability(Identity::Weaken, Faction::Cat), "Weaken");
        assert_eq!(names.glossary_line(Identity::Weaken, Faction::Enemy), None, "the enemy file keeps that line empty");
        assert_eq!(names.glossary_line(Identity::TraitRed, Faction::Enemy), Some(1));
        assert_eq!(names.glossary_line(Identity::TraitRed, Faction::Cat), Some(49), "a line past the end of the file is still its line");
        assert_eq!(names.glossary_line(Identity::Slow, Faction::Cat), None);
    }

    #[test]
    fn a_plain_book_keeps_the_art_and_drops_the_words() {
        let spoken = book("Red|＠\n【Feeble】|Lowers attack.|＠\n", "Red|＠\n＠\n");
        let plain = NameBook::plain(spoken.cat.clone(), spoken.enemy.clone(), spoken.index.clone(), spoken.attributes.clone());

        assert_eq!(spoken.ability(Identity::Weaken, Faction::Cat), "Feeble");
        assert_eq!(plain.ability(Identity::Weaken, Faction::Cat), get_display_def(Identity::Weaken).name);
        assert_eq!(plain.description(Identity::Weaken, Faction::Cat), None);
        assert_eq!(plain.icon(Identity::Weaken), AbilityIcon::Standard(195));
        assert_eq!(plain.glossary_line(Identity::Weaken, Faction::Cat), Some(2));
        assert_eq!(plain.glossary_line(Identity::Weaken, Faction::Enemy), None);
    }
}
