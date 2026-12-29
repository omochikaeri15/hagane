use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use poise::serenity_prelude::{self as serenity, Builder};
use tracing::error;

use foundry::domains::stage::Stage;

use crate::export::stage;
use crate::library::{Library, Staged};
use crate::people::prefs::Buttons;
use crate::prose::{self, Line, Prose};
use crate::request::grammar::{self, Kind, Request};
use crate::request::lookup::{self, CROWN_GLYPH};
use crate::store::demand::Topic;

use super::{Data, Error, UPLOAD_LIMIT, blocking, counted, open};
use super::lists::{ABORT, OPTION_LIMIT, SEARCH_SHOWN, VALUE_LIMIT};
use super::presses::refuse;
use super::search::{FIND, Scope, sought};
use super::units::buttons;
use super::voice::{Post, Voice, expiring, retiring, touched};
use super::widgets::{JUMP, folded, page_box, pager};

pub(super) const CROWN: &str = "crown|";
pub(super) const UNFOLD: &str = "unfold|";
pub(super) const ATLAS: &str = "atlas|";
pub(super) const HOP: &str = "hop";
const JUMP_LIFE: Duration = Duration::from_secs(14 * 60);
const KEY_ROOM: u32 = 12;

struct Jump {
    key: u64,
    owner: u64,
    token: String,
    crown: u8,
    born: Instant,
}

pub(super) struct Jumps {
    next: u64,
    held: Vec<Jump>,
}

impl Jumps {
    pub(super) fn new(born: u64) -> Self {
        Self { next: born << KEY_ROOM, held: Vec::new() }
    }

    fn keep(&mut self, owner: u64, token: String, crown: u8) -> u64 {
        let key = self.next;

        self.next += 1;
        self.held.retain(|jump| jump.born.elapsed() < JUMP_LIFE);
        self.held.push(Jump { key, owner, token, crown, born: Instant::now() });
        key
    }

    fn find(&self, key: u64, owner: u64) -> Option<(String, u8)> {
        self.held.iter().find(|jump| jump.key == key && jump.owner == owner && jump.born.elapsed() < JUMP_LIFE).map(|jump| (jump.token.clone(), jump.crown))
    }
}

fn jumps(data: &Data) -> MutexGuard<'_, Jumps> {
    data.jumps.lock().unwrap_or_else(PoisonError::into_inner)
}
pub(super) const CHART: &str = "chart|";
pub(super) const CHART_JUMP: &str = "chartjump|";

pub(super) fn chart_pages(library: &Library, code: &str) -> Option<usize> {
    library.map(code).map(|area| library.map_stages(&area).len().div_ceil(SEARCH_SHOWN).max(1))
}

pub(super) fn chart(owner: u64, library: &Library, code: &str, shown: usize, route: &str, tail: &str, prose: Prose) -> Result<Post, &'static Line> {
    let area = library.map(code).ok_or(&prose::NO_MAP)?;
    let stages = library.map_stages(&area);
    let pages = stages.len().div_ceil(SEARCH_SHOWN).max(1);
    let shown = shown.min(pages - 1);
    let named = area.kind().map_or_else(|| area.name().to_owned(), |kind| format!("{} • {kind}", area.name()));
    let turn = |slot: String| format!("{CHART}{owner}|{route}|{code}|{slot}|{tail}");
    let values: Vec<String> = stages.iter().map(|found| format!("{route}|{}|{tail}", found.code())).collect();

    if stages.is_empty() {
        return Ok(Post::text(prose::EMPTY_MAP.filled(prose, &[("map", &named)])));
    }

    if turn(format!("{JUMP}{pages}")).len() > VALUE_LIMIT || values.iter().any(|value| value.len() > VALUE_LIMIT) {
        return Err(&prose::SEARCH_LONG);
    }

    let options: Vec<serenity::CreateSelectMenuOption> = stages
        .iter()
        .zip(values)
        .skip(shown * SEARCH_SHOWN)
        .take(SEARCH_SHOWN)
        .map(|(found, value)| {
            let stage = found.code();
            let label = if found.name().trim().is_empty() { stage.as_str() } else { found.name() };
            let option = serenity::CreateSelectMenuOption::new(label.chars().take(OPTION_LIMIT).collect::<String>(), value);

            match lookup::stage_line(library, found).1 {
                Some(variant) => option.description(variant),
                None => option,
            }
        })
        .chain([serenity::CreateSelectMenuOption::new("Abort", ABORT).description("Stops the request")])
        .collect();
    let menu = serenity::CreateSelectMenu::new(format!("{FIND}{owner}"), serenity::CreateSelectMenuKind::String { options }).placeholder("Pick a stage");
    let rows = vec![serenity::CreateActionRow::SelectMenu(menu), pager(shown, pages, turn)];

    Ok(Post::text(prose::MAP_CHOOSE.filled(prose, &[("map", &named)])).rows(rows))
}

