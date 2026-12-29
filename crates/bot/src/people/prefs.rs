use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use tracing::error;

use foundry::common::files::io::json;
use foundry::domains::settings::lang;

use crate::export::render::Format;
use crate::prose::{self, Line, Prose};
use crate::request::alias::Aliases;

const FOLDER: &str = "users";
const HELD: &str = "json";
pub(crate) const ENGLISH: &str = "en";
pub(crate) const PREFIX: &str = "hg!";
pub(crate) const PREFIX_LIMIT: usize = 16;
pub(crate) const PREFIX_SPAN: usize = PREFIX_LIMIT * EMOJI_SPAN;
pub(crate) const SELECTOR: char = '\u{FE0F}';
const EMOJI_SPAN: usize = 57;
const JOINER: char = '\u{200D}';
const KEYCAP: char = '\u{20E3}';
pub(crate) const FORMS: [&str; 4] = ["Normal", "Evolved", "True", "Ultra"];
const TRUE_FORM: usize = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Search {
    Exact,
    #[default]
    Preferred,
}

impl Search {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Search::Exact => "Exact",
            Search::Preferred => "Preferred",
        }
    }

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Search::Exact => "exact",
            Search::Preferred => "preferred",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Buttons {
    #[default]
    Dormant,
    Interactive,
    Off,
}

impl Buttons {
    pub(crate) const ALL: [Buttons; 3] = [Buttons::Dormant, Buttons::Interactive, Buttons::Off];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Buttons::Dormant => "Dormant",
            Buttons::Interactive => "Interactive",
            Buttons::Off => "Off",
        }
    }

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Buttons::Dormant => "dormant",
            Buttons::Interactive => "interactive",
            Buttons::Off => "off",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Block {
    #[default]
    Info,
    Versus,
}

impl Block {
    pub(crate) const ALL: [Block; 2] = [Block::Info, Block::Versus];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Block::Info => "Info",
            Block::Versus => "Versus",
        }
    }

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Block::Info => "info",
            Block::Versus => "versus",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Prefs {
    pub(crate) language: String,
    pub(crate) format: Format,
    pub(crate) form: usize,
    pub(crate) search: Search,
    pub(crate) prefix: Option<String>,
    pub(crate) prose: Prose,
    pub(crate) buttons: Buttons,
    pub(crate) block: Block,
    pub(crate) aliases: Aliases,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { language: ENGLISH.to_owned(), format: Format::Avif, form: TRUE_FORM, search: Search::Preferred, prefix: None, prose: Prose::Human, buttons: Buttons::Dormant, block: Block::Info, aliases: Aliases::default() }
    }
}

impl Prefs {
    pub(crate) fn prefix(&self) -> &str {
        self.prefix.as_deref().unwrap_or(PREFIX)
    }

    pub(crate) fn shown_prefix(&self) -> String {
        shown(self.prefix())
    }

    pub(crate) fn form_from(&self, forms: &[bool; 4]) -> usize {
        form_at_most(self.form, forms)
    }

    pub(crate) fn form_for(&self, named: usize, forms: &[bool; 4]) -> usize {
        match self.search {
            Search::Exact => named,
            Search::Preferred => named.max(self.form_from(forms)),
        }
    }
}

pub(crate) fn form_at_most(asked: usize, forms: &[bool; 4]) -> usize {
    (0..=asked.min(FORMS.len() - 1)).rev().find(|form| forms[*form]).or_else(|| forms.iter().position(|held| *held)).unwrap_or(0)
}

pub(crate) fn prefix_from(typed: &str) -> Result<Option<String>, &'static Line> {
    let typed = typed.trim();

    if typed.is_empty() || typed.eq_ignore_ascii_case(PREFIX) {
        return Ok(None);
    }

    if typed.chars().any(char::is_whitespace) {
        return Err(&prose::PREFIX_SPACED);
    }

    if length(typed) > PREFIX_LIMIT || typed.len() > PREFIX_SPAN {
        return Err(&prose::PREFIX_LONG);
    }

    Ok(Some(typed.to_owned()))
}

pub(crate) struct Emoji<'a> {
    pub(crate) name: &'a str,
    pub(crate) id: &'a str,
    pub(crate) len: usize,
}

