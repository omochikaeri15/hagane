use poise::{CreateReply, serenity_prelude as serenity};
use tracing::debug;

use foundry::domains::settings::lang;

use crate::export::render::Format;
use crate::people::prefs::{self, Block, Buttons, FORMS, Prefs, Search};
use crate::prose::{self, Prose};

use super::{Context, Data, Error, prose_of};
use super::aliases::{alias_asked, on_alias};
use super::prefix::{prefix_of, unasked};
use super::presses::{refuse, typed};
use super::voice::send;
use super::widgets::{PAGE_DIGITS, caption, page, pick};

pub(super) const OPEN_SETTINGS: &str = "set|open";
pub(super) const SET_PREFIX: &str = "set|prefix";
pub(super) const SET_JUMP: &str = "set|jump|";
const SETTINGS: [Setting; 9] = [Setting::Language, Setting::Format, Setting::Form, Setting::Search, Setting::Buttons, Setting::Mode, Setting::Prose, Setting::Prefix, Setting::Alias];
const FORMATS: [Format; 3] = [Format::Avif, Format::WebP, Format::Gif];
const SETTINGS_ROWS: usize = 4;
pub(super) const SETTINGS_PAGES: usize = SETTINGS.len().div_ceil(SETTINGS_ROWS);
pub(super) const BLANK: &str = "-";
const FLAGS: [(&str, &str); 9] = [("en", "🇺🇸"), ("ja", "🇯🇵"), ("tw", "🇹🇼"), ("ko", "🇰🇷"), ("es", "🇪🇸"), ("de", "🇩🇪"), ("fr", "🇫🇷"), ("it", "🇮🇹"), ("th", "🇹🇭")];

fn flag(code: &str) -> &'static str {
    FLAGS.iter().find(|(held, _)| *held == code).map_or("🌐", |(_, flag)| flag)
}

#[derive(Clone, Copy)]
enum Setting {
    Language,
    Format,
    Form,
    Search,
    Buttons,
    Mode,
    Prose,
    Prefix,
    Alias,
}

impl Setting {
    fn key(self) -> &'static str {
        match self {
            Setting::Language => "lang",
            Setting::Format => "fmt",
            Setting::Form => "form",
            Setting::Search => "search",
            Setting::Buttons => "buttons",
            Setting::Mode => "block",
            Setting::Prose => "prose",
            Setting::Prefix => "prefix",
            Setting::Alias => "alias",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Setting::Language => "Language",
            Setting::Format => "Format",
            Setting::Form => "Form",
            Setting::Search => "Search",
            Setting::Buttons => "Buttons",
            Setting::Mode => "Mode",
            Setting::Prose => "Prose",
            Setting::Prefix => "Prefix",
            Setting::Alias => "Aliases",
        }
    }

    fn named(word: &str) -> Option<Setting> {
        SETTINGS.into_iter().find(|setting| word.eq_ignore_ascii_case(setting.label()) || word.eq_ignore_ascii_case(setting.key()))
    }

    fn choices(self) -> Vec<(String, &'static str)> {
        match self {
            Setting::Language => lang::choices().map(|(code, name)| (code.to_owned(), name)).collect(),
            Setting::Format => FORMATS.into_iter().map(|format| (format.extension().to_owned(), format.label())).collect(),
            Setting::Form => FORMS.iter().enumerate().map(|(form, label)| (form.to_string(), *label)).collect(),
            Setting::Search => [Search::Exact, Search::Preferred].into_iter().map(|search| (search.slug().to_owned(), search.label())).collect(),
            Setting::Buttons => Buttons::ALL.into_iter().map(|buttons| (buttons.slug().to_owned(), buttons.label())).collect(),
            Setting::Mode => Block::ALL.into_iter().map(|block| (block.slug().to_owned(), block.label())).collect(),
            Setting::Prose => Prose::ALL.into_iter().map(|prose| (prose.slug().to_owned(), prose.label())).collect(),
            Setting::Prefix | Setting::Alias => Vec::new(),
        }
    }

    fn held(self, prefs: &Prefs) -> String {
        match self {
            Setting::Language => prefs.language.clone(),
            Setting::Format => prefs.format.extension().to_owned(),
            Setting::Form => prefs.form.to_string(),
            Setting::Search => prefs.search.slug().to_owned(),
            Setting::Buttons => prefs.buttons.slug().to_owned(),
            Setting::Mode => prefs.block.slug().to_owned(),
            Setting::Prose => prefs.prose.slug().to_owned(),
            Setting::Prefix | Setting::Alias => String::new(),
        }
    }

    fn chosen(self, typed: &str) -> Option<(String, &'static str)> {
        self.choices().into_iter().find(|(value, label)| typed.eq_ignore_ascii_case(label) || matches!(self, Setting::Language) && typed.eq_ignore_ascii_case(value))
    }

    fn row(self, owner: u64, prefs: &Prefs) -> serenity::CreateActionRow {
        let (key, held) = (self.key(), self.held(prefs));
        let choices: Vec<serenity::CreateButton> = match self {
            Setting::Language => {
                let options = self.choices().into_iter().map(|(code, name)| serenity::CreateSelectMenuOption::new(name, &code).emoji(serenity::ReactionType::Unicode(flag(&code).to_owned())).default_selection(code == held)).collect();

                return serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(format!("set|{owner}|{key}"), serenity::CreateSelectMenuKind::String { options }).placeholder(self.label()));
            }
            Setting::Prefix => vec![pick(prefs.prefix.is_some(), format!("set|{owner}|{key}"), "Change")],
            Setting::Alias => [("add", "Add"), ("show", "Show"), ("remove", "Remove")].into_iter().map(|(act, label)| pick(false, format!("set|{owner}|{key}|{act}"), label)).collect(),
            _ => self.choices().into_iter().map(|(value, label)| pick(value == held, format!("set|{owner}|{key}|{value}"), label)).collect(),
        };

        serenity::CreateActionRow::Buttons(std::iter::once(caption(format!("set|{owner}|caption|{key}"), self.label())).chain(choices).collect())
    }
}

