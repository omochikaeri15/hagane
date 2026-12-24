use poise::{CreateReply, serenity_prelude as serenity};

use crate::library::Library;
use crate::people::prefs::Prefs;
use crate::prose::{self, Prose};
use crate::request::alias::{self, Aliases};
use crate::request::fuzzy;
use crate::request::lookup::{self, Landing};

use super::{Context, Data, Error, open};
use super::lists::{Choice, SEARCH_SHOWN, clipped};
use super::prefix::prefix_of;
use super::presses::{field_of, typed};
use super::search::told;
use super::settings::{settings_page, settings_view};
use super::widgets::{JUMP, page, page_box, pager, turns};

pub(super) const SET_ALIAS: &str = "set|alias";
pub(super) const ALIAS_JUMP: &str = "set|aliasjump|";
const ALIAS_LINES: usize = 24;
const ALIAS_HINT: &str = "Dasli";
const TARGET_HINT: &str = "Kasli the Bane";

fn alias_list(library: Option<&Library>, prefs: &Prefs) -> Vec<Choice> {
    prefs.aliases.rows().into_iter().map(|row| (clipped(row.name), row.key, clipped(&told(library, prefs, row.target)))).collect()
}

fn alias_pages(act: &str, held: usize) -> usize {
    held.div_ceil(if act == "list" { ALIAS_LINES } else { SEARCH_SHOWN }).max(1)
}

fn alias_shown(owner: u64, list: &[Choice], shown: usize, prose: Prose) -> (serenity::CreateEmbed, Vec<serenity::CreateActionRow>) {
    let pages = alias_pages("list", list.len());
    let shown = shown.min(pages - 1);
    let lines: Vec<String> = list.iter().skip(shown * ALIAS_LINES).take(ALIAS_LINES).map(|(name, _, goes)| format!("`{name}` → {goes}")).collect();
    let text = if lines.is_empty() { prose::ALIAS_NONE.said(prose).to_owned() } else { lines.join("\n") };
    let rows = if pages > 1 { vec![pager(shown, pages, |slot| format!("set|{owner}|alias|list|{slot}"))] } else { Vec::new() };

    (page(prose::ALIAS_TITLE.said(prose), &text), rows)
}

fn alias_removal(owner: u64, aliases: &Aliases, list: &[Choice], shown: usize, note: Option<String>, prose: Prose) -> (String, Vec<serenity::CreateActionRow>) {
    let pages = alias_pages("turn", list.len());
    let shown = shown.min(pages - 1);
    let options: Vec<serenity::CreateSelectMenuOption> = list.iter().skip(shown * SEARCH_SHOWN).take(SEARCH_SHOWN).map(|(name, key, goes)| serenity::CreateSelectMenuOption::new(name, key).description(goes)).collect();
    let menu = (!options.is_empty()).then(|| serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(format!("set|{owner}|alias|pick|{shown}"), serenity::CreateSelectMenuKind::String { options }).placeholder("Pick one to remove")));
    let bulk = |act: &str, label: &str, done: bool| serenity::CreateButton::new(format!("set|{owner}|alias|{act}")).label(label).style(serenity::ButtonStyle::Danger).disabled(done);
    let buttons = turns(shown, pages, |slot| format!("set|{owner}|alias|turn|{slot}")).into_iter().chain([bulk("clear", "Remove All", aliases.cleared()), bulk("reset", "Set to Default", aliases.untouched())]).collect();
    let text = note.unwrap_or_else(|| if list.is_empty() { &prose::ALIAS_NONE } else { &prose::ALIAS_REMOVE_PROMPT }.said(prose).to_owned());

    (text, menu.into_iter().chain([serenity::CreateActionRow::Buttons(buttons)]).collect())
}

fn alias_confirm(owner: u64, act: &str, prose: Prose) -> (String, Vec<serenity::CreateActionRow>) {
    let line = if act == "clear" { &prose::ALIAS_CLEAR_ASK } else { &prose::ALIAS_RESET_ASK };
    let buttons = vec![
        serenity::CreateButton::new(format!("set|{owner}|alias|sure|{act}")).label("Confirm").style(serenity::ButtonStyle::Danger),
        serenity::CreateButton::new(format!("set|{owner}|alias|back")).label("Cancel").style(serenity::ButtonStyle::Secondary),
    ];

    (line.said(prose).to_owned(), vec![serenity::CreateActionRow::Buttons(buttons)])
}