fn named(name: &str) -> bool {
    name.len() >= 2 && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

pub(crate) fn emoji(text: &str) -> Option<Emoji<'_>> {
    let body = text.strip_prefix("<a:").or_else(|| text.strip_prefix("<:"))?;
    let (name, rest) = body.split_once(':')?;
    let (id, _) = rest.split_once('>')?;

    (named(name) && !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then_some(Emoji { name, id, len: text.len() - rest.len() + id.len() + 1 })
}

pub(crate) fn shortcode(text: &str) -> Option<&str> {
    let (name, _) = text.strip_prefix(':')?.split_once(':')?;

    named(name).then_some(name)
}

fn length(prefix: &str) -> usize {
    let (mut rest, mut count, mut joined) = (prefix, 0, false);

    while let Some(first) = rest.chars().next() {
        let custom = emoji(rest).map(|held| held.len);
        let silent = custom.is_none() && (joined || matches!(first, JOINER | SELECTOR | KEYCAP | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}'));

        count += usize::from(!silent);
        joined = custom.is_none() && first == JOINER;
        rest = rest.get(custom.unwrap_or(first.len_utf8())..).unwrap_or_default();
    }

    count
}

pub(crate) fn shown(prefix: &str) -> String {
    let (mut rest, mut text) = (prefix, String::with_capacity(prefix.len()));

    while let Some(first) = rest.chars().next() {
        let step = if let Some(held) = emoji(rest) {
            text.extend([":", held.name, ":"]);
            held.len
        } else {
            text.push(first);
            first.len_utf8()
        };

        rest = rest.get(step..).unwrap_or_default();
    }

    text
}

pub(crate) fn language_name(code: &str) -> &'static str {
    lang::choices().find(|(held, _)| *held == code).map_or("English", |(_, name)| name)
}

pub(crate) struct Book {
    folder: PathBuf,
    users: Mutex<HashMap<u64, Prefs>>,
}

fn held(folder: &Path) -> io::Result<HashMap<u64, Prefs>> {
    let mut users = HashMap::new();

    fs::create_dir_all(folder)?;

    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let user = path.file_stem().filter(|_| path.extension().is_some_and(|extension| extension == HELD)).and_then(|stem| stem.to_str()).and_then(|stem| stem.parse::<u64>().ok());
        let Some(user) = user else { continue };

        users.insert(user, json::salvage(Some(path)));
    }

    Ok(users)
}

impl Book {
    pub(crate) fn open() -> Self {
        Self::at(PathBuf::from(FOLDER))
    }

    fn at(folder: PathBuf) -> Self {
        let users = held(&folder).unwrap_or_else(|err| {
            error!("The user settings folder could not be read, starting with none: {}", err);
            HashMap::new()
        });

        Self { folder, users: Mutex::new(users) }
    }

    pub(crate) fn get(&self, user: u64) -> Prefs {
        self.users.lock().unwrap_or_else(PoisonError::into_inner).get(&user).cloned().unwrap_or_default()
    }

    pub(crate) fn prefix(&self, user: u64) -> Option<String> {
        self.users.lock().unwrap_or_else(PoisonError::into_inner).get(&user).and_then(|prefs| prefs.prefix.clone())
    }

    pub(crate) fn prose(&self, user: u64) -> Prose {
        self.users.lock().unwrap_or_else(PoisonError::into_inner).get(&user).map_or(Prose::Human, |prefs| prefs.prose)
    }

    pub(crate) fn aliases(&self, user: u64) -> Aliases {
        self.users.lock().unwrap_or_else(PoisonError::into_inner).get(&user).map_or_else(Aliases::default, |prefs| prefs.aliases.clone())
    }

    fn save(&self, user: u64, prefs: &Prefs) -> io::Result<()> {
        json::persist(Some(self.folder.join(format!("{user}.{HELD}"))), prefs)
    }

