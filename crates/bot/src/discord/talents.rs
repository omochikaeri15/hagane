use poise::serenity_prelude as serenity;

use crate::library::Library;
use crate::request::{grammar, talents};
use crate::request::orbs::{self, Bench};

use super::{Data, Error, open};
use super::panels::{Board, DIAL, Dialed, Opened, dialed_stats, panels, redial};
use super::presses::typed;
use super::statblocks::{Sheet, sheet_level, talented};

pub(super) const ORB_PART: char = 'o';
const SELECT_ROOM: usize = 25;
const NO_ORB: &str = "None";
const TALENT_HINT: &str = "all, standard, ultra, none, 10 10 5, or Attack Buff 5";

pub(super) fn orb_page(part: &str) -> usize {
    part.chars().nth(1).and_then(|digit| digit.to_digit(10)).map_or(0, |page| page as usize)
}

pub(super) fn talents_rows(key: u64, library: &Library, sheet: &Sheet, page: usize) -> Vec<serenity::CreateActionRow> {
    let custom = |slot: usize, op: char| format!("{DIAL}{key:x}|{ORB_PART}{slot}{op}");
    let Some(cat) = library.cat(sheet.id) else { return Vec::new() };
    let bench = Bench::of(library, cat, sheet.form, sheet_level(library, cat, sheet));
    let held = sheet.orbs.get(page).copied().flatten();
    let mut top = vec![serenity::CreateButton::new(custom(page, 'm')).label("Click to Change Talents").style(serenity::ButtonStyle::Primary).disabled(!talented(cat, sheet.form))];

    for (slot, open) in bench.doors.iter().enumerate() {
        let style = if slot == page { serenity::ButtonStyle::Success } else { serenity::ButtonStyle::Secondary };

        top.push(serenity::CreateButton::new(custom(slot, 'p')).label(format!("Orb {}", slot + 1)).style(style).disabled(!*open));
    }

    if !bench.doors.is_empty() {
        top.push(serenity::CreateButton::new(custom(page, 'x')).label("Remove Orb").style(serenity::ButtonStyle::Danger).disabled(held.is_none()));
    }

    let mut rows = vec![serenity::CreateActionRow::Buttons(top)];

    if !bench.doors.get(page).copied().unwrap_or(false) {
        return rows;
    }

    let kind = held.and_then(|orb| bench.kind(orb));
    let shut = |op: char| {
        let options = vec![serenity::CreateSelectMenuOption::new(NO_ORB, NO_ORB)];

        serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(custom(page, op), serenity::CreateSelectMenuKind::String { options }).placeholder(NO_ORB).disabled(true))
    };
    let aims = kind.map_or_else(Vec::new, |kind| bench.aims(kind.content));

    rows.push(match kind.and_then(|kind| kind.attribute).filter(|_| !aims.is_empty()) {
        Some(aimed) => {
            let options = aims.iter().take(SELECT_ROOM).map(|attribute| serenity::CreateSelectMenuOption::new(Bench::trait_label(library, *attribute), attribute.to_string()).default_selection(*attribute == aimed)).collect();

            serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(custom(page, 't'), serenity::CreateSelectMenuKind::String { options }).placeholder("Trait"))
        }
        None => shut('t'),
    });

    let offered = bench.offered();

    for (chunk, op) in offered.chunks(SELECT_ROOM).zip(['e', 'f']) {
        let options = chunk.iter().map(|content| serenity::CreateSelectMenuOption::new(bench.effect_label(*content), content.to_string()).default_selection(kind.is_some_and(|kind| kind.content == *content))).collect();

        rows.push(serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(custom(page, op), serenity::CreateSelectMenuKind::String { options }).placeholder("Effect")));
    }

    let grades = kind.map_or_else(Vec::new, |kind| bench.grades(kind));
    let grade = held.and_then(|orb| bench.grade(orb));

    rows.push(if grades.is_empty() {
        shut('g')
    } else {
        let options = grades.iter().map(|held| serenity::CreateSelectMenuOption::new(orbs::grade_label(*held), held.to_string()).default_selection(Some(*held) == grade)).collect();

        serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(custom(page, 'g'), serenity::CreateSelectMenuKind::String { options }).placeholder("Grade"))
    });

    rows
}