pub(super) async fn on_alias(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, owner: u64, act: &str, slot: &str) -> Result<(), Error> {
    let prose = data.book.prose(owner);

    if act == "add" {
        let field = |label: &str, id: &str, hint: &str, limit: u16| serenity::CreateActionRow::InputText(serenity::CreateInputText::new(serenity::InputTextStyle::Short, label, id).placeholder(hint).max_length(limit).required(true));
        let modal = serenity::CreateModal::new(SET_ALIAS, "Add an alias").components(vec![field("Alias", "alias", ALIAS_HINT, alias::NAME_LIMIT), field("Goes to", "target", TARGET_HINT, alias::TARGET_LIMIT)]);

        press.create_response(ctx, serenity::CreateInteractionResponse::Modal(modal)).await?;
        return Ok(());
    }

    if let Some(shown) = slot.strip_prefix(JUMP).and_then(|shown| shown.parse::<usize>().ok()) {
        press.create_response(ctx, page_box(format!("{ALIAS_JUMP}{act}|{shown}"), shown, alias_pages(act, data.book.aliases(owner).count()))).await?;
        return Ok(());
    }

    if matches!(act, "clear" | "reset") {
        let (text, rows) = alias_confirm(owner, act, prose);

        press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(serenity::CreateInteractionResponseMessage::new().content(text).components(rows))).await?;
        return Ok(());
    }

    let opening = matches!(act, "show" | "remove");
    let first = if opening { serenity::CreateInteractionResponse::Defer(serenity::CreateInteractionResponseMessage::new().ephemeral(true)) } else { serenity::CreateInteractionResponse::Acknowledge };

    press.create_response(ctx, first).await?;

    let mut note = None;
    let prefs = match (act, slot) {
        ("pick", _) => {
            let serenity::ComponentInteractionDataKind::StringSelect { values } = &press.data.kind else { return Ok(()) };
            let Some(key) = values.first() else { return Ok(()) };
            let mut removed = None;
            let prefs = data.book.update(owner, |prefs| removed = prefs.aliases.remove(key));

            note = Some(removed.map_or_else(|| prose::ALIAS_GONE.said(prose).to_owned(), |name| prose::ALIAS_REMOVED.filled(prose, &[("alias", &name)])));
            prefs
        }
        ("sure", "clear") => {
            note = Some(prose::ALIAS_CLEARED.said(prose).to_owned());
            data.book.update(owner, |prefs| prefs.aliases.clear())
        }
        ("sure", "reset") => {
            note = Some(prose::ALIAS_RESET.said(prose).to_owned());
            data.book.update(owner, |prefs| prefs.aliases.reset())
        }
        _ => data.book.get(owner),
    };
    let held = open(data, &prefs.language).await?;
    let list = alias_list(held.as_ref().map(|(_, library)| library.as_ref()), &prefs);
    let shown = slot.parse::<usize>().unwrap_or(0);
    let edit = match act {
        "show" | "list" => {
            let (embed, rows) = alias_shown(owner, &list, shown, prose);

            serenity::EditInteractionResponse::new().embed(embed).components(rows)
        }
        "remove" | "turn" | "pick" | "sure" | "back" => {
            let (text, rows) = alias_removal(owner, &prefs.aliases, &list, shown, note, prose);

            serenity::EditInteractionResponse::new().content(text).components(rows)
        }
        _ => return Ok(()),
    };

    press.edit_response(ctx, edit).await?;
    Ok(())
}