    pub(crate) fn update(&self, user: u64, change: impl FnOnce(&mut Prefs)) -> Prefs {
        let mut users = self.users.lock().unwrap_or_else(PoisonError::into_inner);
        let prefs = users.entry(user).or_default();
        let before = prefs.clone();

        change(prefs);

        if *prefs != before
            && let Err(err) = self.save(user, prefs)
        {
            error!(user, "One user's settings could not be saved: {}", err);
        }

        prefs.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Empty or the default itself means "back to hg!", so it is never stored.
    #[test]
    fn an_empty_prefix_is_the_default() {
        assert_eq!(prefix_from(""), Ok(None));
        assert_eq!(prefix_from("  HG! "), Ok(None));
        assert_eq!(prefix_from(" hagane "), Ok(Some("hagane".to_owned())));
        assert_eq!(prefix_from("ha gane"), Err(&prose::PREFIX_SPACED));
        assert_eq!(prefix_from("abcdefghijklmnopq"), Err(&prose::PREFIX_LONG));
        assert_eq!(Prefs::default().prefix(), "hg!");
        assert_eq!(Prefs { prefix: Some("hagane".to_owned()), ..Prefs::default() }.prefix(), "hagane");
    }

    // An emoji is one character of the sixteen however long Discord spells it, and help shows it the way it is typed.
    #[test]
    fn an_emoji_counts_as_one_character() {
        let custom = "<:hi:1234567890123456789>";
        let family = "👨\u{200D}👩\u{200D}👧\u{200D}👦";

        assert_eq!(prefix_from(&custom.repeat(PREFIX_LIMIT)), Ok(Some(custom.repeat(PREFIX_LIMIT))));
        assert_eq!(prefix_from(&custom.repeat(PREFIX_LIMIT + 1)), Err(&prose::PREFIX_LONG));
        assert_eq!(prefix_from(&family.repeat(PREFIX_LIMIT)), Ok(Some(family.repeat(PREFIX_LIMIT))));
        assert_eq!(prefix_from(&"\u{200D}".repeat(PREFIX_SPAN)), Err(&prose::PREFIX_LONG), "what counts for nothing still has an end");
        assert_eq!(prefix_from(":hi:"), Ok(Some(":hi:".to_owned())));
        assert_eq!(shown("<a:hi:1234567890123456789>!"), ":hi:!");
        assert_eq!(shown("<:hi>ねこ"), "<:hi>ねこ");
    }

    // Any field can be missing from a saved file and any unknown one is skipped, so adding or dropping a
    // setting never costs anyone the rest of theirs.
    #[test]
    fn a_file_missing_a_field_still_loads() {
        let mut prefs = Prefs { language: "ja".to_owned(), form: 1, prose: Prose::Tsundere, ..Prefs::default() };

        prefs.aliases.add("Baha", "Bahamut Cat");

        let saved = serde_json::to_value(&prefs).unwrap();
        let fresh = serde_json::to_value(Prefs::default()).unwrap();

        for key in saved.as_object().unwrap().keys() {
            let mut trimmed = saved.clone();

            trimmed.as_object_mut().unwrap().remove(key);

            let loaded = serde_json::to_value(serde_json::from_value::<Prefs>(trimmed).unwrap()).unwrap();

            assert!(saved.as_object().unwrap().keys().all(|held| &loaded[held] == if held == key { &fresh[held] } else { &saved[held] }), "only {key} goes back to its default");
        }

        let mut grown = saved.clone();

        grown["retired"] = serde_json::json!(1);
        grown["aliases"].as_object_mut().unwrap().remove("hidden");
        assert_eq!(serde_json::from_value::<Prefs>(grown).unwrap(), prefs);
    }

    // Each user is a file of their own, so a change rewrites one file and a damaged one costs one user.
    #[test]
    fn each_user_is_saved_alone() {
        let folder = std::env::temp_dir().join(format!("hagane-users-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let book = Book::at(folder.clone());

        book.update(7, |prefs| prefs.form = 1);
        book.update(8, |prefs| prefs.aliases.add("Baha", "Bahamut Cat"));
        book.update(9, |_| {});

        let mut files: Vec<String> = fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();

        files.sort();
        assert_eq!(files, ["7.json", "8.json"], "someone who changed nothing is not written");

        fs::write(folder.join("7.json"), "{ not json").unwrap();

        let reopened = Book::at(folder.clone());

        assert_eq!(reopened.get(7), Prefs::default());
        assert_eq!(reopened.get(8), book.get(8));
        assert_eq!(reopened.aliases(8).count(), book.aliases(9).count() + 1);

        fs::remove_dir_all(&folder).unwrap();
    }

    // A file from another build holds a format this one doesn't know and a key it never heard of. Neither
    // may cost the prefix, and saving something else must leave both on disk.
    #[test]
    fn what_this_build_cannot_read_costs_nothing_else() {
        let folder = std::env::temp_dir().join(format!("hagane-foreign-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("7.json"), r#"{"prefix":"h!","format":"Jxl","prose":"Tsundere","later":{"x":1}}"#).unwrap();

        let book = Book::at(folder.clone());

        assert_eq!(book.prefix(7).as_deref(), Some("h!"));
        assert_eq!(book.prose(7), Prose::Tsundere);

        book.update(7, |prefs| prefs.form = 1);

        let written: serde_json::Value = serde_json::from_slice(&fs::read(folder.join("7.json")).unwrap()).unwrap();

        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(written["prefix"], "h!");
        assert_eq!(written["format"], "Jxl");
        assert_eq!(written["form"], 1);
        assert_eq!(written["later"], serde_json::json!({"x":1}));
    }

    // Someone who types a first form's name wants the unit, so they get their own form of it. Only a higher form's name says more than that.
    #[test]
    fn a_typed_name_moves_up_and_never_down() {
        let all = [true; 4];
        let shown = |prefs: &Prefs, forms: &[bool; 4]| [0, 1, 2, 3].map(|named| prefs.form_for(named, forms));

        assert_eq!(shown(&Prefs::default(), &all), [2, 2, 2, 3]);
        assert_eq!(Prefs::default().form_for(0, &[true, true, false, false]), 1);
        assert_eq!(shown(&Prefs { form: 0, ..Prefs::default() }, &all), [0, 1, 2, 3]);
        assert_eq!(shown(&Prefs { search: Search::Exact, ..Prefs::default() }, &all), [0, 1, 2, 3]);
    }

    // A missing form falls back to the next one down, never up.
    #[test]
    fn a_missing_form_degrades_downward() {
        let prefs = Prefs { form: 3, ..Prefs::default() };

        assert_eq!(prefs.form_from(&[true, true, true, true]), 3);
        assert_eq!(prefs.form_from(&[true, true, true, false]), 2);
        assert_eq!(prefs.form_from(&[true, true, false, false]), 1);
        assert_eq!(Prefs { form: 0, ..Prefs::default() }.form_from(&[false, true, true, false]), 1);
        assert_eq!(form_at_most(3, &[true, true, true, false]), 2, "asking for Ultra where there is none lands on the highest form there is");
        assert_eq!(form_at_most(3, &[true, true, true, true]), 3);
    }
}