pub(super) fn settings_view(owner: u64, prefs: &Prefs, shown: usize) -> (serenity::CreateEmbed, Vec<serenity::CreateActionRow>) {
    let form = FORMS.get(prefs.form).copied().unwrap_or("True");
    let embed = page(prose::SETTINGS_TITLE.said(prefs.prose), prose::SETTINGS_NOTE.said(prefs.prose))
        .field("Language", format!("{} {}", flag(&prefs.language), prefs::language_name(&prefs.language)), true)
        .field("Format", prefs.format.label(), true)
        .field("Default form", form, true)
        .field("Search", prefs.search.label(), true)
        .field("Buttons", prefs.buttons.label(), true)
        .field("Mode", prefs.block.label(), true)
        .field("Prefix", prefs.prefix(), true)
        .field("Prose", prefs.prose.label(), true)
        .field("Aliases", prefs.aliases.count().to_string(), true);
    let shown = shown.min(SETTINGS_PAGES - 1);
    let mut rows: Vec<serenity::CreateActionRow> = SETTINGS.chunks(SETTINGS_ROWS).nth(shown).unwrap_or_default().iter().map(|setting| setting.row(owner, prefs)).collect();

    for blank in rows.len()..SETTINGS_ROWS {
        rows.push(serenity::CreateActionRow::Buttons(vec![caption(format!("set|{owner}|blank|{blank}"), BLANK)]));
    }

    let turn = |to: Option<usize>, side: &str, label: &str| {
        serenity::CreateButton::new(format!("set|{owner}|page|{}", to.map_or_else(|| side.to_owned(), |to| to.to_string()))).label(label).style(serenity::ButtonStyle::Secondary).disabled(to.is_none())
    };

    rows.push(serenity::CreateActionRow::Buttons(vec![
        turn(shown.checked_sub(1), "first", "◀"),
        serenity::CreateButton::new(format!("set|{owner}|jump|{shown}")).label(format!("{} / {SETTINGS_PAGES}", shown + 1)).style(serenity::ButtonStyle::Secondary),
        turn(Some(shown + 1).filter(|next| *next < SETTINGS_PAGES), "last", "▶"),
    ]));

    (embed, rows)
}

