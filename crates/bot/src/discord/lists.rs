use std::cmp::Reverse;
use std::collections::VecDeque;
use std::sync::{Arc, MutexGuard, PoisonError};

use poise::serenity_prelude as serenity;

use crate::prose;
use crate::request::grammar::Kind;
use crate::request::lookup::Hit;

use super::{Data, Error};
use super::presses::refuse;
use super::search::FIND;
use super::voice::{Post, Voice, expiring, touched};
use super::widgets::{JUMP, page_box, pager};

pub(super) const SEEK: &str = "seek|";
pub(super) const SEEK_JUMP: &str = "seekjump|";
const LIST_PAGES: usize = 99;
const LISTS_HELD: usize = 20_000;
const TOKEN_ROOM: u32 = 12;
pub(super) const VALUE_LIMIT: usize = 100;
pub(super) const OPTION_LIMIT: usize = 100;
pub(super) const SEARCH_SHOWN: usize = 24;
pub(super) const ABORT: &str = "abort";
pub(super) type Choice = (String, String, String);

pub(super) struct Rival {
    pub(super) id: u32,
    pub(super) score: u32,
    pub(super) choice: Choice,
}

pub(super) struct Lists {
    next: u64,
    held: VecDeque<(u64, u64, Arc<[Choice]>)>,
}

impl Lists {
    pub(super) fn new(born: u64) -> Self {
        Self { next: born << TOKEN_ROOM, held: VecDeque::new() }
    }

    fn keep(&mut self, owner: u64, choices: Arc<[Choice]>) -> u64 {
        let token = self.next;

        self.next += 1;
        self.held.push_back((token, owner, choices));

        while self.held.len() > 1 && self.held.iter().map(|(_, _, choices)| choices.len()).sum::<usize>() > LISTS_HELD {
            self.held.pop_front();
        }

        token
    }

    pub(super) fn find(&self, token: u64, owner: u64) -> Option<Arc<[Choice]>> {
        self.held.iter().find(|(held, asker, _)| *held == token && *asker == owner).map(|(_, _, choices)| Arc::clone(choices))
    }
}

pub(super) fn lists(data: &Data) -> MutexGuard<'_, Lists> {
    data.lists.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) async fn offer(voice: Voice<'_>, prompt: String, labeled: bool, tails: &[(Kind, String)], leading: Vec<Choice>, found: Vec<Hit>) -> Result<(), Error> {
    offer_as(voice, prompt, labeled, None, tails, leading, found).await
}

pub(super) fn list_pages(choices: &[Choice]) -> usize {
    choices.len().div_ceil(SEARCH_SHOWN).max(1)
}

pub(super) fn list_rows(owner: u64, token: Option<u64>, choices: &[Choice], shown: usize) -> Vec<serenity::CreateActionRow> {
    let pages = list_pages(choices);
    let shown = shown.min(pages - 1);
    let options = choices
        .iter()
        .skip(shown * SEARCH_SHOWN)
        .take(SEARCH_SHOWN)
        .map(|(label, value, note)| serenity::CreateSelectMenuOption::new(label, value).description(note))
        .chain([serenity::CreateSelectMenuOption::new("Abort", ABORT).description("Stops the request")])
        .collect();
    let menu = serenity::CreateSelectMenu::new(format!("{FIND}{owner}"), serenity::CreateSelectMenuKind::String { options }).placeholder("Pick one");

    vec![serenity::CreateActionRow::SelectMenu(menu), pager(shown, pages, |slot| format!("{SEEK}{owner}|{:x}|{slot}", token.unwrap_or_default()))]
}

pub(super) async fn offer_as(voice: Voice<'_>, prompt: String, labeled: bool, route: Option<&str>, tails: &[(Kind, String)], leading: Vec<Choice>, found: Vec<Hit>) -> Result<(), Error> {
    offer_choices(voice, prompt, choices_of(labeled, route, tails, leading, found)).await
}

pub(super) fn choices_of(labeled: bool, route: Option<&str>, tails: &[(Kind, String)], leading: Vec<Choice>, found: Vec<Hit>) -> Vec<Choice> {
    let room = (SEARCH_SHOWN * LIST_PAGES).saturating_sub(leading.len());
    let mut choices = leading;

    for hit in found.into_iter().take(room) {
        let tail = tails.iter().find(|(kind, _)| *kind == hit.kind).map_or("", |(_, tail)| tail.as_str());
        let value = match (route, hit.kind) {
            (Some(route), Kind::Map) => format!("{}{route}|{}|{tail}", Kind::Map.tag(), hit.value),
            (Some(route), _) => format!("{route}|{}|{tail}", hit.value),
            (None, kind) => format!("{}|{}|{tail}", kind.tag(), hit.value),
        };

        let note = if labeled { format!("{} • {}", hit.kind.label(), hit.note) } else { hit.note };

        choices.push((hit.label.chars().take(OPTION_LIMIT).collect::<String>(), value, note.chars().take(OPTION_LIMIT).collect::<String>()));
    }

    choices
}