async fn add(data: &Data, owner: u64, name: &str, target: &str) -> Result<Result<(Prefs, String), String>, Error> {
    let prefs = data.book.get(owner);
    let prose = prefs.prose;

    if name.chars().count() > usize::from(alias::NAME_LIMIT) || target.chars().count() > usize::from(alias::TARGET_LIMIT) {
        return Ok(Err(prose::ALIAS_LONG.filled(prose, &[("limit", &alias::NAME_LIMIT.to_string()), ("reach", &alias::TARGET_LIMIT.to_string())])));
    }

    if let Err(line) = alias::readable(name) {
        return Ok(Err(line.filled(prose, &[("alias", name)])));
    }

    if prefs.aliases.full(name) {
        return Ok(Err(prose::ALIAS_FULL.filled(prose, &[("limit", &alias::HELD.to_string())])));
    }

    let landing = {
        let Some((_guard, library)) = open(data, &prefs.language).await? else {
            return Ok(Err(prose::WARMING.said(prose).to_owned()));
        };

        lookup::landing(&library, &prefs, target)
    };
    let told = match landing {
        Landing::Unread(reason) => return Ok(Err(prose::ALIAS_UNREAD.filled(prose, &[("target", target), ("alias", name), ("reason", &reason)]))),
        Landing::Nowhere => return Ok(Err(prose::ALIAS_NOWHERE.filled(prose, &[("target", target), ("alias", name)]))),
        Landing::One(unit) => prose::ALIAS_ADDED.filled(prose, &[("alias", name), ("unit", &unit)]),
        Landing::Several => prose::ALIAS_ADDED_LIST.filled(prose, &[("alias", name), ("target", target)]),
    };
    let prefs = data.book.update(owner, |prefs| prefs.aliases.add(name, target));
    let word = name.split_whitespace().next().map(str::to_lowercase).filter(|word| data.commands.iter().any(|command| command == word));
    let shadowed = word.map(|word| prose::ALIAS_SHADOWED.filled(prose, &[("prefix", &prefs.shown_prefix()), ("word", &word), ("alias", name)]));

    Ok(Ok((prefs, std::iter::once(told).chain(shadowed).collect::<Vec<_>>().join("\n"))))
}

pub(super) async fn on_alias_add(ctx: &serenity::Context, form: &serenity::ModalInteraction, data: &Data) -> Result<(), Error> {
    let owner = form.user.id.get();
    let (name, target) = (field_of(form, "alias"), field_of(form, "target"));
    let whisper = |text: String| serenity::CreateInteractionResponseFollowup::new().content(text).ephemeral(true);

    form.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    match add(data, owner, &name, &target).await? {
        Ok((prefs, told)) => {
            let (embed, rows) = settings_view(owner, &prefs, settings_page("alias"));

            form.edit_response(ctx, serenity::EditInteractionResponse::new().embed(embed).components(rows)).await?;
            form.create_followup(ctx, whisper(told)).await?;
        }
        Err(reason) => {
            form.create_followup(ctx, whisper(reason)).await?;
        }
    }

    Ok(())
}

fn paired(typed: &str) -> Option<(&str, &str)> {
    typed.split_once('=').map(|(name, target)| (name.trim(), target.trim())).filter(|(name, target)| !name.is_empty() && !target.is_empty())
}

pub(super) async fn alias_asked(ctx: Context<'_>, request: &str) -> Result<Result<CreateReply, String>, Error> {
    let (data, owner) = (ctx.data(), ctx.author().id.get());
    let prefs = data.book.get(owner);
    let prose = prefs.prose;
    let (act, rest) = request.split_once(char::is_whitespace).map_or((request, ""), |(act, rest)| (act, rest.trim()));
    let usage = || prose::ALIAS_USAGE.filled(prose, &[("prefix", &prefix_of(data, owner))]);
    let text = |told: String| CreateReply::default().content(told);

    Ok(match (act.to_lowercase().as_str(), rest) {
        ("add", pair) => match paired(pair) {
            Some((name, target)) => add(data, owner, name, target).await?.map(|(_, told)| text(told)),
            None => Err(usage()),
        },
        ("remove", "") | ("show" | "list" | "", _) => {
            let held = open(data, &prefs.language).await?;
            let list = alias_list(held.as_ref().map(|(_, library)| library.as_ref()), &prefs);

            if act.eq_ignore_ascii_case("remove") {
                let (prompt, rows) = alias_removal(owner, &prefs.aliases, &list, 0, None, prose);

                Ok(text(prompt).components(rows))
            } else {
                let (embed, rows) = alias_shown(owner, &list, 0, prose);

                Ok(CreateReply::default().embed(embed).components(rows))
            }
        }
        ("remove", name) => {
            let mut removed = None;

            data.book.update(owner, |prefs| removed = prefs.aliases.remove(&fuzzy::normalized(name)));
            removed.map(|name| text(prose::ALIAS_REMOVED.filled(prose, &[("alias", &name)]))).ok_or_else(|| prose::ALIAS_UNHELD.filled(prose, &[("alias", name)]))
        }
        _ => Err(usage()),
    })
}