pub(super) async fn listed(voice: Voice<'_>, library: &Library, code: &str, route: &str, tail: &str) -> Result<(), Error> {
    match chart(voice.user().get(), library, code, 0, route, tail, voice.prose()) {
        Ok(post) => {
            let picking = !post.rows.is_empty();
            let posted = voice.post(post).await?;

            if picking {
                expiring(voice, &posted).await;
            }

            Ok(())
        }
        Err(line) => voice.say(line.said(voice.prose())).await,
    }
}

pub(super) async fn charted(voice: Voice<'_>, data: &Data, owner: u64, code: &str, route: &str, tail: &str) -> Result<(), Error> {
    let Some((_guard, library)) = open(data, &data.book.get(owner).language).await? else {
        return voice.say(prose::WARMING.said(voice.prose())).await;
    };

    listed(voice, &library, code, route, tail).await
}

pub(super) async fn serve_map(voice: Voice<'_>, request: Request) -> Result<(), Error> {
    let prefs = voice.data().book.get(voice.user().get());

    voice.working().await?;

    let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prefs.prose)).await;
    };
    let Some((_, code)) = sought(voice, &library, &prefs, Scope::Only(Kind::Map), &request, &prose::NO_MAP).await? else { return Ok(()) };
    let crowned = request.crowns.map(|crowns| format!("-c {crowns}"));
    let moded = request.buttons().map(grammar::buttons_flag);
    let tail = crowned.into_iter().chain(moded.map(str::to_owned)).collect::<Vec<_>>().join(" ");

    listed(voice, &library, &code, Kind::Stage.tag(), &tail).await
}

pub(super) async fn on_chart(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let mut parts = rest.splitn(5, '|');
    let owner = parts.next().and_then(|owner| owner.parse::<u64>().ok());
    let (Some(owner), Some(route), Some(code), Some(slot), Some(tail)) = (owner, parts.next(), parts.next(), parts.next(), parts.next()) else { return Ok(()) };

    if press.user.id.get() != owner {
        return refuse(ctx, press, data).await;
    }

    touched(data, Some(press.message.id), &press.token);

    let prefs = data.book.get(owner);
    let Some((_guard, library)) = open(data, &prefs.language).await? else { return Ok(()) };

    if let Some(shown) = slot.strip_prefix(JUMP).and_then(|shown| shown.parse::<usize>().ok()) {
        press.create_response(ctx, page_box(format!("{CHART_JUMP}{route}|{code}|{shown}|{tail}"), shown, chart_pages(&library, code).unwrap_or(1))).await?;
        return Ok(());
    }

    let Some(shown) = slot.parse::<usize>().ok() else { return Ok(()) };
    let Ok(post) = chart(owner, &library, code, shown, route, tail, prefs.prose) else { return Ok(()) };
    let turned = serenity::CreateInteractionResponseMessage::new().content(post.text).components(post.rows);

    press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;
    Ok(())
}

fn crown_rows(owner: u64, code: &str, stage: &Stage, shown: u8) -> Vec<serenity::CreateActionRow> {
    if stage.max_crowns <= 1 {
        return Vec::new();
    }

    let buttons = (0..stage.max_crowns)
        .map(|crown| {
            let open = stage::open(stage, crown);

            serenity::CreateButton::new(format!("{CROWN}{owner}|{code}|{crown}"))
                .label(format!("{}{CROWN_GLYPH}", crown + 1))
                .style(if crown == shown { serenity::ButtonStyle::Success } else { serenity::ButtonStyle::Secondary })
                .disabled(!open)
        })
        .collect();

    vec![serenity::CreateActionRow::Buttons(buttons)]
}

struct Span {
    at: usize,
    total: usize,
    before: Option<(String, u8)>,
    after: Option<(String, u8)>,
}

fn crown_near(stage: &Stage, crown: u8) -> u8 {
    stage::crown(stage, Some(crown)).or_else(|_| stage::crown(stage, None)).unwrap_or(0)
}

