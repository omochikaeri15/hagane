use std::sync::Arc;

use poise::{CreateReply, serenity_prelude as serenity};

use crate::prose::{self, Line, Prose};
use crate::request::grammar::{self, Kind, Tune};
use crate::request::lookup;
use crate::store::demand::Ranking;
use crate::store::popular::{self, Sought};

use super::{Context, Data, Error, blocking, open};
use super::lists::{Choice, VALUE_LIMIT, mixed, offer_choices};
use super::prefix::prefix_of;
use super::presses::refuse;
use super::search::{ALIAS, Scope, alias_choices, chosen, rerouted};
use super::sounds::{BOSS, STANDARD, THEME, rivals};
use super::stages::{charted, listed};
use super::voice::{Post, Voice, send};
use super::widgets::{page, pick, untitled};

pub(super) const POPULAR: &str = "popular|";
pub(super) const RANKED: &str = "p";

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

fn scope_in(word: &str) -> Option<Scope> {
    match word.to_lowercase().as_str() {
        "" | "cat" | "cats" | "c" => Some(Scope::Only(Kind::Cat)),
        "enemy" | "enemies" | "e" => Some(Scope::Only(Kind::Enemy)),
        "stage" | "stages" | "s" => Some(Scope::Only(Kind::Stage)),
        "map" | "maps" | "m" => Some(Scope::Only(Kind::Map)),
        "audio" | "a" => Some(Scope::Theme),
        _ => None,
    }
}

fn ranking_in(scope: Scope) -> Ranking {
    match scope {
        Scope::Any | Scope::Only(Kind::Cat) => Ranking::Cats,
        Scope::Only(Kind::Enemy) => Ranking::Enemies,
        Scope::Only(Kind::Stage | Kind::Map) | Scope::Backdrop => Ranking::Stages,
        Scope::Theme => Ranking::Audio,
    }
}

fn missing(scope: Scope) -> &'static Line {
    match scope {
        Scope::Only(Kind::Cat) => &prose::NO_CAT,
        Scope::Only(Kind::Enemy) => &prose::NO_ENEMY,
        Scope::Only(Kind::Stage) => &prose::NO_STAGE,
        Scope::Only(Kind::Map) => &prose::NO_MAP,
        Scope::Theme => &prose::NO_AUDIO,
        Scope::Any | Scope::Backdrop => &prose::NOT_RANKED,
    }
}

fn ranked_choices(choices: Vec<Choice>) -> Vec<Choice> {
    choices.into_iter().map(|(label, value, note)| (label, format!("{RANKED}{value}"), note)).collect()
}

async fn looked_up(voice: Voice<'_>, scope: Scope, name: &str) -> Result<(), Error> {
    let aliases = voice.data().book.aliases(voice.user().get());
    let (scope, text) = rerouted(&aliases, scope, name).unwrap_or_else(|| (scope, name.to_owned()));

    placed(voice, scope, &text).await
}

