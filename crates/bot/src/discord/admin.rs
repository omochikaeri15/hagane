use std::ops::RangeInclusive;
use std::sync::Arc;

use poise::{CreateReply, serenity_prelude as serenity};
use tracing::warn;

use crate::people::whitelist::{self, Listed};
use crate::prose::{self, Prose};
use crate::request::fuzzy;

use super::{Context, Data, Error, prose_of};
use super::lists::{SEARCH_SHOWN, clipped};
use super::prefix::prefix_of;
use super::presses::{refuse, typed};
use super::servers::turn_away;
use super::voice::{say, send};
use super::widgets::{JUMP, page, page_box, pager};

pub(super) const ROSTER: &str = "roster|";
pub(super) const ROSTER_JUMP: &str = "rosterjump|";
const LIST: &str = "list";
const PICK: &str = "pick";
const SHOWN: usize = 20;
const ID_DIGITS: RangeInclusive<usize> = 17..=20;

#[derive(Debug, PartialEq, Eq)]
enum Target {
    Nothing,
    Mention(u64),
    Id(u64),
    Name(String),
}

#[derive(Debug, PartialEq, Eq)]
enum Order {
    List,
    Add(Option<Listed>, Target),
    Remove(Option<Listed>, Target),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verb {
    Add,
    Remove,
    List,
}

fn code(listed: Listed) -> &'static str {
    match listed {
        Listed::Server => "s",
        Listed::User => "u",
    }
}

fn noun(listed: Listed) -> &'static str {
    match listed {
        Listed::Server => "server",
        Listed::User => "user",
    }
}

fn verb_of(word: &str) -> Option<Verb> {
    match word {
        "add" | "a" => Some(Verb::Add),
        "remove" | "r" => Some(Verb::Remove),
        "list" | "l" => Some(Verb::List),
        _ => None,
    }
}

fn kind_of(word: &str) -> Option<Listed> {
    match word {
        "server" | "s" => Some(Listed::Server),
        "user" | "u" => Some(Listed::User),
        _ => None,
    }
}

fn bare(word: &str) -> Option<u64> {
    Some(word).filter(|digits| ID_DIGITS.contains(&digits.len())).and_then(|digits| digits.parse::<u64>().ok()).filter(|id| *id != 0)
}

fn target(words: &[&str]) -> Target {
    let Some(first) = words.first() else {
        return Target::Nothing;
    };
    let mentioned = first.strip_prefix("<@").and_then(|rest| rest.strip_suffix('>')).map(|rest| rest.trim_start_matches('!'));

    match (mentioned.and_then(bare), bare(first)) {
        (Some(id), _) => Target::Mention(id),
        (None, Some(id)) => Target::Id(id),
        (None, None) => Target::Name(words.join(" ")),
    }
}

fn order(text: &str) -> Order {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (mut verb, mut kind, mut used) = (None, None, 0);

    for word in words.iter().take(2).map(|word| word.to_lowercase()) {
        match (verb_of(&word), kind_of(&word)) {
            (Some(read), _) if verb.is_none() => verb = Some(read),
            (_, Some(read)) if kind.is_none() => kind = Some(read),
            _ => break,
        }

        used += 1;
    }

    match verb {
        _ if words.is_empty() => Order::List,
        Some(Verb::List) => Order::List,
        Some(Verb::Remove) => Order::Remove(kind, target(&words[used..])),
        Some(Verb::Add) | None => Order::Add(kind, target(&words[used..])),
    }
}

fn called(entries: &[(u64, String)], name: &str) -> Vec<u64> {
    let wanted = fuzzy::normalized(name);

    entries.iter().filter(|(_, held)| !wanted.is_empty() && fuzzy::normalized(held) == wanted).map(|(id, _)| *id).collect()
}

fn shown(listed: Listed, id: u64, name: &str) -> String {
    match (listed, name.is_empty()) {
        (_, true) => format!("`{id}`"),
        (Listed::Server, false) => format!("**{name}**"),
        (Listed::User, false) => format!("**@{name}**"),
    }
}

fn label(listed: Listed, id: u64, name: &str) -> String {
    match (listed, name.is_empty()) {
        (_, true) => format!("`{id}`"),
        (Listed::Server, false) => name.to_owned(),
        (Listed::User, false) => format!("@{name}"),
    }
}

