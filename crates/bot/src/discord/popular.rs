use std::sync::Arc;

use poise::{CreateReply, serenity_prelude as serenity};

use crate::prose::{self, Prose};
use crate::request::grammar::Kind;
use crate::store::popular;
use crate::store::demand::Ranking;

use super::{Context, Data, Error, blocking, open};
use super::prefix::prefix_of;
use super::presses::refuse;
use super::search::{Scope, rerouted};
use super::voice::{Voice, send};
use super::widgets::{page, pick, untitled};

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

fn ranking_of(word: &str) -> Option<Ranking> {
    match word.to_lowercase().as_str() {
        "" | "cat" | "cats" | "c" => Some(Ranking::Cats),
        "enemy" | "enemies" | "e" => Some(Ranking::Enemies),
        "stage" | "stages" | "s" => Some(Ranking::Stages),
        "audio" | "a" => Some(Ranking::Audio),
        _ => None,
    }
}

async fn looked_up(voice: Voice<'_>, ranking: Ranking, name: &str) -> Result<Option<serenity::CreateEmbed>, Error> {
    let (data, owner) = (voice.data(), voice.user().get());
    let prefs = data.book.get(owner);
    let prose = prefs.prose;
    let (scope, missing) = match ranking {
        Ranking::Cats => (Scope::Only(Kind::Cat), &prose::NO_CAT),
        Ranking::Enemies => (Scope::Only(Kind::Enemy), &prose::NO_ENEMY),
        Ranking::Stages => (Scope::Only(Kind::Stage), &prose::NO_STAGE),
        Ranking::Audio => (Scope::Theme, &prose::NO_AUDIO),
    };
    let Some((_guard, library)) = open(data, &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prose)).await.map(|()| None);
    };
    let text = rerouted(&prefs.aliases, scope, name).map_or_else(|| name.to_owned(), |(_, text)| text);
    let demand = Arc::clone(&data.demand);
    let found = blocking(data, move || popular::find(&library, &prefs, &demand, ranking, &text).map(|found| found.and_then(|(favorite, form)| popular::standing(&library, &demand, ranking, &favorite, form)))).await?;

    match found {
        Ok(Some(line)) => Ok(Some(untitled(&line))),
        Ok(None) => voice.say(missing.said(prose)).await.map(|()| None),
        Err(reason) => voice.say(prose::SEE_HELP.filled(prose, &[("reason", &reason), ("prefix", &prefix_of(data, owner))])).await.map(|()| None),
    }
}

pub(super) async fn rank(ctx: Context<'_>, request: Option<&str>) -> Result<(), Error> {
    let voice = Voice::Command(ctx);
    let request = request.unwrap_or_default().trim();
    let (word, name) = request.split_once(char::is_whitespace).map_or((request, ""), |(word, name)| (word, name.trim()));
    let Some(shown) = ranking_of(word) else {
        return voice.say(prose::POPULAR_KIND.filled(voice.prose(), &[("prefix", &prefix_of(ctx.data(), ctx.author().id.get()))])).await;
    };

    voice.working().await?;

    if !name.is_empty() {
        if let Some(embed) = looked_up(voice, shown, name).await? {
            send(ctx, CreateReply::default().embed(embed)).await?;
        }

        return Ok(());
    }

    let Some((embed, rows)) = ranked(ctx.data(), ctx.author().id.get(), shown).await? else {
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

    // Every kind has the same short form as its command, and no word at all opens the cats.
    #[test]
    fn kinds_have_short_forms() {
        let read = |words: &[&str]| words.iter().map(|word| ranking_of(word)).collect::<Vec<_>>();

        assert_eq!(read(&["", "c", "cat", "Cats"]), [Some(Ranking::Cats); 4]);
        assert_eq!(read(&["e", "enemy", "Enemies"]), [Some(Ranking::Enemies); 3]);
        assert_eq!(read(&["s", "stage", "stages"]), [Some(Ranking::Stages); 3]);
        assert_eq!(read(&["A", "audio"]), [Some(Ranking::Audio); 2]);
        assert_eq!(read(&["bahamut", "bg"]), [None; 2]);
    }

    // Four buttons under the list, the one shown is green, and an empty list says so.
    #[test]
    fn the_popular_list_turns_by_buttons() {
        let view = |shown: Ranking, lines: &[String]| {
            let (embed, rows) = popular_view(7, shown, lines, Prose::Human);

            (serde_json::to_value(embed).unwrap(), serde_json::to_value(rows).unwrap()[0]["components"].as_array().unwrap().clone())
        };
        let (embed, buttons) = view(Ranking::Stages, &["**1.** Earthshaker\n-# The Legend Begins • Statblocks 12".to_owned(), "**2.** Refusal\n-# The Legend Begins • Statblocks 40".to_owned()]);

        assert_eq!((&embed["title"], &embed["description"]), (&"Popular Stages".into(), &"**1.** Earthshaker\n-# The Legend Begins • Statblocks 12\n**2.** Refusal\n-# The Legend Begins • Statblocks 40".into()));
        assert_eq!(buttons.iter().map(|button| button["label"].as_str().unwrap()).collect::<Vec<_>>(), ["Cats", "Enemies", "Stages", "Audio"]);
        assert_eq!(buttons.iter().map(|button| button["style"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 2, 3, 2]);
        assert_eq!(buttons[3]["custom_id"], "popular|7|Audio");
        assert_eq!(view(Ranking::Cats, &[]).0["description"], "Nothing to show here!");
    }
}