fn span(library: &Library, found: &Staged<'_>, crown: u8) -> Option<Span> {
    let area = library.stage_area(found)?;
    let stages = library.map_stages(&area);
    let code = found.code();
    let at = stages.iter().position(|held| held.code() == code)?;
    let target = |held: &Staged<'_>| (held.code(), crown_near(held.stage, crown));

    (stages.len() > 1).then(|| Span { at, total: stages.len(), before: at.checked_sub(1).and_then(|before| stages.get(before)).map(target), after: stages.get(at + 1).map(target) })
}

fn turn_row(owner: u64, code: &str, crown: u8, span: &Span) -> serenity::CreateActionRow {
    let step = |target: Option<&(String, u8)>, side: &str, label: &str| {
        let custom = target.map_or_else(|| format!("{ATLAS}{owner}|{side}"), |(code, crown)| format!("{CROWN}{owner}|{code}|{crown}"));

        serenity::CreateButton::new(custom).label(label).style(serenity::ButtonStyle::Secondary).disabled(target.is_none())
    };
    let place = serenity::CreateButton::new(format!("{ATLAS}{owner}|{code}|{crown}")).label(format!("{} / {}", span.at + 1, span.total)).style(serenity::ButtonStyle::Secondary);

    serenity::CreateActionRow::Buttons(vec![step(span.before.as_ref(), "first", "\u{25c0}"), place, step(span.after.as_ref(), "last", "\u{25b6}")])
}

fn stage_rows(owner: u64, library: &Library, found: &Staged<'_>, crown: u8) -> Vec<serenity::CreateActionRow> {
    let code = found.code();
    let mut rows = crown_rows(owner, &code, found.stage, crown);

    rows.extend(span(library, found, crown).map(|span| turn_row(owner, &code, crown, &span)));
    rows
}

fn fold_label(crowned: bool, paged: bool) -> Option<&'static str> {
    match (crowned, paged) {
        (true, true) => Some("Change Stage or Crown"),
        (true, false) => Some("Change Crown"),
        (false, true) => Some("Change Stage"),
        (false, false) => None,
    }
}

fn stage_face(owner: u64, library: &Library, found: &Staged<'_>, crown: u8, buttons: Buttons) -> Vec<serenity::CreateActionRow> {
    match buttons {
        Buttons::Interactive => stage_rows(owner, library, found, crown),
        Buttons::Dormant => fold_label(found.stage.max_crowns > 1, span(library, found, crown).is_some()).map_or_else(Vec::new, |label| folded(format!("{UNFOLD}{owner}|{}|{crown}", found.code()), label)),
        Buttons::Off => Vec::new(),
    }
}

async fn staged(data: &Data, library: Arc<Library>, owner: u64, prose: Prose, code: &str, asked: Option<u8>, buttons: Buttons) -> Result<(Post, Option<Topic>), Error> {
    let Some(found) = library.stage(code) else {
        return Ok((Post::text(prose::NO_STAGE.said(prose)), None));
    };
    let topic = Topic::Stage(found.code());
    let crown = match stage::crown(found.stage, asked) {
        Ok(crown) => crown,
        Err(trouble) => return Ok((Post::text(trouble.told(prose)), None)),
    };
    let rows = stage_face(owner, &library, &found, crown, buttons);
    let drawn = {
        let (library, cache, code) = (Arc::clone(&library), Arc::clone(&data.cache), code.to_owned());

        blocking(data, move || stage::pages(&library, &cache, &code, crown)).await?
    };

    Ok(match drawn {
        Ok(pages) if pages.iter().map(|(bytes, _)| bytes.len()).sum::<usize>() > UPLOAD_LIMIT => (Post::text(prose::STAGE_TOO_BIG.said(prose)), None),
        Ok(pages) => (Post::files(pages).rows(rows), Some(topic)),
        Err(trouble) => {
            if let Some(reason) = trouble.unexpected() {
                error!(code, "A stage could not be drawn: {}", reason);
            }

            (Post::text(trouble.told(prose)), None)
        }
    })
}

async fn send_stage(voice: Voice<'_>, library: Arc<Library>, code: String, asked: Option<u8>, buttons: Buttons) -> Result<Option<Topic>, Error> {
    let (post, topic) = staged(voice.data(), library, voice.user().get(), voice.prose(), &code, asked, buttons).await?;

    voice.post(post).await.map(|_| topic)
}