fn option(listed: Listed, id: u64, name: &str) -> String {
    if name.is_empty() { id.to_string() } else { label(listed, id, name) }
}

fn detail(listed: Listed, id: u64, name: &str) -> String {
    match (listed, name.is_empty()) {
        (Listed::Server, true) => "Not joined yet".to_owned(),
        (Listed::User, true) => "Unknown user".to_owned(),
        (_, false) => format!("ID {id}"),
    }
}

fn entries(listed: Listed) -> Vec<(u64, String)> {
    let mut held = whitelist::listed(listed);

    held.sort_by_key(|(id, name)| (name.is_empty(), name.to_lowercase(), *id));
    held
}

async fn named(ctx: Context<'_>, listed: Listed, id: u64) -> String {
    match listed {
        Listed::Server => ctx.cache().guild(serenity::GuildId::new(id)).map(|guild| guild.name.clone()).unwrap_or_default(),
        Listed::User => ctx.http().get_user(serenity::UserId::new(id)).await.map(|user| user.name).unwrap_or_else(|err| {
            warn!(user = id, "A whitelisted user's name could not be looked up: {}", err);
            String::new()
        }),
    }
}

async fn known(ctx: Context<'_>, id: u64) -> Option<(Listed, String)> {
    let joined = ctx.cache().guild(serenity::GuildId::new(id)).map(|guild| guild.name.clone());

    match joined {
        Some(name) => Some((Listed::Server, name)),
        None => ctx.http().get_user(serenity::UserId::new(id)).await.ok().map(|user| (Listed::User, user.name)),
    }
}

async fn removed(ctx: &serenity::Context, listed: Listed, id: u64, prose: Prose) -> String {
    let who = shown(listed, id, &whitelist::name(listed, id).unwrap_or_default());

    match whitelist::remove(listed, id) {
        Err(reason) => prose::ROSTER_BROKEN.filled(prose, &[("reason", &reason)]),
        Ok(false) => prose::ROSTER_LACKED.filled(prose, &[("who", &who)]),
        Ok(true) if listed == Listed::Server && turn_away(ctx, serenity::GuildId::new(id)).await => prose::ROSTER_LEFT.filled(prose, &[("who", &who)]),
        Ok(true) => prose::ROSTER_REMOVED.filled(prose, &[("who", &who)]),
    }
}

fn kinds(listed: Option<Listed>) -> Vec<Listed> {
    listed.map_or_else(|| vec![Listed::Server, Listed::User], |listed| vec![listed])
}

async fn adding(ctx: Context<'_>, listed: Option<Listed>, target: Target, prose: Prose, prefix: &str) -> String {
    let usage = |reason: String| prose::ROSTER_USAGE.filled(prose, &[("reason", &reason), ("prefix", prefix)]);
    let (listed, id, name) = match (listed, target) {
        (_, Target::Mention(id)) => (Listed::User, id, named(ctx, Listed::User, id).await),
        (Some(listed), Target::Id(id)) => (listed, id, named(ctx, listed, id).await),
        (None, Target::Id(id)) => match known(ctx, id).await {
            Some((listed, name)) => (listed, id, name),
            None => return prose::ROSTER_UNKNOWN.filled(prose, &[("id", &id.to_string())]),
        },
        (_, Target::Name(typed)) => return usage(format!("`{typed}` isn't an ID or a mention")),
        (_, Target::Nothing) => return usage("Give an ID or a mention".to_owned()),
    };

    match whitelist::add(listed, id, &name) {
        Err(reason) => prose::ROSTER_BROKEN.filled(prose, &[("reason", &reason)]),
        Ok(added) => if added { &prose::ROSTER_ADDED } else { &prose::ROSTER_HAD }.filled(prose, &[("who", &shown(listed, id, &name))]),
    }
}