pub(super) fn settings_page(what: &str) -> usize {
    SETTINGS.iter().position(|setting| setting.key() == what).map_or(0, |slot| slot / SETTINGS_ROWS)
}

fn apply(prefs: &mut Prefs, what: &str, value: String) {
    match what {
        "lang" if lang::choices().any(|(code, _)| code == value) => prefs.language = value,
        "fmt" => prefs.format = FORMATS.into_iter().find(|format| format.extension() == value).unwrap_or(prefs.format),
        "form" => prefs.form = value.parse::<usize>().ok().filter(|form| *form < FORMS.len()).unwrap_or(prefs.form),
        "search" => prefs.search = [Search::Exact, Search::Preferred].into_iter().find(|search| search.slug() == value).unwrap_or(prefs.search),
        "buttons" => prefs.buttons = Buttons::ALL.into_iter().find(|buttons| buttons.slug() == value).unwrap_or(prefs.buttons),
        "block" => prefs.block = Block::ALL.into_iter().find(|block| block.slug() == value).unwrap_or(prefs.block),
        "prose" => prefs.prose = Prose::ALL.into_iter().find(|prose| prose.slug() == value).unwrap_or(prefs.prose),
        _ => {}
    }
}

fn listed(choices: &[(String, &str)]) -> String {
    let labels: Vec<&str> = choices.iter().map(|(_, label)| *label).collect();

    match labels.as_slice() {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [first, last] => format!("{first} or {last}"),
        [rest @ .., last] => format!("{}, or {last}", rest.join(", ")),
    }
}

fn prefix_told(data: &Data, owner: u64, prose: Prose, typed: &str) -> Result<String, String> {
    if typed.is_empty() {
        return Ok(prose::PREFIX_SET.filled(prose, &[("prefix", &prefix_of(data, owner))]));
    }

    match prefs::prefix_from(typed) {
        Ok(prefix) => Ok(prose::PREFIX_SET.filled(prose, &[("prefix", &data.book.update(owner, |prefs| prefs.prefix = prefix).shown_prefix())])),
        Err(line) => Err(line.filled(prose, &[("limit", &prefs::PREFIX_LIMIT.to_string())])),
    }
}

fn told(data: &Data, owner: u64, prose: Prose, setting: Setting, typed: &str) -> Result<String, String> {
    let choices = || prose::SETTING_CHOICES.filled(prose, &[("setting", setting.label()), ("choices", &listed(&setting.choices()))]);

    if typed.is_empty() {
        return Ok(choices());
    }

    let (value, label) = setting.chosen(typed).ok_or_else(choices)?;
    let prefs = data.book.update(owner, |prefs| apply(prefs, setting.key(), value));

    Ok(prose::SETTING_SET.filled(prefs.prose, &[("setting", setting.label()), ("value", label)]))
}

pub(super) async fn change(ctx: Context<'_>, request: &str) -> Result<(), Error> {
    let (data, owner, prose) = (ctx.data(), ctx.author().id.get(), prose_of(ctx));
    let (word, value) = request.split_once(char::is_whitespace).map_or((request, ""), |(word, value)| (word, value.trim()));
    let text = |told: String| CreateReply::default().content(told);
    let outcome = match Setting::named(word) {
        Some(Setting::Alias) => alias_asked(ctx, value).await?,
        Some(Setting::Prefix) => prefix_told(data, owner, prose, value).map(text),
        Some(setting) => told(data, owner, prose, setting, value).map(text),
        None => Err(prose::NO_SETTING.filled(prose, &[("word", word), ("prefix", &prefix_of(data, owner))])),
    };
    let reply = match outcome {
        Err(reason) if unasked(ctx.prefix()) => {
            debug!(reason, "Chat that only opened with settings was left alone");
            return Ok(());
        }
        Ok(reply) => reply,
        Err(reason) => text(reason),
    };

    send(ctx, reply.ephemeral(true)).await?;
    Ok(())
}