pub(super) async fn serve_stage(voice: Voice<'_>, request: Request) -> Result<(), Error> {
    let prefs = voice.data().book.get(voice.user().get());

    voice.working().await?;

    let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prefs.prose)).await;
    };
    let Some((_, code)) = sought(voice, &library, &prefs, Scope::Only(Kind::Stage), &request, &prose::NO_STAGE).await? else { return Ok(()) };

    send_stage(voice, Arc::clone(&library), code, request.crowns.map(|crowns| crowns.saturating_sub(1)), buttons(request.buttons(), &prefs)).await.map(|served| counted(voice, served))
}

fn pressed(rest: &str) -> Option<(u64, &str, u8)> {
    let mut parts = rest.splitn(3, '|');

    Some((parts.next()?.parse().ok()?, parts.next()?, parts.next()?.parse().ok()?))
}

pub(super) async fn on_crown(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let Some((owner, code, crown)) = pressed(rest) else { return Ok(()) };

    if press.user.id.get() != owner {
        return refuse(ctx, press, data).await;
    }

    let voice = Voice::Press(ctx, press, data);

    press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    let Some((_guard, library)) = open(data, &data.book.get(owner).language).await? else {
        return Ok(());
    };

    send_stage(voice, library, code.to_owned(), Some(crown), Buttons::Interactive).await.map(|_| ())
}

pub(super) async fn on_unfold(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let Some((owner, code, crown)) = pressed(rest) else { return Ok(()) };

    if press.user.id.get() != owner {
        return refuse(ctx, press, data).await;
    }

    press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    let Some((_guard, library)) = open(data, &data.book.get(owner).language).await? else {
        return Ok(());
    };
    let Some(found) = library.stage(code) else { return Ok(()) };

    press.edit_response(ctx, serenity::EditInteractionResponse::new().components(stage_rows(owner, &library, &found, crown))).await?;
    Ok(())
}

pub(super) async fn on_atlas(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let Some((owner, code, crown)) = pressed(rest) else { return Ok(()) };

    if press.user.id.get() != owner {
        return refuse(ctx, press, data).await;
    }

    press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    let prefs = data.book.get(owner);
    let Some((_guard, library)) = open(data, &prefs.language).await? else {
        return Ok(());
    };
    let Some(found) = library.stage(code) else { return Ok(()) };
    let Some(area) = library.stage_area(&found) else { return Ok(()) };
    let held = found.code();
    let at = library.map_stages(&area).iter().position(|stage| stage.code() == held).unwrap_or(0);
    let key = jumps(data).keep(owner, press.token.clone(), crown);
    let Ok(post) = chart(owner, &library, &area.code(), at / SEARCH_SHOWN, &format!("{HOP}{key:x}"), "", prefs.prose) else { return Ok(()) };
    let asked = serenity::CreateInteractionResponseFollowup::new().content(post.text).components(post.rows).ephemeral(true);

    let sent = press.create_followup(ctx, asked).await?;

    retiring(ctx, &press.token, sent.id, JUMP_LIFE, prose::PICKER_GONE.said(prefs.prose).to_owned());
    Ok(())
}