async fn removing(ctx: Context<'_>, listed: Option<Listed>, target: Target, prose: Prose, prefix: &str) -> String {
    let (found, missing): (Vec<(Listed, u64)>, String) = match target {
        Target::Mention(id) => (vec![(Listed::User, id)], String::new()),
        Target::Id(id) => {
            let held: Vec<(Listed, u64)> = kinds(listed).into_iter().filter(|kind| whitelist::holds(*kind, id)).map(|kind| (kind, id)).collect();

            (if held.is_empty() { vec![(listed.unwrap_or(Listed::Server), id)] } else { held }, String::new())
        }
        Target::Name(name) => (kinds(listed).into_iter().flat_map(|kind| called(&entries(kind), &name).into_iter().map(move |id| (kind, id))).collect(), name),
        Target::Nothing => return prose::ROSTER_USAGE.filled(prose, &[("reason", "Say `server` or `user`, or who to remove"), ("prefix", prefix)]),
    };

    match found.as_slice() {
        [] => prose::ROSTER_UNNAMED.filled(prose, &[("name", &missing), ("prefix", prefix)]),
        [(listed, id)] => removed(ctx.serenity_context(), *listed, *id, prose).await,
        many => prose::ROSTER_TWINS.filled(prose, &[("name", &missing), ("ids", &many.iter().map(|(_, id)| format!("`{id}`")).collect::<Vec<String>>().join(", "))]),
    }
}

pub(super) async fn manage(ctx: Context<'_>, text: &str) -> Result<(), Error> {
    let (owner, prose) = (ctx.author().id.get(), prose_of(ctx));
    let prefix = prefix_of(ctx.data(), owner);

    if !whitelist::admin(owner) {
        say(ctx, prose::NOT_ADMIN.said(prose)).await?;
        return Ok(());
    }

    let said = match order(text) {
        Order::List => {
            let (embed, rows) = roster_view(owner, 0);

            send(ctx, CreateReply::default().embed(embed).components(rows)).await?;
            return Ok(());
        }
        Order::Remove(Some(listed), Target::Nothing) => {
            let (text, rows) = removal(owner, listed, 0, None, prose);

            send(ctx, CreateReply::default().content(text).components(rows)).await?;
            return Ok(());
        }
        Order::Add(listed, target) => adding(ctx, listed, target, prose, &prefix).await,
        Order::Remove(listed, target) => removing(ctx, listed, target, prose, &prefix).await,
    };

    say(ctx, said).await?;
    Ok(())
}

fn roster_lines() -> Vec<String> {
    let (servers, users) = (entries(Listed::Server), entries(Listed::User));
    let mut lines = vec![format!("**Servers** ({})", servers.len())];

    lines.extend(servers.iter().map(|(id, name)| label(Listed::Server, *id, name)));
    lines.push(String::new());
    lines.push(format!("**Users** ({})", users.len()));
    lines.extend(users.iter().map(|(id, name)| label(Listed::User, *id, name)));
    lines
}

fn list_pages() -> usize {
    roster_lines().len().div_ceil(SHOWN).max(1)
}

fn roster_view(owner: u64, shown: usize) -> (serenity::CreateEmbed, Vec<serenity::CreateActionRow>) {
    let lines = roster_lines();
    let pages = lines.len().div_ceil(SHOWN).max(1);
    let shown = shown.min(pages - 1);
    let text = lines.iter().skip(shown * SHOWN).take(SHOWN).skip_while(|line| line.is_empty()).map(String::as_str).collect::<Vec<&str>>().join("\n");
    let rows = if pages > 1 { vec![pager(shown, pages, |slot| format!("{ROSTER}{owner}|{LIST}|{slot}"))] } else { Vec::new() };

    (page("Whitelist", &text), rows)
}

fn pick_pages(listed: Listed) -> usize {
    whitelist::listed(listed).len().div_ceil(SEARCH_SHOWN).max(1)
}

