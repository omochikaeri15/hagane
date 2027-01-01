use crate::store::update::Line;

use super::{Page, crown_flag, form_flag, form_value, is_flag, level_of, lower, magnification_of, spelled};
use super::stats::MAX;

const UPDATE_HINT: &str = "`update` takes `cats` (`c`), `forms` (`f`), `talents` (`t`), `enemies` (`e`), `story` (`s`), or `all` (`a`)";
const FORM_HINT: &str = "`--form` (`-f`) takes 1-4, n e t u, f c s u, or Normal, Evolved, True, Ultra";
const LEVEL_HINT: &str = "`--level` (`-l`) takes a level like `50` or `50+70`, or `max`";
const PAGE_HINT: &str = "`--page` (`-p`) takes `abilities` (`a`), `graph` (`g`), `talents` (`t`), or `details` (`d`)";
const ENEMY_PAGE_HINT: &str = "`--page` (`-p`) takes `abilities` (`a`), `graph` (`g`), or `description` (`d`)";
const TALENTS_HINT: &str = "`--talents` (`-t`) takes `all` (`a`), `standard` (`s`), `ultra` (`u`), or `none` (`n`)";
const MAGNIFICATION_HINT: &str = "`--magnification` (`-m`) takes a percentage like `400`, `400%`, or `400%/200%`, or `max`";
const CROWN_HINT: &str = "`--crown` (`-c`) takes 1 to 4, or nothing for the highest new crown";
const REGION_HINT: &str = "`--region` (`-r`) takes `jp` (`ja`, `japan`) or `global` (`gl`, `en`, `kr`, `tw`)";
const ALL_HINT: &str = "`all` only takes `--region` (`-r`)";
const MOST_CROWNS: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    Cats,
    Forms,
    Talents,
    Enemies,
    Story,
}

