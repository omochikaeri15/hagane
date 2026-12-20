use std::sync::Arc;

use poise::{CreateReply, serenity_prelude as serenity};

use crate::prose::{self, Prose};
use crate::store::popular;
use crate::store::demand::Ranking;

use super::{Context, Data, Error, blocking, open};
use super::presses::refuse;
use super::voice::{Voice, send};
use super::widgets::{page, pick};

pub(super) const POPULAR: &str = "popular|";

fn popular_view(owner: u64, shown: Ranking, lines: &[String], prose: Prose) -> (serenity::CreateEmbed, Vec<serenity::CreateActionRow>) {
    let text = if lines.is_empty() { prose::NOT_POPULAR.said(prose).to_owned() } else { lines.join("\n") };
    let buttons = Ranking::ALL.into_iter().map(|ranking| pick(ranking == shown, format!("{POPULAR}{owner}|{}", ranking.label()), ranking.label())).collect();

    (page(shown.title(), &text), vec![serenity::CreateActionRow::Buttons(buttons)])
}

async fn ranked(data: &Data, owner: u64, shown: Ranking) -> Result<Option<(serenity::CreateEmbed, Vec<serenity::CreateActionRow>)>, Error> {
    let prefs = data.book.get(owner);
    let Some((_guard, library)) = open(data, &prefs.language).await? else { return Ok(None) };
    let demand = Arc::clone(&data.demand);
    let lines = blocking(data, move || popular::lines(&library, &demand, shown)).await?;

    Ok(Some(popular_view(owner, shown, &lines, prefs.prose)))
}

pub(super) async fn rank(ctx: Context<'_>) -> Result<(), Error> {
    let voice = Voice::Command(ctx);

    voice.working().await?;

    let Some((embed, rows)) = ranked(ctx.data(), ctx.author().id.get(), Ranking::Animation).await? else {
        return voice.say(prose::WARMING.said(voice.prose())).await;
    };

    send(ctx, CreateReply::default().embed(embed).components(rows)).await?;
    Ok(())
}

pub(super) async fn on_rank(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let Some((owner, label)) = rest.split_once('|') else { return Ok(()) };
    let Some(shown) = Ranking::ALL.into_iter().find(|ranking| ranking.label() == label) else { return Ok(()) };

    if owner.parse::<u64>().ok() != Some(press.user.id.get()) {
        return refuse(ctx, press, data).await;
    }

    press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    let Some((embed, rows)) = ranked(data, press.user.id.get(), shown).await? else { return Ok(()) };

    press.edit_response(ctx, serenity::EditInteractionResponse::new().embed(embed).components(rows)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Four buttons under the list, the one shown is green, and an empty list says so.
    #[test]
    fn the_popular_list_turns_by_buttons() {
        let view = |shown: Ranking, lines: &[String]| {
            let (embed, rows) = popular_view(7, shown, lines, Prose::Human);

            (serde_json::to_value(embed).unwrap(), serde_json::to_value(rows).unwrap()[0]["components"].as_array().unwrap().clone())
        };
        let (embed, buttons) = view(Ranking::Stage, &["1. Legend Begins • Earthshaker".to_owned()]);

        assert_eq!((&embed["title"], &embed["description"]), (&"Popular Stages".into(), &"1. Legend Begins • Earthshaker".into()));
        assert_eq!(buttons.iter().map(|button| button["label"].as_str().unwrap()).collect::<Vec<_>>(), ["Animation", "Statblock", "Stage", "Audio"]);
        assert_eq!(buttons.iter().map(|button| button["style"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 2, 3, 2]);
        assert_eq!(buttons[3]["custom_id"], "popular|7|Audio");
        assert_eq!(view(Ranking::Animation, &[]).0["description"], "Nothing to show here!");
    }
}