async fn placed(voice: Voice<'_>, scope: Scope, text: &str) -> Result<(), Error> {
    let (data, owner) = (voice.data(), voice.user().get());
    let prefs = data.book.get(owner);
    let (prose, prefix) = (prefs.prose, prefix_of(data, owner));
    let Some((_guard, library)) = open(data, &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prose)).await;
    };
    let lost = missing(scope).filled(prose, &[("prefix", &prefix)]);
    let theme = match grammar::tune(text) {
        Ok(Tune::Place(request, boss)) if scope == Scope::Theme => Some((request, if boss { BOSS } else { STANDARD })),
        _ => None,
    };
    let wide = match &theme {
        Some((request, tail)) => request.search.map(|closeness| (request.unit.typed(), closeness, (*tail).to_owned())),
        None => lookup::searching(text),
    };
    let leading = wide.map_or_else(Vec::new, |(asked, closeness, tail)| alias_choices(&library, &prefs, scope, &asked, closeness, &tail));
    let leading: Vec<Choice> = leading.into_iter().filter(|(_, value, _)| value.len() + RANKED.len() <= VALUE_LIMIT).collect();

    let found = if scope == Scope::Theme { popular::heard(&library, &prefs, text) } else { popular::seek(&library, &prefs, scope.kinds(), text) };

    match found {
        Sought::One(favorite, form) => {
            let demand = Arc::clone(&data.demand);

            match blocking(data, move || popular::standing(&library, &demand, &favorite, form)).await? {
                Some(line) => voice.post(Post::embed(untitled(&line))).await.map(|_| ()),
                None => voice.say(lost).await,
            }
        }
        Sought::Map(code) => {
            let (route, tail) = theme.map_or((Kind::Stage.tag(), ""), |(_, tail)| (THEME, tail));

            listed(voice, &library, &code, &format!("{RANKED}{route}"), tail).await
        }
        Sought::Several { asked, searched, tails, hits, tracks } => {
            let line = if searched { &prose::SEARCH_PICK } else { &prose::EITHER_PICK };
            let heard = rivals(tracks, theme.as_ref().map_or("", |(_, tail)| tail));
            let tails = theme.map_or(tails, |(_, tail)| Kind::PLACES.map(|kind| (kind, tail.to_owned())).to_vec());
            let choices = mixed(scope.kinds().len() > 1, scope.route(), &tails, leading, hits, heard);

            offer_choices(voice, line.filled(prose, &[("name", &asked)]), ranked_choices(choices)).await
        }
        Sought::Nothing | Sought::Unread(_) if !leading.is_empty() => offer_choices(voice, prose::SEARCH_PICK.filled(prose, &[("name", text)]), ranked_choices(leading)).await,
        Sought::Nothing => voice.say(lost).await,
        Sought::Unread(reason) => voice.say(prose::SEE_HELP.filled(prose, &[("reason", &reason), ("prefix", &prefix)])).await,
    }
}

pub(super) async fn on_ranked(voice: Voice<'_>, picked: &str) -> Result<(), Error> {
    let mut parts = picked.splitn(3, '|');
    let (Some(tag), Some(unit), Some(tail)) = (parts.next(), parts.next(), parts.next()) else { return Ok(()) };

    if let Some(scope) = tag.strip_prefix(ALIAS).and_then(Scope::tagged) {
        return match chosen(&voice.data().book.aliases(voice.user().get()), scope, unit, tail) {
            Some((scope, text)) => placed(voice, scope, &text).await,
            None => voice.say(prose::ALIAS_GONE.said(voice.prose())).await,
        };
    }

    if tag.strip_prefix(Kind::Map.tag()) == Some(THEME) {
        return charted(voice, voice.data(), voice.user().get(), unit, &format!("{RANKED}{THEME}"), tail).await;
    }

    let Some(scope) = Scope::tagged(tag) else { return Ok(()) };
    let text = match (scope, tail) {
        (Scope::Theme, BOSS) => format!("{unit} --{BOSS}"),
        (Scope::Theme, _) | (_, "") => unit.to_owned(),
        _ => format!("{unit} {tail}"),
    };

    placed(voice, scope, &text).await
}