impl Section {
    pub(crate) const ALL: [Section; 5] = [Section::Cats, Section::Forms, Section::Talents, Section::Enemies, Section::Story];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Section::Cats => "Cats",
            Section::Forms => "Forms",
            Section::Talents => "Talents",
            Section::Enemies => "Enemies",
            Section::Story => "Story",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Section::Cats => "cats",
            Section::Forms => "forms",
            Section::Talents => "talents",
            Section::Enemies => "enemies",
            Section::Story => "story",
        }
    }

    fn takes(self, flag: Flag) -> bool {
        flag == Flag::Region
            || match self {
                Section::Cats => matches!(flag, Flag::Form | Flag::Level | Flag::Page),
                Section::Forms => matches!(flag, Flag::Talents | Flag::Level | Flag::Page),
                Section::Talents => matches!(flag, Flag::Level | Flag::Page),
                Section::Enemies => matches!(flag, Flag::Magnification | Flag::Page),
                Section::Story => flag == Flag::Crown,
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flag {
    Form,
    Level,
    Page,
    Talents,
    Magnification,
    Crown,
    Region,
}

impl Flag {
    fn read(token: &str) -> Option<Self> {
        match lower(token).as_str() {
            "--page" | "-p" => Some(Flag::Page),
            "--level" | "-l" => Some(Flag::Level),
            "--talents" | "-t" => Some(Flag::Talents),
            "--magnification" | "-m" => Some(Flag::Magnification),
            "--region" | "-r" => Some(Flag::Region),
            _ if form_flag(token) => Some(Flag::Form),
            _ if crown_flag(token) => Some(Flag::Crown),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Crown {
    Newest,
    Set(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Strength {
    Pair(i32, i32),
    Peak,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gift {
    All,
    Standard,
    Ultra,
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tuning {
    pub(crate) form: Option<usize>,
    pub(crate) level: Option<String>,
    pub(crate) page: Option<Page>,
    pub(crate) talents: Option<Gift>,
    pub(crate) magnification: Option<Strength>,
    pub(crate) crown: Option<Crown>,
    pub(crate) region: Option<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Update {
    One(Section, Tuning),
    Every(Option<Line>),
}

fn section_of(token: &str) -> Option<Option<Section>> {
    match lower(token).as_str() {
        "cats" | "cat" | "c" => Some(Some(Section::Cats)),
        "forms" | "form" | "f" => Some(Some(Section::Forms)),
        "talents" | "talent" | "t" => Some(Some(Section::Talents)),
        "enemies" | "enemy" | "e" => Some(Some(Section::Enemies)),
        "story" | "stories" | "s" => Some(Some(Section::Story)),
        "all" | "a" => Some(None),
        _ => None,
    }
}

fn page_of(token: &str, enemies: bool) -> Option<Page> {
    match lower(token).as_str() {
        "abilities" | "ability" | "stats" | "stat" | "a" | "s" => Some(Page::Stats),
        "graph" | "g" => Some(Page::Graph),
        "talents" | "talent" | "t" if !enemies => Some(Page::Talents),
        "details" | "detail" | "description" | "d" => Some(Page::Details),
        _ => None,
    }
}

fn line_of(token: &str) -> Option<Line> {
    match lower(token).as_str() {
        "jp" | "ja" | "japan" | "japanese" => Some(Line::Japan),
        "global" | "gl" | "en" | "kr" | "ko" | "tw" => Some(Line::Global),
        _ => None,
    }
}

fn gift_of(token: &str) -> Option<Gift> {
    match lower(token).as_str() {
        "all" | "a" => Some(Gift::All),
        "standard" | "s" => Some(Gift::Standard),
        "ultra" | "u" => Some(Gift::Ultra),
        "none" | "n" => Some(Gift::None),
        _ => None,
    }
}

fn strength_of(token: &str) -> Option<Strength> {
    if token.eq_ignore_ascii_case(MAX) {
        return Some(Strength::Peak);
    }

    magnification_of(token).map(|(hitpoints, attack)| Strength::Pair(hitpoints, attack))
}

pub(crate) fn update(text: &str) -> Result<Update, String> {
    let text = spelled(text);
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let Some(section) = tokens.first().and_then(|token| section_of(token)) else {
        return Err(UPDATE_HINT.to_owned());
    };
    let mut tuning = Tuning::default();
    let mut at = 1;

    while let Some(token) = tokens.get(at) {
        at += 1;

        let flag = Flag::read(token).ok_or_else(|| format!("I don't understand `{token}`"))?;

        match section {
            Some(section) if !section.takes(flag) => return Err(format!("`{token}` doesn't go with `{}`", section.word())),
            None if flag != Flag::Region => return Err(ALL_HINT.to_owned()),
            _ => {}
        }

        let value = tokens.get(at).filter(|next| !is_flag(next));

        match flag {
            Flag::Form => tuning.form = Some(value.and_then(|next| form_value(next)).ok_or(FORM_HINT)?),
            Flag::Level => tuning.level = Some(value.and_then(|next| level_of(next)).ok_or(LEVEL_HINT)?),
            Flag::Page => {
                let enemies = section == Some(Section::Enemies);

                tuning.page = Some(value.and_then(|next| page_of(next, enemies)).ok_or(if enemies { ENEMY_PAGE_HINT } else { PAGE_HINT })?);
            }
            Flag::Region => tuning.region = Some(value.and_then(|next| line_of(next)).ok_or(REGION_HINT)?),
            Flag::Talents => tuning.talents = Some(value.and_then(|next| gift_of(next)).ok_or(TALENTS_HINT)?),
            Flag::Magnification => tuning.magnification = Some(value.and_then(|next| strength_of(next)).ok_or(MAGNIFICATION_HINT)?),
            Flag::Crown => {
                tuning.crown = Some(match value {
                    Some(next) => Crown::Set(next.parse::<u8>().ok().filter(|crown| (1..=MOST_CROWNS).contains(crown)).ok_or(CROWN_HINT)?),
                    None => Crown::Newest,
                });
            }
        }

        at += usize::from(value.is_some());
    }

    Ok(section.map_or(Update::Every(tuning.region), |section| Update::One(section, tuning)))
}
