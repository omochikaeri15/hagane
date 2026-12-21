use std::ops::RangeInclusive;
use std::sync::Arc;

use poise::{CreateReply, serenity_prelude as serenity};
use tracing::warn;

use crate::people::whitelist::{self, Listed};
use crate::prose;

use super::{Context, Data, Error, prose_of};
use super::prefix::prefix_of;
use super::presses::{refuse, typed};
use super::servers::turn_away;
use super::voice::{say, send};
use super::widgets::{JUMP, page, page_box, pager};

pub(super) const ROSTER: &str = "roster|";
pub(super) const ROSTER_JUMP: &str = "rosterjump|";
const SHOWN: usize = 20;
const ID_DIGITS: RangeInclusive<usize> = 17..=20;

#[derive(Debug, PartialEq, Eq)]
enum Order {
    List,
    Add(Listed, u64),
    Remove(Listed, u64),
}

fn order(text: &str) -> Result<Order, String> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let adding = match words.first().map(String::as_str) {
        None | Some("list" | "l") => return Ok(Order::List),
        Some("add" | "a") => true,
        Some("remove" | "r") => false,
        Some(other) => return Err(format!("`{other}` isn't something I do to the whitelist")),
    };
    let listed = match words.get(1).map(String::as_str) {
        Some("server" | "s") => Listed::Server,
        Some("user" | "u") => Listed::User,
        _ => return Err("Say `server` or `user` next".to_owned()),
    };
    let typed = words.get(2).map_or("", String::as_str);
    let digits = typed.strip_prefix("<@").and_then(|rest| rest.strip_suffix('>')).map_or(typed, |rest| rest.trim_start_matches('!'));
    let id = Some(digits).filter(|digits| ID_DIGITS.contains(&digits.len())).and_then(|digits| digits.parse::<u64>().ok()).filter(|id| *id != 0).ok_or_else(|| format!("`{typed}` isn't an ID"))?;

    Ok(if adding { Order::Add(listed, id) } else { Order::Remove(listed, id) })
}