pub(super) async fn rank(ctx: Context<'_>, request: Option<&str>) -> Result<(), Error> {
    let voice = Voice::Command(ctx);
    let request = request.unwrap_or_default().trim();
    let (word, name) = request.split_once(char::is_whitespace).map_or((request, ""), |(word, name)| (word, name.trim()));

    voice.working().await?;

    let scope = match (scope_in(word), name) {
        (Some(scope), "") => scope,
        (Some(scope), name) => return looked_up(voice, scope, name).await,
        (None, _) => return looked_up(voice, Scope::Any, request).await,
    };
    let Some((embed, rows)) = ranked(ctx.data(), ctx.author().id.get(), ranking_in(scope)).await? else {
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
    use crate::discord::backgrounds::BACKDROP;
    use crate::discord::lists::ABORT;
    use crate::discord::stages::CHART;
    use crate::discord::widgets::JUMP;

    use super::*;

    // The help page's examples for one list each name a kind, and the ones for a rank name something.
    #[test]
    fn the_help_pages_examples_are_what_the_command_reads() {
        for (part, example) in crate::discord::help::examples("popular") {
            let words: Vec<&str> = example.split_whitespace().skip(1).collect();

            match part {
                "list" => assert!(words.len() <= 1 && scope_in(words.first().copied().unwrap_or_default()).is_some(), "{example}"),
                _ => assert!(!words.is_empty(), "{example}"),
            }
        }
    }

    // A pick for a rank goes through the same menu as every other pick, so its mark may never open one of theirs, and what is left of it has to read as a normal pick.
    #[test]
    fn a_ranked_pick_is_never_taken_for_another() {
        for tag in Kind::ALL.map(Kind::tag).into_iter().chain([THEME, BACKDROP, ALIAS, ABORT]) {
            assert!(!tag.starts_with(RANKED), "{tag}");
        }

        let choices = ranked_choices(vec![("Bahamut Cat".to_owned(), "c|25-1|".to_owned(), String::new()), ("Boss".to_owned(), format!("{THEME}|N000-00|{BOSS}"), String::new())]);
        let read: Vec<(Scope, &str)> = choices.iter().map(|(_, value, _)| value.strip_prefix(RANKED).unwrap().split_once('|').unwrap()).map(|(tag, rest)| (Scope::tagged(tag).unwrap(), rest)).collect();

        assert_eq!(read, [(Scope::Only(Kind::Cat), "25-1|"), (Scope::Theme, "N000-00|boss")]);
        assert!(format!("{CHART}{}|{RANKED}{THEME}|Space009i|{JUMP}99|{STANDARD}", u64::MAX).len() <= VALUE_LIMIT, "a map's page buttons have room for the mark");
    }

    // Every kind has the same short form as its command, and alone it opens its list. Maps have no list, so they open their stages'.
    #[test]
    fn kinds_have_short_forms() {
        let read = |words: &[&str]| words.iter().map(|word| scope_in(word).map(|scope| (scope, ranking_in(scope)))).collect::<Vec<_>>();

        assert_eq!(read(&["", "c", "cat", "Cats"]), [Some((Scope::Only(Kind::Cat), Ranking::Cats)); 4]);
        assert_eq!(read(&["e", "enemy", "Enemies"]), [Some((Scope::Only(Kind::Enemy), Ranking::Enemies)); 3]);
        assert_eq!(read(&["s", "stage", "stages"]), [Some((Scope::Only(Kind::Stage), Ranking::Stages)); 3]);
        assert_eq!(read(&["M", "map", "maps"]), [Some((Scope::Only(Kind::Map), Ranking::Stages)); 3]);
        assert_eq!(read(&["A", "audio"]), [Some((Scope::Theme, Ranking::Audio)); 2]);
        assert_eq!(read(&["bahamut", "bg"]), [None; 2]);
    }

    // Four buttons under the list, the one shown is green, and an empty list says so.
    #[test]
    fn the_popular_list_turns_by_buttons() {
        let view = |shown: Ranking, lines: &[String]| {
            let (embed, rows) = popular_view(7, shown, lines, Prose::Human);

            (serde_json::to_value(embed).unwrap(), serde_json::to_value(rows).unwrap()[0]["components"].as_array().unwrap().clone())
        };
        let (embed, buttons) = view(Ranking::Stages, &["**#1** Earthshaker\n-# The Legend Begins • Cards 12".to_owned(), "**#2** Refusal\n-# The Legend Begins • Cards 40".to_owned()]);

        assert_eq!((&embed["title"], &embed["description"]), (&"Popular Stages".into(), &"**#1** Earthshaker\n-# The Legend Begins • Cards 12\n**#2** Refusal\n-# The Legend Begins • Cards 40".into()));
        assert_eq!(buttons.iter().map(|button| button["label"].as_str().unwrap()).collect::<Vec<_>>(), ["Cats", "Enemies", "Stages", "Audio"]);
        assert_eq!(buttons.iter().map(|button| button["style"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 2, 3, 2]);
        assert_eq!(buttons[3]["custom_id"], "popular|7|Audio");
        assert_eq!(view(Ranking::Cats, &[]).0["description"], "Nothing to show here!");
    }
}