pub(super) fn mixed(labeled: bool, route: Option<&str>, tails: &[(Kind, String)], leading: Vec<Choice>, found: Vec<Hit>, rivals: Vec<Rival>) -> Vec<Choice> {
    let scores: Vec<u32> = found.iter().map(|hit| hit.score).collect();
    let mut scored: Vec<(u32, Choice)> = scores.into_iter().zip(choices_of(labeled, route, tails, Vec::new(), found)).chain(rivals.into_iter().map(|rival| (rival.score, rival.choice))).collect();

    scored.sort_by_key(|(score, _)| Reverse(*score));
    leading.into_iter().chain(scored.into_iter().map(|(_, choice)| choice)).take(SEARCH_SHOWN * LIST_PAGES).collect()
}

pub(super) async fn offer_choices(voice: Voice<'_>, prompt: String, choices: Vec<Choice>) -> Result<(), Error> {
    let owner = voice.user().get();

    if choices.iter().any(|(_, value, _)| value.len() > VALUE_LIMIT) {
        return voice.say(prose::SEARCH_LONG.said(voice.prose())).await;
    }

    let choices: Arc<[Choice]> = choices.into();
    let token = (choices.len() > SEARCH_SHOWN).then(|| lists(voice.data()).keep(owner, Arc::clone(&choices)));
    let posted = voice.post(Post::text(prompt).rows(list_rows(owner, token, &choices, 0))).await?;

    expiring(voice, &posted).await;

    Ok(())
}

pub(super) async fn on_seek(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let mut parts = rest.splitn(3, '|');
    let owner = parts.next().and_then(|owner| owner.parse::<u64>().ok());
    let token = parts.next().and_then(|token| u64::from_str_radix(token, 16).ok());
    let (Some(owner), Some(token), Some(slot)) = (owner, token, parts.next()) else { return Ok(()) };

    if press.user.id.get() != owner {
        return refuse(ctx, press, data).await;
    }

    touched(data, Some(press.message.id), &press.token);

    let held = lists(data).find(token, owner);
    let Some(choices) = held else {
        let gone = serenity::CreateInteractionResponseMessage::new().content(prose::LIST_GONE.said(data.book.prose(owner))).ephemeral(true);

        press.create_response(ctx, serenity::CreateInteractionResponse::Message(gone)).await?;
        return Ok(());
    };

    if let Some(shown) = slot.strip_prefix(JUMP).and_then(|shown| shown.parse::<usize>().ok()) {
        press.create_response(ctx, page_box(format!("{SEEK_JUMP}{token:x}|{shown}"), shown, list_pages(&choices))).await?;
        return Ok(());
    }

    let Some(shown) = slot.parse::<usize>().ok() else { return Ok(()) };
    let turned = serenity::CreateInteractionResponseMessage::new().components(list_rows(owner, Some(token), &choices, shown));

    press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;
    Ok(())
}

pub(super) fn clipped(text: &str) -> String {
    text.chars().take(OPTION_LIMIT).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // A track found by name sits in the same list as the stages and maps, closest first.
    #[test]
    fn tracks_and_places_share_one_list_by_score() {
        let hit = |kind: Kind, value: &str, score: u32| Hit { kind, value: value.to_owned(), label: value.to_owned(), note: String::new(), score };
        let rival = |id: u32, score: u32| Rival { id, score, choice: (format!("Track {id}"), format!("t|snd{id:03}|standard"), "Track".to_owned()) };
        let tails = [(Kind::Stage, "standard".to_owned()), (Kind::Map, "standard".to_owned())];
        let listed = mixed(true, Some("t"), &tails, vec![("Alias".to_owned(), "at|sol|".to_owned(), String::new())], vec![hit(Kind::Stage, "N000-07", 9000), hit(Kind::Map, "N000", 7000)], vec![rival(49, 9000), rival(5, 8000)]);
        let values: Vec<&str> = listed.iter().map(|(_, value, _)| value.as_str()).collect();

        assert_eq!(values, ["at|sol|", "t|N000-07|standard", "t|snd049|standard", "t|snd005|standard", "mt|N000|standard"]);
    }

    // A list that was kept can be turned by the person who asked and nobody else, and the oldest go first once too much is held.
    #[test]
    fn kept_lists_are_found_by_their_owner_until_they_age_out() {
        let choices = |count: usize| -> Arc<[Choice]> { (0..count).map(|at| (at.to_string(), at.to_string(), String::new())).collect() };
        let mut lists = Lists::new(1_795_000_000);
        let first = lists.keep(7, choices(30));
        let second = lists.keep(8, choices(60));

        assert_ne!(first, second);
        assert_eq!((lists.find(first, 7).map(|held| held.len()), lists.find(second, 8).map(|held| held.len())), (Some(30), Some(60)));
        assert!(lists.find(first, 8).is_none() && lists.find(second + 1, 8).is_none());
        assert_eq!((list_pages(&choices(24)), list_pages(&choices(25)), list_pages(&choices(0))), (1, 2, 1));

        let third = lists.keep(9, choices(LISTS_HELD));

        assert!(lists.find(first, 7).is_none() && lists.find(second, 8).is_none() && lists.find(third, 9).is_some());
        assert!(Lists::new(1_795_000_001).keep(7, choices(1)) > third, "a restart never hands out a token an old list still carries");
        assert!(format!("{SEEK}{}|{:x}|{JUMP}{LIST_PAGES}", u64::MAX, u64::MAX).len() <= VALUE_LIMIT);
    }
}