fn removal(owner: u64, listed: Listed, shown: usize, note: Option<String>, prose: Prose) -> (String, Vec<serenity::CreateActionRow>) {
    let held = entries(listed);
    let pages = held.len().div_ceil(SEARCH_SHOWN).max(1);
    let shown = shown.min(pages - 1);
    let act = code(listed);
    let options: Vec<serenity::CreateSelectMenuOption> = held.iter().skip(shown * SEARCH_SHOWN).take(SEARCH_SHOWN).map(|(id, name)| serenity::CreateSelectMenuOption::new(clipped(&option(listed, *id, name)), id.to_string()).description(detail(listed, *id, name))).collect();
    let menu = (!options.is_empty()).then(|| serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(format!("{ROSTER}{owner}|{act}|{PICK}{shown}"), serenity::CreateSelectMenuKind::String { options }).placeholder("Pick one to remove")));
    let turns = (pages > 1).then(|| pager(shown, pages, |slot| format!("{ROSTER}{owner}|{act}|{slot}")));
    let line = if held.is_empty() { &prose::ROSTER_EMPTY } else { &prose::ROSTER_PICK };

    (note.unwrap_or_else(|| line.filled(prose, &[("what", noun(listed))])), menu.into_iter().chain(turns).collect())
}

fn listed_of(act: &str) -> Option<Listed> {
    [Listed::Server, Listed::User].into_iter().find(|listed| code(*listed) == act)
}

pub(super) async fn on_roster(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let mut parts = rest.splitn(3, '|');
    let (Some(owner), Some(act), Some(slot)) = (parts.next().and_then(|owner| owner.parse::<u64>().ok()), parts.next(), parts.next()) else { return Ok(()) };

    if press.user.id.get() != owner || !whitelist::admin(owner) {
        return refuse(ctx, press, data).await;
    }

    let prose = data.book.prose(owner);
    let listed = listed_of(act);

    if let Some(shown) = slot.strip_prefix(JUMP).and_then(|shown| shown.parse::<usize>().ok()) {
        press.create_response(ctx, page_box(format!("{ROSTER_JUMP}{act}|{shown}"), shown, listed.map_or_else(list_pages, pick_pages))).await?;
        return Ok(());
    }

    match (listed, slot.strip_prefix(PICK).and_then(|shown| shown.parse::<usize>().ok())) {
        (Some(listed), Some(shown)) => {
            let serenity::ComponentInteractionDataKind::StringSelect { values } = &press.data.kind else { return Ok(()) };
            let Some(id) = values.first().and_then(|value| value.parse::<u64>().ok()) else { return Ok(()) };

            press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

            let note = removed(ctx, listed, id, prose).await;
            let (text, rows) = removal(owner, listed, shown, Some(note), prose);

            press.edit_response(ctx, serenity::EditInteractionResponse::new().content(text).components(rows)).await?;
        }
        (Some(listed), None) => {
            let Ok(shown) = slot.parse::<usize>() else { return Ok(()) };
            let (text, rows) = removal(owner, listed, shown, None, prose);

            press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(serenity::CreateInteractionResponseMessage::new().content(text).components(rows))).await?;
        }
        (None, _) => {
            let Ok(shown) = slot.parse::<usize>() else { return Ok(()) };
            let (embed, rows) = roster_view(owner, shown);

            press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(serenity::CreateInteractionResponseMessage::new().embed(embed).components(rows))).await?;
        }
    }

    Ok(())
}

pub(super) async fn on_roster_jump(ctx: &serenity::Context, form: &serenity::ModalInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let owner = form.user.id.get();
    let Some((act, shown)) = rest.split_once('|') else { return Ok(()) };

    if !whitelist::admin(owner) {
        return Ok(());
    }

    let listed = listed_of(act);
    let asked = typed(form).trim().parse::<usize>().ok().map(|page| page.saturating_sub(1)).or_else(|| shown.parse().ok()).unwrap_or(0);
    let turned = match listed {
        Some(listed) => {
            let (text, rows) = removal(owner, listed, asked, None, data.book.prose(owner));

            serenity::CreateInteractionResponseMessage::new().content(text).components(rows)
        }
        None => {
            let (embed, rows) = roster_view(owner, asked);

            serenity::CreateInteractionResponseMessage::new().embed(embed).components(rows)
        }
    };

    form.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;
    Ok(())
}