fn shown(listed: Listed, id: u64, name: &str) -> String {
    match (listed, name.is_empty()) {
        (_, true) => format!("`{id}`"),
        (Listed::Server, false) => format!("**{name}**"),
        (Listed::User, false) => format!("**@{name}**"),
    }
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

pub(super) async fn manage(ctx: Context<'_>, text: &str) -> Result<(), Error> {
    let (owner, prose) = (ctx.author().id.get(), prose_of(ctx));

    if !whitelist::admin(owner) {
        say(ctx, prose::NOT_ADMIN.said(prose)).await?;
        return Ok(());
    }

    let order = match order(text) {
        Ok(order) => order,
        Err(reason) => {
            say(ctx, prose::ROSTER_USAGE.filled(prose, &[("reason", &reason), ("prefix", &prefix_of(ctx.data(), owner))])).await?;
            return Ok(());
        }
    };
    let said = match order {
        Order::List => {
            let (embed, rows) = roster_view(owner, 0);

            send(ctx, CreateReply::default().embed(embed).components(rows)).await?;
            return Ok(());
        }
        Order::Add(listed, id) => {
            let name = named(ctx, listed, id).await;
            let line = if whitelist::add(listed, id, &name) { &prose::ROSTER_ADDED } else { &prose::ROSTER_HAD };

            line.filled(prose, &[("who", &shown(listed, id, &name))])
        }
        Order::Remove(listed, id) => {
            let who = shown(listed, id, &whitelist::name(listed, id).unwrap_or_default());

            if !whitelist::remove(listed, id) {
                prose::ROSTER_LACKED.filled(prose, &[("who", &who)])
            } else if listed == Listed::Server && turn_away(ctx.serenity_context(), serenity::GuildId::new(id)).await {
                prose::ROSTER_LEFT.filled(prose, &[("who", &who)])
            } else {
                prose::ROSTER_REMOVED.filled(prose, &[("who", &who)])
            }
        }
    };

    say(ctx, said).await?;
    Ok(())
}

fn roster_lines() -> Vec<String> {
    let entries = |listed: Listed| {
        let mut held = whitelist::listed(listed);

        held.sort_by_key(|(id, name)| (name.is_empty(), name.to_lowercase(), *id));
        held
    };
    let (servers, users) = (entries(Listed::Server), entries(Listed::User));
    let server = |(id, name): (u64, String)| if name.is_empty() { format!("Not joined yet `{id}`") } else { name };
    let user = |(id, name): (u64, String)| if name.is_empty() { format!("`{id}`") } else { format!("@{name}") };
    let mut lines = vec![format!("**Servers** ({})", servers.len())];

    lines.extend(servers.into_iter().map(server));
    lines.push(String::new());
    lines.push(format!("**Users** ({})", users.len()));
    lines.extend(users.into_iter().map(user));
    lines
}

fn roster_view(owner: u64, shown: usize) -> (serenity::CreateEmbed, Vec<serenity::CreateActionRow>) {
    let lines = roster_lines();
    let pages = lines.len().div_ceil(SHOWN).max(1);
    let shown = shown.min(pages - 1);
    let text = lines.iter().skip(shown * SHOWN).take(SHOWN).skip_while(|line| line.is_empty()).map(String::as_str).collect::<Vec<&str>>().join("\n");
    let rows = if pages > 1 { vec![pager(shown, pages, |slot| format!("{ROSTER}{owner}|{slot}"))] } else { Vec::new() };

    (page("Whitelist", &text), rows)
}

pub(super) async fn on_roster(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let Some((owner, slot)) = rest.split_once('|').and_then(|(owner, slot)| owner.parse::<u64>().ok().map(|owner| (owner, slot))) else { return Ok(()) };

    if press.user.id.get() != owner || !whitelist::admin(owner) {
        return refuse(ctx, press, data).await;
    }

    if let Some(shown) = slot.strip_prefix(JUMP).and_then(|shown| shown.parse::<usize>().ok()) {
        press.create_response(ctx, page_box(format!("{ROSTER_JUMP}{shown}"), shown, roster_lines().len().div_ceil(SHOWN).max(1))).await?;
        return Ok(());
    }

    let Ok(shown) = slot.parse::<usize>() else { return Ok(()) };
    let (embed, rows) = roster_view(owner, shown);

    press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(serenity::CreateInteractionResponseMessage::new().embed(embed).components(rows))).await?;
    Ok(())
}

pub(super) async fn on_roster_jump(ctx: &serenity::Context, form: &serenity::ModalInteraction, shown: &str) -> Result<(), Error> {
    let owner = form.user.id.get();

    if !whitelist::admin(owner) {
        return Ok(());
    }

    let asked = typed(form).trim().parse::<usize>().ok().map(|page| page.saturating_sub(1));
    let (embed, rows) = roster_view(owner, asked.or_else(|| shown.parse().ok()).unwrap_or(0));

    form.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(serenity::CreateInteractionResponseMessage::new().embed(embed).components(rows))).await?;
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
    use super::*;

    #[test]
    fn orders_read_a_verb_a_kind_and_an_id() {
        assert_eq!(order(""), Ok(Order::List));
        assert_eq!(order("l"), Ok(Order::List));
        assert_eq!(order("add server 1456204440951455786"), Ok(Order::Add(Listed::Server, 1456204440951455786)));
        assert_eq!(order("A U <@!1360862647578394704> extra words"), Ok(Order::Add(Listed::User, 1360862647578394704)));
        assert_eq!(order("r user <@1360862647578394704>"), Ok(Order::Remove(Listed::User, 1360862647578394704)));
        assert!(order("update server 1456204440951455786").is_err() && order("add 1456204440951455786").is_err() && order("add server 12").is_err());
    }
}