pub(super) async fn on_prefix(ctx: &serenity::Context, form: &serenity::ModalInteraction, data: &Data) -> Result<(), Error> {
    let owner = form.user.id.get();
    let response = match prefs::prefix_from(&typed(form)) {
        Ok(prefix) => {
            let prefs = data.book.update(owner, |prefs| prefs.prefix = prefix);
            let (embed, rows) = settings_view(owner, &prefs, settings_page("prefix"));

            serenity::CreateInteractionResponse::UpdateMessage(serenity::CreateInteractionResponseMessage::new().embed(embed).components(rows))
        }
        Err(line) => {
            let reason = line.filled(data.book.prose(owner), &[("limit", &prefs::PREFIX_LIMIT.to_string())]);

            serenity::CreateInteractionResponse::Message(serenity::CreateInteractionResponseMessage::new().content(reason).ephemeral(true))
        }
    };

    form.create_response(ctx, response).await?;
    Ok(())
}

pub(super) async fn on_setting(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let mut parts = rest.split('|');
    let Some(owner) = parts.next().and_then(|owner| owner.parse::<u64>().ok()) else { return Ok(()) };

    if press.user.id.get() != owner {
        return refuse(ctx, press, data).await;
    }

    let what = parts.next().unwrap_or_default();

    if what == "prefix" {
        let mut input = serenity::CreateInputText::new(serenity::InputTextStyle::Short, "Prefix (empty goes back to hg!)", "prefix").placeholder(prefs::PREFIX).max_length(prefs::PREFIX_SPAN as u16).required(false);

        if let Some(chosen) = data.book.prefix(owner) {
            input = input.value(chosen);
        }

        let modal = serenity::CreateModal::new(SET_PREFIX, "Prefix").components(vec![serenity::CreateActionRow::InputText(input)]);

        press.create_response(ctx, serenity::CreateInteractionResponse::Modal(modal)).await?;
        return Ok(());
    }

    if what == "alias" {
        return on_alias(ctx, press, data, owner, parts.next().unwrap_or_default(), parts.next().unwrap_or_default()).await;
    }

    if what == "jump" {
        let shown = parts.next().and_then(|page| page.parse::<usize>().ok()).unwrap_or(0);
        let input = serenity::CreateInputText::new(serenity::InputTextStyle::Short, format!("Page (1 to {SETTINGS_PAGES})"), "page").placeholder((shown + 1).to_string()).max_length(PAGE_DIGITS).required(false);
        let modal = serenity::CreateModal::new(format!("{SET_JUMP}{shown}"), "Go to page").components(vec![serenity::CreateActionRow::InputText(input)]);

        press.create_response(ctx, serenity::CreateInteractionResponse::Modal(modal)).await?;
        return Ok(());
    }

    let value = match &press.data.kind {
        serenity::ComponentInteractionDataKind::StringSelect { values } => values.first().cloned().unwrap_or_default(),
        _ => parts.next().unwrap_or_default().to_owned(),
    };
    let page = if what == "page" { value.parse().unwrap_or(0) } else { settings_page(what) };
    let prefs = data.book.update(owner, |prefs| apply(prefs, what, value));
    let (embed, rows) = settings_view(owner, &prefs, page);
    let updated = serenity::CreateInteractionResponseMessage::new().embed(embed).components(rows);

    press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(updated)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every settings page is the same height, and the arrows stop at the ends.
    #[test]
    fn the_help_pages_examples_are_what_chat_reads() {
        for (part, example) in crate::discord::help::examples("settings") {
            let words: Vec<&str> = example.split_whitespace().skip(1).collect();
            let Some((word, value)) = words.split_first() else { continue };
            let setting = Setting::named(word).unwrap_or_else(|| panic!("{example} names no setting"));
            let value = value.join(" ");

            assert!(part == "general" || setting.label().eq_ignore_ascii_case(part), "{example} is on the wrong page");

            match setting {
                Setting::Alias => assert!(value.split_whitespace().next().is_some_and(|act| ["add", "remove", "show"].contains(&act)), "{example}"),
                Setting::Prefix => assert!(value.is_empty() || prefs::prefix_from(&value).is_ok(), "{example}"),
                _ => assert!(value.is_empty() || setting.chosen(&value).is_some(), "{example}"),
            }
        }
    }

    #[test]
    fn settings_pages_keep_their_shape() {
        let rows = |page: usize| serde_json::to_value(settings_view(1, &Prefs::default(), page).1).unwrap();
        let ids = |rows: &serde_json::Value| -> Vec<String> { rows.as_array().unwrap().iter().flat_map(|row| row["components"].as_array().unwrap().iter().map(|part| part["custom_id"].as_str().unwrap().to_owned())).collect() };

        for page in 0..SETTINGS_PAGES {
            let rows = rows(page);
            let held = ids(&rows);
            let turns = rows[SETTINGS_ROWS]["components"].as_array().unwrap();

            assert_eq!(rows.as_array().unwrap().len(), SETTINGS_ROWS + 1, "page {page}");
            assert!(rows.as_array().unwrap().iter().all(|row| (1..=5).contains(&row["components"].as_array().unwrap().len())));
            assert_eq!(held.iter().collect::<std::collections::HashSet<_>>().len(), held.len(), "page {page} repeats an id");
            assert_eq!(turns[0]["disabled"].as_bool().unwrap_or(false), page == 0);
            assert_eq!(turns[1]["label"], format!("{} / {SETTINGS_PAGES}", page + 1));
            assert_eq!(turns[2]["disabled"].as_bool().unwrap_or(false), page == SETTINGS_PAGES - 1);
        }

        assert_eq!(rows(9), rows(SETTINGS_PAGES - 1), "a page past the end is the last one");
    }

    // The list of settings alone decides the pages: four to a page, the gaps padded, and each one found where it was put.
    #[test]
    fn settings_fill_their_pages_in_order() {
        let rows = |page: usize| serde_json::to_value(settings_view(1, &Prefs::default(), page).1).unwrap();

        assert_eq!(SETTINGS_PAGES, SETTINGS.len().div_ceil(SETTINGS_ROWS));

        for (slot, setting) in SETTINGS.iter().enumerate() {
            let row = &rows(slot / SETTINGS_ROWS)[slot % SETTINGS_ROWS]["components"];
            let lead = row[0]["custom_id"].as_str().unwrap();

            assert!(lead.ends_with(setting.key()), "{} is not in slot {slot}", setting.label());
            assert_eq!(settings_page(setting.key()), slot / SETTINGS_ROWS);
        }

        for page in 0..SETTINGS_PAGES {
            let filled = SETTINGS.chunks(SETTINGS_ROWS).nth(page).unwrap().len();
            let rows = rows(page);

            for row in filled..SETTINGS_ROWS {
                assert_eq!(rows[row]["components"][0]["label"], BLANK);
                assert_eq!(rows[row]["components"][0]["disabled"], true);
            }

            for row in 0..filled {
                assert_ne!(rows[row]["components"][0]["label"], BLANK);
            }
        }

        assert_eq!(settings_page("page"), 0, "anything that is not a setting opens the first page");
    }

    // Whatever a button can set, its label typed in chat sets too, and the button for it lights up.
    #[test]
    fn every_choice_can_be_typed() {
        let lit = |setting: Setting, prefs: &Prefs| -> Vec<String> {
            let row = serde_json::to_value(setting.row(1, prefs)).unwrap();

            row["components"].as_array().unwrap().iter().filter(|part| part["style"] == 3).map(|part| part["label"].as_str().unwrap().to_owned()).collect()
        };

        for setting in SETTINGS {
            assert_eq!(Setting::named(&setting.label().to_uppercase()).map(Setting::key), Some(setting.key()));

            for (value, label) in setting.choices() {
                let mut prefs = Prefs::default();

                assert_eq!(setting.chosen(&label.to_lowercase()), Some((value.clone(), label)), "{label}");
                apply(&mut prefs, setting.key(), value.clone());
                assert_eq!(setting.held(&prefs), value, "{label} did not land");

                if !matches!(setting, Setting::Language) {
                    assert_eq!(lit(setting, &prefs), [label], "{label}");
                }
            }
        }

        assert_eq!(Setting::Language.chosen("JA").map(|(code, _)| code), Some("ja".to_owned()));
        assert_eq!(Setting::Form.chosen("1"), None, "a form goes by its name, a number would be off by one for most people");
        assert_eq!(Setting::Format.chosen("png"), None);
        assert_eq!(listed(&Setting::Format.choices()), "AVIF, WebP, or GIF");
    }
}