pub(super) async fn keep_named(http: Arc<serenity::Http>) {
    for (id, _) in whitelist::listed(Listed::User).into_iter().filter(|(id, _)| *id != 0) {
        match http.get_user(serenity::UserId::new(id)).await {
            Ok(user) => whitelist::rename(Listed::User, id, &user.name),
            Err(err) => warn!(user = id, "A whitelisted user's name could not be looked up: {}", err),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::discord::lists::VALUE_LIMIT;

    use super::*;

    // Each example on the help page has to be read as the order its own part describes.
    #[test]
    fn the_help_pages_examples_are_read_as_their_own_order() {
        for (part, example) in crate::discord::help::examples("whitelist") {
            let rest = example.split_once(' ').map_or("", |(_, rest)| rest);
            let read = match order(rest) {
                Order::List => "list",
                Order::Add(..) => "add",
                Order::Remove(..) => "remove",
            };

            assert_eq!(read, part, "{example}");
        }
    }

    // The verb and the kind come in either order and either may be left out: no verb is add, and no kind is worked out from who it is.
    #[test]
    fn orders_are_read_forgivingly() {
        let (wiki, owner) = (348741070990868481, 1360862647578394704);

        assert_eq!((order(""), order("l"), order("list users")), (Order::List, Order::List, Order::List));
        assert_eq!(order("add server 348741070990868481"), Order::Add(Some(Listed::Server), Target::Id(wiki)));
        assert_eq!(order("server add 348741070990868481"), Order::Add(Some(Listed::Server), Target::Id(wiki)));
        assert_eq!(order("S 348741070990868481"), Order::Add(Some(Listed::Server), Target::Id(wiki)), "a kind alone means add");
        assert_eq!(order("a 348741070990868481"), Order::Add(None, Target::Id(wiki)), "add alone works the kind out");
        assert_eq!(order("348741070990868481"), Order::Add(None, Target::Id(wiki)));
        assert_eq!(order("A U <@!1360862647578394704> extra words"), Order::Add(Some(Listed::User), Target::Mention(owner)));
        assert_eq!(order("user remove <@1360862647578394704>"), Order::Remove(Some(Listed::User), Target::Mention(owner)));
        assert_eq!(order("r s The Battle Cats Wiki"), Order::Remove(Some(Listed::Server), Target::Name("The Battle Cats Wiki".to_owned())));
        assert_eq!(order("remove Hagane"), Order::Remove(None, Target::Name("Hagane".to_owned())));
        assert_eq!((order("remove server"), order("u r")), (Order::Remove(Some(Listed::Server), Target::Nothing), Order::Remove(Some(Listed::User), Target::Nothing)));
        assert_eq!(order("server"), Order::Add(Some(Listed::Server), Target::Nothing));
        assert_eq!(order("add server 12"), Order::Add(Some(Listed::Server), Target::Name("12".to_owned())), "too short for an ID");
    }

    #[test]
    fn a_name_matches_however_it_is_typed() {
        let held = [(1, "The Battle Cats Wiki Official Discord".to_owned()), (2, "Hagane".to_owned()), (3, "hagane".to_owned()), (4, String::new())];

        assert_eq!(called(&held, "the battle cats wiki official discord"), [1]);
        assert_eq!(called(&held, "@HAGANE"), [2, 3], "two with one name are both found, so neither is guessed");
        assert!(called(&held, "battle cats").is_empty() && called(&held, "!!").is_empty());
    }

    // The pick list stays inside Discord's limits however long the whitelist gets.
    #[test]
    fn the_pick_list_fits_discord() {
        let custom = format!("{ROSTER}{}|{}|{PICK}{}", u64::MAX, code(Listed::Server), 99);

        assert!(custom.len() <= VALUE_LIMIT && format!("{ROSTER}{}|{LIST}|{JUMP}99", u64::MAX).len() <= VALUE_LIMIT);
        assert_eq!(clipped(&option(Listed::Server, 1, &"n".repeat(300))).chars().count(), 100);
        assert_eq!((option(Listed::Server, 1, ""), option(Listed::User, 1, "someone")), ("1".to_owned(), "@someone".to_owned()), "a menu shows no markdown");
        assert_eq!((detail(Listed::Server, 1, ""), detail(Listed::User, 1, ""), detail(Listed::Server, 1, "Hagane")), ("Not joined yet".to_owned(), "Unknown user".to_owned(), "ID 1".to_owned()));
        assert_eq!(listed_of("s"), Some(Listed::Server));
        assert_eq!(listed_of(LIST), None);
    }
}