pub(super) async fn on_orbs(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, opened: Opened, page: usize, part: &str) -> Result<(), Error> {
    let prefs = data.book.get(press.user.id.get());
    let Opened { key, token, message, dialed, seat } = opened;
    let Dialed::Sheet(mut sheet) = dialed else { return Ok(()) };
    let op = part.chars().nth(2).unwrap_or_default();

    if op == 'm' {
        let current = sheet.talents.as_deref().map(|levels| levels.replace('.', " ")).unwrap_or_default();
        let input = serenity::CreateInputText::new(serenity::InputTextStyle::Short, "Talent levels (none or empty turns them off)", "levels").placeholder(TALENT_HINT).value(current).required(false);
        let modal = serenity::CreateModal::new(format!("{DIAL}{key:x}|{ORB_PART}{page}n"), "Talents").components(vec![serenity::CreateActionRow::InputText(input)]);

        press.create_response(ctx, serenity::CreateInteractionResponse::Modal(modal)).await?;
        return Ok(());
    }

    let Some((guard, library)) = open(data, &prefs.language).await? else { return Ok(()) };
    let Some(cat) = library.cat(sheet.id) else { return Ok(()) };
    let bench = Bench::of(&library, cat, sheet.form, sheet_level(&library, cat, &sheet));
    let picked = match &press.data.kind {
        serenity::ComponentInteractionDataKind::StringSelect { values } => values.first().and_then(|value| value.parse::<i64>().ok()),
        _ => None,
    };
    let held = sheet.orbs.get(page).copied().flatten();
    let changed = match (op, picked) {
        ('x', _) => Some(None),
        ('t', Some(attribute)) => Some(bench.with_trait(held, i32::try_from(attribute).unwrap_or_default())),
        ('e' | 'f', Some(content)) => Some(bench.with_effect(held, i32::try_from(content).unwrap_or_default())),
        ('g', Some(grade)) => Some(bench.with_grade(held, usize::try_from(grade).unwrap_or_default())),
        _ => None,
    };

    if let Some(orb) = changed {
        if sheet.orbs.len() <= page {
            sheet.orbs.resize(bench.doors.len().max(page + 1), None);
        }

        sheet.orbs[page] = orb;
    }

    let dialed = Dialed::Sheet(sheet);
    let Some(stats) = dialed_stats(&library, &dialed) else { return Ok(()) };
    let board = Board::Talents(page);
    let turned = serenity::CreateInteractionResponseMessage::new().content(board.said(prefs.prose, seat, None)).components(board.rows(key, &dialed, &stats, &library, seat));

    drop(guard);
    press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;

    if changed.is_some() && !redial(ctx, data, &Opened { key, token, message, dialed, seat }).await? {
        let gone = serenity::EditInteractionResponse::new().content(board.gone(prefs.prose, false)).components(Vec::new());

        press.edit_response(ctx, gone).await?;
    }

    Ok(())
}

pub(super) async fn on_panel_talents(ctx: &serenity::Context, form: &serenity::ModalInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let owner = form.user.id.get();
    let prefs = data.book.get(owner);
    let (key, part) = rest.split_once('|').unwrap_or((rest, ""));
    let page = orb_page(part);
    let board = Board::Talents(page);
    let notice = |text: String| serenity::CreateInteractionResponse::Message(serenity::CreateInteractionResponseMessage::new().content(text).ephemeral(true));
    let Some(Opened { key, token, message, dialed, seat }) = panels(data).find(key, owner) else {
        form.create_response(ctx, notice(board.gone(prefs.prose, false))).await?;
        return Ok(());
    };
    let Dialed::Sheet(mut sheet) = dialed else { return Ok(()) };
    let Some((guard, library)) = open(data, &prefs.language).await? else { return Ok(()) };
    let Some(cat) = library.cat(sheet.id) else { return Ok(()) };
    let typed = typed(form);
    let words: Vec<&str> = typed.split_whitespace().collect();

    sheet.talents = if words.is_empty() {
        None
    } else {
        match talents::levels(&library, cat, &grammar::talents_of(&words)) {
            Ok(levels) => talents::encoded(&levels, cat.talent_data.as_ref().map_or(0, |held| held.groups.len())),
            Err(trouble) => {
                let told = format!("{}\n{}", trouble.told(prefs.prose), talents::listed(&library, cat, None));

                drop(guard);
                form.create_response(ctx, notice(told)).await?;
                return Ok(());
            }
        }
    };

    let dialed = Dialed::Sheet(sheet);
    let Some(stats) = dialed_stats(&library, &dialed) else { return Ok(()) };
    let turned = serenity::CreateInteractionResponseMessage::new().content(board.said(prefs.prose, seat, None)).components(board.rows(key, &dialed, &stats, &library, seat));

    drop(guard);
    form.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;

    if !redial(ctx, data, &Opened { key, token, message, dialed, seat }).await? {
        let gone = serenity::EditInteractionResponse::new().content(board.gone(prefs.prose, false)).components(Vec::new());

        form.edit_response(ctx, gone).await?;
    }

    Ok(())
}