pub(super) async fn on_alias_jump(ctx: &serenity::Context, form: &serenity::ModalInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let owner = form.user.id.get();
    let Some((act, shown)) = rest.split_once('|') else { return Ok(()) };
    let prefs = data.book.get(owner);

    form.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    let held = open(data, &prefs.language).await?;
    let list = alias_list(held.as_ref().map(|(_, library)| library.as_ref()), &prefs);
    let asked = typed(form).trim().parse::<usize>().ok().map_or_else(|| shown.parse().unwrap_or(0), |page| page.clamp(1, alias_pages(act, list.len())) - 1);
    let edit = match act {
        "list" => {
            let (embed, rows) = alias_shown(owner, &list, asked, prefs.prose);

            serenity::EditInteractionResponse::new().embed(embed).components(rows)
        }
        "turn" => {
            let (text, rows) = alias_removal(owner, &prefs.aliases, &list, asked, None, prefs.prose);

            serenity::EditInteractionResponse::new().content(text).components(rows)
        }
        _ => return Ok(()),
    };

    form.edit_response(ctx, edit).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::discord::lists::VALUE_LIMIT;

    use super::*;

    // In chat an alias and what it goes to sit on either side of an equals sign, and both have to be there.
    #[test]
    fn a_typed_alias_is_split_at_the_equals_sign() {
        assert_eq!(paired("Dasli = Kasli the Bane"), Some(("Dasli", "Kasli the Bane")));
        assert_eq!(paired("dark kasli=543 -l 50"), Some(("dark kasli", "543 -l 50")));
        assert_eq!(paired("Dasli Kasli the Bane"), None);
        assert_eq!(paired("Dasli ="), None);
        assert_eq!(paired("= Kasli"), None);
    }

    // The remove list keeps Discord's limits at every size, and its two bulk buttons gray out once they have nothing left to do.
    #[test]
    fn the_alias_lists_fit_discord() {
        let mut prefs = Prefs::default();

        for slot in 0..alias::HELD {
            prefs.aliases.add(&format!("{slot} {}", "n".repeat(usize::from(alias::NAME_LIMIT) - 3)), &"t".repeat(usize::from(alias::TARGET_LIMIT)));
        }

        let list = alias_list(None, &prefs);
        let pages = alias_pages("turn", list.len());

        assert_eq!(list.len(), prefs.aliases.count());

        for page in 0..pages {
            let rows = serde_json::to_value(alias_removal(u64::MAX, &prefs.aliases, &list, page, None, Prose::Human).1).unwrap();
            let rows = rows.as_array().unwrap();
            let options = rows[0]["components"][0]["options"].as_array().unwrap();

            assert!(rows.len() == 2 && rows[1]["components"].as_array().unwrap().len() == 5 && (1..=25).contains(&options.len()), "page {page}");
            assert!(options.iter().all(|option| ["label", "value", "description"].iter().all(|part| (1..=100).contains(&option[part].as_str().unwrap().chars().count()))));
            assert!(rows.iter().flat_map(|row| row["components"].as_array().unwrap()).all(|part| part["custom_id"].as_str().unwrap().len() <= VALUE_LIMIT));
        }

        for page in 0..alias_pages("list", list.len()) {
            let embed = serde_json::to_value(alias_shown(u64::MAX, &list, page, Prose::Human).0).unwrap();

            assert!(embed["description"].as_str().unwrap().chars().count() <= 4096);
        }

        let bulk = |aliases: &Aliases| -> Vec<bool> {
            let rows = serde_json::to_value(alias_removal(1, aliases, &alias_list(None, &Prefs { aliases: aliases.clone(), ..Prefs::default() }), 0, None, Prose::Human).1).unwrap();
            let buttons = rows.as_array().unwrap().last().unwrap()["components"].as_array().unwrap().clone();

            buttons[3..].iter().map(|button| button["disabled"].as_bool().unwrap_or(false)).collect()
        };
        let mut aliases = Aliases::default();

        assert_eq!(bulk(&aliases), [false, true], "nothing to set back to yet");
        aliases.clear();
        assert_eq!(bulk(&aliases), [true, false]);
        assert_eq!(serde_json::to_value(alias_removal(1, &aliases, &[], 0, None, Prose::Human).1).unwrap().as_array().unwrap().len(), 1, "an empty list has no menu, only its buttons");
    }
}