pub(super) async fn hopped(voice: Voice<'_>, route: &str, code: &str) -> Result<(), Error> {
    let Voice::Press(ctx, press, data) = voice else { return Ok(()) };
    let owner = press.user.id.get();
    let held = route.strip_prefix(HOP).and_then(|key| u64::from_str_radix(key, 16).ok()).and_then(|key| jumps(data).find(key, owner));
    let Some((token, crown)) = held else {
        return voice.say(prose::PICKER_GONE.said(voice.prose())).await;
    };
    let prefs = data.book.get(owner);
    let Some((_guard, library)) = open(data, &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prefs.prose)).await;
    };
    let asked = library.stage(code).map(|found| crown_near(found.stage, crown));
    let (post, topic) = staged(data, Arc::clone(&library), owner, prefs.prose, code, asked, Buttons::Interactive).await?;

    post.edit().execute(&ctx.http, &token).await?;
    press.delete_response(ctx).await?;
    counted(voice, topic);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::discord::backgrounds::BACKDROP;

    use super::*;

    // A stage with several crowns gets one button each, numbered with the crown symbol, and the one shown is marked.
    #[test]
    fn crown_buttons_follow_the_stage() {
        let rows = |stage: &Stage, shown: u8| serde_json::to_value(crown_rows(7, "N000-00", stage, shown)).unwrap();
        let open = Stage { max_crowns: 4, target_crowns: -1, ..Stage::default() };
        let fixed = Stage { max_crowns: 3, target_crowns: 2, ..Stage::default() };
        let buttons = rows(&open, 1);
        let held = buttons[0]["components"].as_array().unwrap();

        assert_eq!(held.iter().map(|button| button["label"].as_str().unwrap()).collect::<Vec<_>>(), ["1\u{1F732}", "2\u{1F732}", "3\u{1F732}", "4\u{1F732}"]);
        assert_eq!(held[1]["custom_id"], "crown|7|N000-00|1");
        assert_eq!(held.iter().map(|button| button["style"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 3, 2, 2], "the crown shown is the green one");
        assert_eq!(rows(&fixed, 2)[0]["components"].as_array().unwrap().iter().map(|button| button["disabled"].as_bool().unwrap_or(false)).collect::<Vec<_>>(), [true, true, false]);
        assert!(rows(&Stage { max_crowns: 1, ..Stage::default() }, 0).as_array().unwrap().is_empty());
    }

    // The arrows are crown presses on the neighbors, so walking a map needs no handler of its
    // own, and the count in the middle is the one button that asks which stage.
    #[test]
    fn the_stage_row_walks_to_the_neighbors_and_asks_in_the_middle() {
        let held = |row: serenity::CreateActionRow| serde_json::to_value(row).unwrap()["components"].as_array().unwrap().clone();
        let middle = held(turn_row(7, "N000-01", 2, &Span { at: 1, total: 48, before: Some(("N000-00".to_owned(), 2)), after: Some(("N000-02".to_owned(), 0)) }));

        assert_eq!(middle.iter().map(|button| button["label"].as_str().unwrap()).collect::<Vec<_>>(), ["\u{25c0}", "2 / 48", "\u{25b6}"]);
        assert_eq!(middle.iter().map(|button| button["custom_id"].as_str().unwrap()).collect::<Vec<_>>(), ["crown|7|N000-00|2", "atlas|7|N000-01|2", "crown|7|N000-02|0"]);
        assert_eq!(pressed("7|N000-01|2"), Some((7, "N000-01", 2)));

        let first = held(turn_row(7, "N000-00", 0, &Span { at: 0, total: 2, before: None, after: Some(("N000-01".to_owned(), 0)) }));

        assert_eq!(first.iter().map(|button| button["disabled"].as_bool().unwrap_or(false)).collect::<Vec<_>>(), [true, false, false]);
        assert!(pressed(first[0]["custom_id"].as_str().unwrap().strip_prefix(ATLAS).unwrap()).is_none(), "the dead end is never read as a stage");
    }

    // A neighbor that lacks the crown on screen falls to its lowest open one.
    #[test]
    fn a_neighbor_keeps_the_crown_when_it_has_it() {
        let open = Stage { max_crowns: 4, target_crowns: -1, ..Stage::default() };
        let fixed = Stage { max_crowns: 3, target_crowns: 2, ..Stage::default() };

        assert_eq!((crown_near(&open, 3), crown_near(&fixed, 0), crown_near(&Stage { max_crowns: 1, ..Stage::default() }, 3)), (3, 2, 0));
    }

    // The folded button says what it opens, and there is none when there is nothing to open.
    #[test]
    fn the_folded_button_names_what_it_opens() {
        assert_eq!([fold_label(true, true), fold_label(true, false), fold_label(false, true), fold_label(false, false)], [Some("Change Stage or Crown"), Some("Change Crown"), Some("Change Stage"), None]);
    }

    // A picker opened before a restart must not find a newer one's message.
    #[test]
    fn a_stage_picker_only_finds_its_own_message() {
        let mut held = Jumps::new(5);
        let key = held.keep(7, "token".to_owned(), 2);

        assert_eq!(held.find(key, 7), Some(("token".to_owned(), 2)));
        assert_eq!(held.find(key, 8), None, "nobody else's press reaches it");
        assert_eq!(held.find(key + 1, 7), None);
        assert!(Jumps::new(6).keep(7, String::new(), 0) > key);
    }

    // The pick list's own limits: twenty-four stages and Abort make Discord's twenty-five options.
    #[test]
    fn a_stage_list_page_fits_one_menu() {
        assert_eq!(SEARCH_SHOWN + 1, 25);
        assert!(format!("{}|Space009-47i|-c 4", Kind::Stage.tag()).len() <= VALUE_LIMIT);
        assert!(format!("{CHART}{}|{BACKDROP}|Space009i|{JUMP}99|-x webp -d 1920x1080 -o -200 100 -e 12345", u64::MAX).len() <= VALUE_LIMIT, "a page button carries a full set of background flags");
    }
}
