use std::sync::Arc;

use poise::serenity_prelude as serenity;
use tracing::error;

use foundry::domains::stage::Stage;

use crate::export::stage;
use crate::library::Library;
use crate::prose::{self, Line, Prose};
use crate::request::grammar::{self, Kind, Request};
use crate::request::lookup::{self, CROWN_GLYPH};
use crate::store::demand::Topic;

use super::{Data, Error, UPLOAD_LIMIT, blocking, counted, open};
use super::lists::{ABORT, OPTION_LIMIT, SEARCH_SHOWN, VALUE_LIMIT};
use super::presses::refuse;
use super::search::{FIND, Scope, sought};
use super::units::interactive;
use super::voice::{Post, Voice, expiring, touched};
use super::widgets::{JUMP, page_box, pager};

pub(super) const CROWN: &str = "crown|";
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

async fn send_stage(voice: Voice<'_>, library: Arc<Library>, code: String, asked: Option<u8>, interactive: bool) -> Result<Option<Topic>, Error> {
    let prose = voice.prose();
    let Some(found) = library.stage(&code) else {
        return voice.say(prose::NO_STAGE.said(prose)).await.map(|()| None);
    };
    let topic = Topic::Stage(found.code());
    let crown = match stage::crown(found.stage, asked) {
        Ok(crown) => crown,
        Err(trouble) => return voice.say(trouble.told(prose)).await.map(|()| None),
    };
    let rows = if interactive { crown_rows(voice.user().get(), &code, found.stage, crown) } else { Vec::new() };
    let drawn = {
        let (library, cache, code) = (Arc::clone(&library), Arc::clone(&voice.data().cache), code.clone());

        blocking(voice.data(), move || stage::pages(&library, &cache, &code, crown)).await?
    };

    match drawn {
        Ok(pages) if pages.iter().map(|(bytes, _)| bytes.len()).sum::<usize>() > UPLOAD_LIMIT => voice.say(prose::STAGE_TOO_BIG.said(prose)).await.map(|()| None),
        Ok(pages) => voice.post(Post::files(pages).rows(rows)).await.map(|_| Some(topic)),
        Err(trouble) => {
            if let Some(reason) = trouble.unexpected() {
                error!(code, "A stage could not be drawn: {}", reason);
            }

            voice.say(trouble.told(prose)).await.map(|()| None)
        }
    }
}

pub(super) async fn serve_stage(voice: Voice<'_>, request: Request) -> Result<(), Error> {
    let prefs = voice.data().book.get(voice.user().get());

    voice.working().await?;

    let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
        return voice.say(prose::WARMING.said(prefs.prose)).await;
    };
    let Some((_, code)) = sought(voice, &library, &prefs, Scope::Only(Kind::Stage), &request, &prose::NO_STAGE).await? else { return Ok(()) };

    send_stage(voice, Arc::clone(&library), code, request.crowns.map(|crowns| crowns.saturating_sub(1)), interactive(request.buttons(), &prefs)).await.map(|served| counted(voice, served))
}

pub(super) async fn on_crown(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let mut parts = rest.splitn(3, '|');
    let owner = parts.next().and_then(|owner| owner.parse::<u64>().ok());
    let (Some(owner), Some(code), Some(crown)) = (owner, parts.next(), parts.next().and_then(|crown| crown.parse::<u8>().ok())) else { return Ok(()) };

    if press.user.id.get() != owner {
        return refuse(ctx, press, data).await;
    }

    let voice = Voice::Press(ctx, press, data);

    press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    let Some((_guard, library)) = open(data, &data.book.get(owner).language).await? else {
        return Ok(());
    };

    send_stage(voice, library, code.to_owned(), Some(crown), true).await.map(|_| ())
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

    // The pick list's own limits: twenty-four stages and Abort make Discord's twenty-five options.
    #[test]
    fn a_stage_list_page_fits_one_menu() {
        assert_eq!(SEARCH_SHOWN + 1, 25);
        assert!(format!("{}|Space009-47i|-c 4", Kind::Stage.tag()).len() <= VALUE_LIMIT);
        assert!(format!("{CHART}{}|{BACKDROP}|Space009i|{JUMP}99|-x webp -d 1920x1080 -o -200 100 -e 12345", u64::MAX).len() <= VALUE_LIMIT, "a page button carries a full set of background flags");
    }
}
