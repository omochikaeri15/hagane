use std::sync::Arc;

use poise::serenity_prelude as serenity;
use tracing::error;

use foundry::domains::cat::level;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::systems::combat::lens::Lens;
use foundry::systems::combat::registry::Magnification;

use crate::export::statblock;
use crate::library::Library;
use crate::people::prefs::{Buttons, FORMS};
use crate::prose::{self, Prose, Trouble};
use crate::request::{orbs, talents};
use crate::request::grammar::{self, Page, Versus};
use crate::store::cache::Cache;
use crate::store::demand::{Subject, Topic};

use super::{Data, Error, blocking, counted, open};
use super::panels::{Dialed, followed};
use super::units::TRUE_FORM;
use super::voice::{Post, Voice};
use super::widgets::{folded, lit, pick};

pub(super) const MAGNIFICATION_HINT: &str = "400% or 400%/200%";
pub(super) const CARD_PAGE: &str = "ep";
pub(super) const CARD_ASK: &str = "em";
pub(super) const CARD_SET: &str = "ev";
pub(super) const CARD_VERSUS: &str = "ex";
pub(super) const CARD_OPEN: &str = "eo";
pub(super) const SHEET_OPEN: &str = "so";
pub(super) const BUILD: &str = "Build";
pub(super) const LEVEL_LIMIT: u16 = 12;
pub(super) const WHOLE: i32 = 100;
const CROWNED: char = 'x';

#[derive(Clone)]
pub(super) struct Sheet {
    pub(super) owner: u64,
    pub(super) id: u32,
    pub(super) form: usize,
    pub(super) level: Option<String>,
    pub(super) talents: Option<String>,
    pub(super) page: Page,
    pub(super) versus: Versus,
    pub(super) lens: Lens,
    pub(super) orbs: Vec<Option<u32>>,
}

impl Sheet {
    pub(super) fn custom(&self, tag: &str, form: usize) -> String {
        self.turned(tag, form, self.page)
    }

    pub(super) fn turned(&self, tag: &str, form: usize, page: Page) -> String {
        format!("{tag}|{}|{}|{}|{}|{}|{}|{:x}|{}|{}", self.owner, self.id, form, self.level.as_deref().unwrap_or_default(), self.talents.as_deref().unwrap_or("-"), page.tag(), self.versus.bits(), grammar::lens_tag(self.lens), orbs::tag(&self.orbs))
    }

    pub(super) fn read(custom: &str) -> Option<(&str, Self)> {
        let mut parts = custom.split('|');
        let tag = parts.next()?;
        let owner = parts.next()?.parse().ok()?;
        let id = parts.next()?.parse().ok()?;
        let form = parts.next()?.parse().ok()?;
        let level = Some(parts.next()?).filter(|level| !level.is_empty()).map(str::to_owned);
        let talents = Some(parts.next()?).filter(|levels| *levels != "-").map(str::to_owned);
        let page = Page::tagged(parts.next()?)?;
        let versus = Versus::from_bits(u32::from_str_radix(parts.next()?, 16).ok()?);
        let lens = grammar::lens_tagged(parts.next()?)?;
        let orbs = orbs::tagged(parts.next()?);

        Some((tag, Self { owner, id, form, level, talents, page, versus, lens, orbs }))
    }
}

#[derive(Clone)]
pub(super) struct Card {
    pub(super) owner: u64,
    pub(super) id: u32,
    pub(super) page: Page,
    pub(super) magnification: Option<(i32, i32)>,
    pub(super) crown: i32,
    pub(super) lens: Lens,
}

impl Card {
    const TAGS: [&'static str; 5] = [CARD_PAGE, CARD_ASK, CARD_SET, CARD_VERSUS, CARD_OPEN];

    pub(super) fn turned(&self, tag: &str, page: Page) -> String {
        let crowned = if self.crown == WHOLE { String::new() } else { format!("{CROWNED}{}", self.crown) };

        format!("{tag}|{}|{}|{}|{}{crowned}|{}", self.owner, self.id, page.tag(), self.magnification.map(percents).unwrap_or_default(), grammar::lens_tag(self.lens))
    }

    pub(super) fn read(custom: &str) -> Option<(&str, Self)> {
        let mut parts = custom.split('|');
        let tag = parts.next().filter(|tag| Self::TAGS.contains(tag))?;
        let owner = parts.next()?.parse().ok()?;
        let id = parts.next()?.parse().ok()?;
        let page = Page::tagged(parts.next()?)?;
        let strength = parts.next()?;
        let (percents, crown) = strength.split_once(CROWNED).map_or((strength, WHOLE), |(percents, crown)| (percents, crown.parse().unwrap_or(WHOLE)));
        let magnification = grammar::magnification_of(percents);
        let lens = grammar::lens_tagged(parts.next()?)?;

        Some((tag, Self { owner, id, page, magnification, crown, lens }))
    }
}

pub(super) fn percents((hitpoints, attack): (i32, i32)) -> String {
    if hitpoints == attack { format!("{hitpoints}%") } else { format!("{hitpoints}%/{attack}%") }
}

pub(super) fn sheet_level(library: &Library, cat: &CatEntry, sheet: &Sheet) -> i32 {
    let caps = cat.unitbuy.level_caps();
    let levels = sheet.talents.as_deref().and_then(talents::decoded);
    let shown = sheet.level.as_deref().map_or_else(|| library.level_for(cat, sheet.form, levels.as_ref()), |level| level::capped(level, caps));

    level::total(&shown, caps)
}

pub(super) fn top_level(cat: &CatEntry) -> Option<String> {
    cat.unitbuy.level_caps().map(|(top, extra)| if extra == 0 { top.to_string() } else { format!("{top}+{extra}") })
}

pub(super) fn peak(library: &Library, enemy: &EnemyEntry) -> (Option<(i32, i32)>, i32) {
    library.peaks.of(enemy.id).map_or((None, WHOLE), |peak| {
        let folded = peak.folded(&enemy.stats);

        (Some((folded.hitpoints, folded.attack)), folded.crown)
    })
}

pub(super) fn talented(cat: &CatEntry, form: usize) -> bool {
    cat.talent_data.is_some() && form >= TRUE_FORM
}

pub(super) fn sheet_png(library: &Library, cache: &Cache, sheet: &Sheet) -> Result<(Vec<u8>, String), Trouble> {
    let cat = library.cat(sheet.id).ok_or(Trouble::NoCat)?;
    let id = cat.id_str(sheet.form);

    if sheet.page == Page::Details {
        return Ok((statblock::cat_details(library, cache, cat, sheet.form)?, format!("{id}.details.png")));
    }

    let caps = cat.unitbuy.level_caps();
    let levels = sheet.talents.as_deref().and_then(talents::decoded);
    let shown = sheet.level.as_deref().map_or_else(|| library.level_for(cat, sheet.form, levels.as_ref()), |level| level::capped(level, caps));
    let total = level::total(&shown, caps);
    let worn = statblock::worn(library, cat, sheet.form, total, &sheet.orbs);
    let asked = statblock::Shown { cat, form: sheet.form, level: total, level_input: &shown, talents: levels.as_ref(), orbs: &worn };

    match sheet.page {
        Page::Graph => Ok((statblock::cat_graph(library, cache, asked, sheet.versus, sheet.lens)?, format!("{id}.graph.png"))),
        Page::Talents => Ok((statblock::talents(library, cache, asked)?, format!("{id}.talents.png"))),
        _ => Ok((statblock::cat(library, cache, asked, sheet.versus, sheet.lens)?, format!("{id}.png"))),
    }
}

pub(super) fn card_png(library: &Library, cache: &Cache, card: &Card) -> Result<(Vec<u8>, String), Trouble> {
    let enemy = library.enemy(card.id).ok_or(Trouble::NoEnemy)?;
    let id = enemy.id_str();

    let plain = Magnification::default();
    let (hitpoints, attack) = card.magnification.unwrap_or((plain.hitpoints, plain.attack));
    let magnification = Magnification { hitpoints, attack, crown: card.crown };

    match card.page {
        Page::Details => Ok((statblock::enemy_details(library, cache, enemy)?, format!("{id}.details.png"))),
        Page::Graph => Ok((statblock::enemy_graph(library, cache, enemy, magnification, card.lens)?, format!("{id}.graph.png"))),
        _ => Ok((statblock::enemy(library, cache, enemy, magnification, card.lens)?, format!("{id}.png"))),
    }
}

pub(super) fn card_rows(card: &Card) -> Vec<serenity::CreateActionRow> {
    let turn = |page: Page, label: &str| pick(card.page == page, card.turned(CARD_PAGE, page), label);
    let pages = vec![turn(Page::Stats, "Stats"), turn(Page::Graph, "Graph"), turn(Page::Details, "Details")];
    let tuning = vec![
        serenity::CreateButton::new(card.turned(CARD_ASK, card.page)).label("Magnification").style(lit(card.magnification.is_some())),
        serenity::CreateButton::new(card.turned(CARD_VERSUS, card.page)).label("Versus").style(lit(card.lens.versus)),
    ];

    vec![serenity::CreateActionRow::Buttons(pages), serenity::CreateActionRow::Buttons(tuning)]
}

pub(super) fn sheet_rows(library: &Library, sheet: &Sheet) -> Vec<serenity::CreateActionRow> {
    let Some(cat) = library.cat(sheet.id) else {
        return Vec::new();
    };
    let forms = (0..FORMS.len()).map(|form| {
        let page = if sheet.page == Page::Talents && !talented(cat, form) { Page::Stats } else { sheet.page };

        pick(form == sheet.form, sheet.turned("sb", form, page), FORMS[form]).disabled(!cat.forms[form])
    }).collect();

    let turn = |page: Page, label: &str| pick(sheet.page == page, sheet.turned("sp", sheet.form, page), label);
    let gifted = talented(cat, sheet.form);
    let pages = vec![turn(Page::Stats, "Stats"), turn(Page::Graph, "Graph"), turn(Page::Talents, "Talents").disabled(!gifted), turn(Page::Details, "Details")];
    let tuning = vec![
        serenity::CreateButton::new(sheet.custom("sl", sheet.form)).label("Level").style(lit(sheet.level.is_some())),
        serenity::CreateButton::new(sheet.custom("st", sheet.form)).label(BUILD).style(lit(sheet.talents.is_some())).disabled(!gifted),
        serenity::CreateButton::new(sheet.custom("sx", sheet.form)).label("Versus").style(lit(sheet.lens.versus)),
    ];

    vec![serenity::CreateActionRow::Buttons(forms), serenity::CreateActionRow::Buttons(pages), serenity::CreateActionRow::Buttons(tuning)]
}

pub(super) fn card_face(card: &Card, buttons: Buttons) -> Vec<serenity::CreateActionRow> {
    match buttons {
        Buttons::Interactive => card_rows(card),
        Buttons::Dormant => folded(card.turned(CARD_OPEN, card.page)),
        Buttons::Off => Vec::new(),
    }
}

pub(super) fn sheet_face(library: &Library, sheet: &Sheet, buttons: Buttons) -> Vec<serenity::CreateActionRow> {
    match buttons {
        Buttons::Interactive => sheet_rows(library, sheet),
        Buttons::Dormant => folded(sheet.custom(SHEET_OPEN, sheet.form)),
        Buttons::Off => Vec::new(),
    }
}

pub(super) async fn send_sheet(voice: Voice<'_>, library: Arc<Library>, sheet: Sheet, buttons: Buttons) -> Result<(), Error> {
    let rendered = {
        let (library, sheet) = (Arc::clone(&library), sheet.clone());

        let cache = Arc::clone(&voice.data().cache);

        blocking(voice.data(), move || sheet_png(&library, &cache, &sheet)).await?
    };

    match rendered {
        Ok((bytes, name)) => {
            voice.post(Post::file(bytes, name).rows(sheet_face(&library, &sheet, buttons))).await?;
            counted(voice, Some(Topic::Statblock(Subject::Cat(sheet.id, sheet.form))));

            Ok(())
        }
        Err(trouble) => voice.say(trouble.told(voice.prose())).await,
    }
}

pub(super) async fn send_card(voice: Voice<'_>, library: Arc<Library>, card: Card, buttons: Buttons) -> Result<(), Error> {
    let rendered = {
        let (library, card, cache) = (Arc::clone(&library), card.clone(), Arc::clone(&voice.data().cache));

        blocking(voice.data(), move || card_png(&library, &cache, &card)).await?
    };

    match rendered {
        Ok((bytes, name)) => {
            voice.post(Post::file(bytes, name).rows(card_face(&card, buttons))).await?;
            counted(voice, Some(Topic::Statblock(Subject::Enemy(card.id))));

            Ok(())
        }
        Err(trouble) => voice.say(trouble.told(voice.prose())).await,
    }
}

pub(super) async fn on_level(ctx: &serenity::Context, form: &serenity::ModalInteraction, data: &Data, mut sheet: Sheet, typed: &str) -> Result<(), Error> {
    let typed: String = typed.split_whitespace().collect();
    let level = grammar::level_of(&typed);

    if !typed.is_empty() && level.is_none() {
        let notice = serenity::CreateInteractionResponseMessage::new().content(prose::NOT_A_LEVEL.said(data.book.prose(sheet.owner))).ephemeral(true);

        form.create_response(ctx, serenity::CreateInteractionResponse::Message(notice)).await?;
        return Ok(());
    }

    form.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;
    sheet.level = level;

    if let Some(edit) = redrawn(data, &sheet).await? {
        followed(data, form, Dialed::Sheet(sheet));
        form.edit_response(ctx, edit).await?;
    }

    Ok(())
}

pub(super) async fn redrawn(data: &Data, sheet: &Sheet) -> Result<Option<serenity::EditInteractionResponse>, Error> {
    let prefs = data.book.get(sheet.owner);
    let Some((_guard, library)) = open(data, &prefs.language).await? else { return Ok(None) };
    let rendered = {
        let (library, sheet) = (Arc::clone(&library), sheet.clone());

        let cache = Arc::clone(&data.cache);

        blocking(data, move || sheet_png(&library, &cache, &sheet)).await?
    };

    match rendered {
        Ok((bytes, name)) => {
            let attachments = serenity::EditAttachments::new().add(serenity::CreateAttachment::bytes(bytes, name));

            Ok(Some(serenity::EditInteractionResponse::new().attachments(attachments).components(sheet_rows(&library, sheet))))
        }
        Err(reason) => {
            error!(cat = sheet.id, "A statblock could not be redrawn: {}", reason.told(Prose::Human));
            Ok(None)
        }
    }
}

pub(super) async fn recarded(data: &Data, card: &Card) -> Result<Option<serenity::EditInteractionResponse>, Error> {
    let prefs = data.book.get(card.owner);
    let Some((_guard, library)) = open(data, &prefs.language).await? else { return Ok(None) };
    let rendered = {
        let (library, card, cache) = (Arc::clone(&library), card.clone(), Arc::clone(&data.cache));

        blocking(data, move || card_png(&library, &cache, &card)).await?
    };

    match rendered {
        Ok((bytes, name)) => {
            let attachments = serenity::EditAttachments::new().add(serenity::CreateAttachment::bytes(bytes, name));

            Ok(Some(serenity::EditInteractionResponse::new().attachments(attachments).components(card_rows(card))))
        }
        Err(reason) => {
            error!(enemy = card.id, "A statblock could not be redrawn: {}", reason.told(Prose::Human));
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use codex::combat::{Foe, Hits, Mode as Gauge, Switch, Switches};

    use super::*;

    #[test]
    fn a_sheet_survives_its_button_id() {
        let sheet = Sheet { owner: 1, id: 25, form: 2, level: Some("50+70".to_owned()), talents: Some("10.0.5".to_owned()), page: Page::Talents, versus: Versus { foe: Foe::from_bits(0b1001), aimed: true }, lens: Lens { mode: Gauge::Maximum, hits: Hits::Only(1), switches: Switches::default().set(Switch::Strengthen, true).set(Switch::Wave, false), spirit: Switches::default().set(Switch::Weaken, true), versus: true }, orbs: vec![Some(0xa3), None] };
        let custom = sheet.custom("sb", 3);
        let (tag, read) = Sheet::read(&custom).unwrap();

        assert_eq!(tag, "sb");
        assert_eq!((read.owner, read.id, read.form, read.level.as_deref(), read.talents.as_deref(), read.page), (1, 25, 3, Some("50+70"), Some("10.0.5"), Page::Talents));
        assert_eq!((read.versus, read.lens), (sheet.versus, sheet.lens));
        assert_eq!(read.orbs, sheet.orbs, "the orbs come back slot for slot");
        assert!(custom.len() <= 100);

        let widest = Sheet { owner: u64::MAX, id: 9999, level: Some("999+999".to_owned()), talents: Some("10.10.10.10.10.10.10.10.10.10".to_owned()), versus: Versus { foe: Foe::from_bits(u16::MAX), aimed: true }, orbs: vec![Some(0xfff), Some(0xfff)], ..sheet.clone() };

        assert!(widest.custom("sb", 3).len() <= 100);

        let automatic = Sheet { level: None, talents: None, ..sheet };
        let (_, read) = Sheet::read(&automatic.custom("sl", 3)).unwrap();

        assert_eq!((read.level, read.talents), (None, None), "no level means the automatic one, and it stays that way through a button");
    }

    // The folded button has to carry the whole statblock, or opening it would lose the
    // level, talents and matchup the picture was drawn with.
    #[test]
    fn the_customize_button_opens_the_same_statblock() {
        let ids = |rows: Vec<serenity::CreateActionRow>| -> Vec<(String, u64)> {
            let rows = serde_json::to_value(rows).unwrap();

            rows.as_array().unwrap().iter().flat_map(|row| row["components"].as_array().unwrap().clone()).map(|button| (button["custom_id"].as_str().unwrap().to_owned(), button["style"].as_u64().unwrap())).collect()
        };
        let card = Card { owner: 7, id: 763, page: Page::Details, magnification: Some((400, 200)), crown: WHOLE, lens: Lens::default() };
        let folded = ids(card_face(&card, Buttons::Dormant));

        assert_eq!(folded.len(), 1, "one button, not two rows");
        assert_eq!(folded[0].1, 1, "the blue one");

        let (tag, read) = Card::read(&folded[0].0).unwrap();

        assert_eq!((tag, read.owner, read.id, read.page, read.magnification), (CARD_OPEN, 7, 763, Page::Details, Some((400, 200))));
        assert_eq!(ids(card_face(&card, Buttons::Interactive)).len(), 5);
        assert!(card_face(&card, Buttons::Off).is_empty());

        let sheet = Sheet { owner: u64::MAX, id: 9999, form: 3, level: Some("999+999".to_owned()), talents: Some("10.10.10.10.10.10.10.10.10.10".to_owned()), page: Page::Talents, versus: Versus::default(), lens: Lens::default(), orbs: vec![Some(0xfff), Some(0xfff)] };
        let custom = sheet.custom(SHEET_OPEN, sheet.form);
        let (tag, read) = Sheet::read(&custom).unwrap();

        assert_eq!((tag, read.id, read.form, read.level.as_deref(), read.page), (SHEET_OPEN, 9999, 3, Some("999+999"), Page::Talents));
        assert!(custom.len() <= 100);
    }

    #[test]
    fn a_card_survives_its_button_id() {
        let card = Card { owner: u64::MAX, id: 763, page: Page::Details, magnification: Some((400, 200)), crown: WHOLE, lens: Lens { mode: Gauge::Base, hits: Hits::All, ..Lens::default() } };
        let custom = card.turned(CARD_SET, Page::Stats);
        let (tag, read) = Card::read(&custom).unwrap();

        assert_eq!((tag, read.owner, read.id, read.page, read.magnification, read.lens), (CARD_SET, u64::MAX, 763, Page::Stats, Some((400, 200)), card.lens));
        assert!(custom.len() <= 100);
        assert_eq!(Card::read(&Card { magnification: None, ..card }.turned(CARD_PAGE, Page::Details)).map(|(_, read)| read.magnification), Some(None));
        let crowned = Card { crown: 150, ..card.clone() };

        assert_eq!(Card::read(&crowned.turned(CARD_SET, Page::Stats)).map(|(_, read)| (read.magnification, read.crown)), Some((Some((400, 200)), 150)), "a peak that does not fold keeps its crown");
        assert!(Card::read("sb|1|25|2|50|-|s").is_none(), "a cat's button is never read as an enemy's");
        assert!(Sheet::read(&custom).is_none(), "and an enemy's is never read as a cat's");
    }
}
