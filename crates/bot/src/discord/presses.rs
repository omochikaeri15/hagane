use poise::serenity_prelude as serenity;

use crate::people::whitelist;
use crate::prose;
use crate::request::{grammar, talents};

use super::{Data, Error, open};
use super::admin::{ROSTER, ROSTER_JUMP, on_roster, on_roster_jump};
use super::aliases::{ALIAS_JUMP, SET_ALIAS, on_alias_add, on_alias_jump};
use super::encodes::{HALT, on_halt};
use super::help::{HELP, HOME, canonical, help_page, help_rows, section_of};
use super::lists::{SEEK, SEEK_JUMP, list_pages, list_rows, lists, on_seek};
use super::panels::{Board, DIAL, Dialed, followed, on_dial, open_panel, panels};
use super::popular::{POPULAR, on_rank};
use super::prefix::prefix_of;
use super::search::{FIND, on_found};
use super::settings::{OPEN_SETTINGS, SETTINGS_PAGES, SET_JUMP, SET_PREFIX, on_prefix, on_setting, settings_view};
use super::sounds::{THEME_PRESS, on_theme};
use super::stages::{ATLAS, CHART, CHART_JUMP, CROWN, UNFOLD, chart, chart_pages, on_atlas, on_chart, on_crown, on_unfold};
use super::statblocks::{CARD_ASK, CARD_OPEN, CARD_SET, CARD_VERSUS, Card, LEVEL_LIMIT, MAGNIFICATION_HINT, SHEET_OPEN, Sheet, card_rows, on_level, percents, recarded, redrawn, sheet_rows};
use super::talents::{ORB_PART, on_panel_talents};
use super::versus::on_search;
use super::voice::touched;

pub(super) fn field_of(form: &serenity::ModalInteraction, id: &str) -> String {
    form.data
        .components
        .iter()
        .flat_map(|row| row.components.iter())
        .find_map(|component| match component {
            serenity::ActionRowComponent::InputText(input) if input.custom_id == id => input.value.clone(),
            _ => None,
        })
        .map(|value| value.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

pub(super) async fn refuse(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data) -> Result<(), Error> {
    let notice = serenity::CreateInteractionResponseMessage::new().content(prose::NOT_YOURS.said(data.book.prose(press.user.id.get()))).ephemeral(true);

    press.create_response(ctx, serenity::CreateInteractionResponse::Message(notice)).await?;
    Ok(())
}

pub(super) async fn on_press(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data) -> Result<(), Error> {
    let custom = press.data.custom_id.as_str();

    if let Some(rest) = custom.strip_prefix(HALT) {
        return on_halt(ctx, press, data, rest).await;
    }

    if custom == OPEN_SETTINGS {
        let owner = press.user.id.get();
        let (embed, rows) = settings_view(owner, &data.book.get(owner), 0);
        let private = serenity::CreateInteractionResponseMessage::new().embed(embed).components(rows).ephemeral(true);

        press.create_response(ctx, serenity::CreateInteractionResponse::Message(private)).await?;
        return Ok(());
    }

    if let Some(rest) = custom.strip_prefix("set|") {
        return on_setting(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(DIAL) {
        return on_dial(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(FIND) {
        return on_found(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(CROWN) {
        return on_crown(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(UNFOLD) {
        return on_unfold(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(ATLAS) {
        return on_atlas(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(THEME_PRESS) {
        return on_theme(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(POPULAR) {
        return on_rank(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(ROSTER) {
        return on_roster(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(CHART) {
        return on_chart(ctx, press, data, rest).await;
    }

    if let Some(rest) = custom.strip_prefix(SEEK) {
        return on_seek(ctx, press, data, rest).await;
    }

    if let Some((owner, page)) = custom.strip_prefix(HELP).and_then(|rest| rest.split_once('|')) {
        if owner.parse::<u64>().ok() != Some(press.user.id.get()) {
            return refuse(ctx, press, data).await;
        }

        let serenity::ComponentInteractionDataKind::StringSelect { values } = &press.data.kind else { return Ok(()) };
        let Some(picked) = values.first().map(String::as_str) else { return Ok(()) };
        let (page, section) = if page.is_empty() { (picked, "") } else { (page, picked) };
        let admin = whitelist::admin(press.user.id.get());
        let page = canonical(page, admin).unwrap_or(HOME);
        let section = section_of(page, section);
        let turned = serenity::CreateInteractionResponseMessage::new().embed(help_page(page, section, &prefix_of(data, press.user.id.get()), data.book.prose(press.user.id.get()), admin)).components(help_rows(press.user.id.get(), page, section));

        press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;
        return Ok(());
    }

    if let Some((tag, card)) = Card::read(custom) {
        if press.user.id.get() != card.owner {
            return refuse(ctx, press, data).await;
        }

        if tag == CARD_VERSUS {
            return open_panel(ctx, press, data, Dialed::Card(card), Board::Versus).await;
        }

        if tag == CARD_OPEN {
            press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;
            press.edit_response(ctx, serenity::EditInteractionResponse::new().components(card_rows(&card))).await?;
            return Ok(());
        }

        if tag == CARD_ASK {
            let mut input = serenity::CreateInputText::new(serenity::InputTextStyle::Short, "Magnification (empty goes back to 100%)", "magnification").placeholder(MAGNIFICATION_HINT).max_length(LEVEL_LIMIT).required(false);

            if let Some(held) = card.magnification {
                input = input.value(percents(held));
            }

            let modal = serenity::CreateModal::new(card.turned(CARD_SET, card.page), "Magnification").components(vec![serenity::CreateActionRow::InputText(input)]);

            press.create_response(ctx, serenity::CreateInteractionResponse::Modal(modal)).await?;
            return Ok(());
        }

        press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

        if let Some(edit) = recarded(data, &card).await? {
            panels(data).follow(press.message.id.get(), &Dialed::Card(card));
            press.edit_response(ctx, edit).await?;
        }

        return Ok(());
    }

    let Some((tag, sheet)) = Sheet::read(custom) else { return Ok(()) };

    if press.user.id.get() != sheet.owner {
        return refuse(ctx, press, data).await;
    }

    match tag {
        "sb" | "sp" => {
            press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

            if let Some(edit) = redrawn(data, &sheet).await? {
                panels(data).follow(press.message.id.get(), &Dialed::Sheet(sheet));
                press.edit_response(ctx, edit).await?;
            }

            Ok(())
        }
        SHEET_OPEN => {
            press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

            let Some((_guard, library)) = open(data, &data.book.get(sheet.owner).language).await? else { return Ok(()) };

            press.edit_response(ctx, serenity::EditInteractionResponse::new().components(sheet_rows(&library, &sheet))).await?;
            Ok(())
        }
        "st" => open_panel(ctx, press, data, Dialed::Sheet(sheet), Board::Talents(0)).await,
        "sx" => open_panel(ctx, press, data, Dialed::Sheet(sheet), Board::Versus).await,
        "sl" => {
            let prefs = data.book.get(sheet.owner);
            let Some((_guard, library)) = open(data, &prefs.language).await? else { return Ok(()) };
            let Some(cat) = library.cat(sheet.id) else { return Ok(()) };
            let mut input = serenity::CreateInputText::new(serenity::InputTextStyle::Short, "Level (empty goes back to automatic)", "level").placeholder(library.level_for(cat, sheet.form, sheet.talents.as_deref().and_then(talents::decoded).as_ref())).max_length(LEVEL_LIMIT).required(false);

            if let Some(level) = sheet.level.as_deref() {
                input = input.value(level);
            }

            let modal = serenity::CreateModal::new(sheet.custom("sv", sheet.form), "Level").components(vec![serenity::CreateActionRow::InputText(input)]);

            press.create_response(ctx, serenity::CreateInteractionResponse::Modal(modal)).await?;
            Ok(())
        }
        _ => Ok(()),
    }
}

pub(super) fn typed(form: &serenity::ModalInteraction) -> String {
    form.data
        .components
        .iter()
        .flat_map(|row| row.components.iter())
        .find_map(|component| match component {
            serenity::ActionRowComponent::InputText(input) => input.value.clone(),
            _ => None,
        })
        .unwrap_or_default()
}

pub(super) async fn on_modal(ctx: &serenity::Context, form: &serenity::ModalInteraction, data: &Data) -> Result<(), Error> {
    if form.data.custom_id == SET_PREFIX {
        return on_prefix(ctx, form, data).await;
    }

    if form.data.custom_id == SET_ALIAS {
        return on_alias_add(ctx, form, data).await;
    }

    if let Some(rest) = form.data.custom_id.strip_prefix(DIAL) {
        if rest.split_once('|').is_some_and(|(_, part)| part.starts_with(ORB_PART)) {
            return on_panel_talents(ctx, form, data, rest).await;
        }

        return on_search(ctx, form, data, rest).await;
    }

    if let Some(rest) = form.data.custom_id.strip_prefix(ALIAS_JUMP) {
        return on_alias_jump(ctx, form, data, rest).await;
    }

    if let Some(rest) = form.data.custom_id.strip_prefix(ROSTER_JUMP) {
        return on_roster_jump(ctx, form, data, rest).await;
    }

    if let Some(rest) = form.data.custom_id.strip_prefix(SEEK_JUMP) {
        let owner = form.user.id.get();
        let (token, shown) = rest.split_once('|').map_or((None, None), |(token, shown)| (u64::from_str_radix(token, 16).ok(), shown.parse::<usize>().ok()));
        let held = token.and_then(|token| lists(data).find(token, owner));
        let (Some(token), Some(shown), Some(choices)) = (token, shown, held) else {
            let gone = serenity::CreateInteractionResponseMessage::new().content(prose::LIST_GONE.said(data.book.prose(owner))).ephemeral(true);

            form.create_response(ctx, serenity::CreateInteractionResponse::Message(gone)).await?;
            return Ok(());
        };

        touched(data, form.message.as_ref().map(|message| message.id), &form.token);
        let asked = typed(form).trim().parse::<usize>().ok().map_or(shown, |page| page.clamp(1, list_pages(&choices)) - 1);
        let turned = serenity::CreateInteractionResponseMessage::new().components(list_rows(owner, Some(token), &choices, asked));

        form.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;
        return Ok(());
    }

    if let Some(rest) = form.data.custom_id.strip_prefix(CHART_JUMP) {
        let mut parts = rest.splitn(4, '|');
        let (Some(route), Some(code), Some(shown), Some(tail)) = (parts.next(), parts.next(), parts.next().and_then(|shown| shown.parse::<usize>().ok()), parts.next()) else { return Ok(()) };
        let owner = form.user.id.get();
        let prefs = data.book.get(owner);
        let Some((_guard, library)) = open(data, &prefs.language).await? else { return Ok(()) };
        let pages = chart_pages(&library, code).unwrap_or(1);
        let asked = typed(form).trim().parse::<usize>().ok().map_or(shown, |page| page.clamp(1, pages) - 1);
        let Ok(post) = chart(owner, &library, code, asked, route, tail, prefs.prose) else { return Ok(()) };

        touched(data, form.message.as_ref().map(|message| message.id), &form.token);
        let turned = serenity::CreateInteractionResponseMessage::new().content(post.text).components(post.rows);

        form.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;
        return Ok(());
    }

    if let Some(shown) = form.data.custom_id.strip_prefix(SET_JUMP) {
        let owner = form.user.id.get();
        let asked = typed(form).trim().parse::<usize>().ok().map(|page| page.clamp(1, SETTINGS_PAGES) - 1);
        let (embed, rows) = settings_view(owner, &data.book.get(owner), asked.or_else(|| shown.parse().ok()).unwrap_or(0));
        let turned = serenity::CreateInteractionResponseMessage::new().embed(embed).components(rows);

        form.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;
        return Ok(());
    }

    if let Some((_, mut card)) = Card::read(&form.data.custom_id).filter(|(tag, card)| *tag == CARD_SET && card.owner == form.user.id.get()) {
        let typed: String = typed(form).split_whitespace().collect();
        let asked = grammar::magnification_of(&typed);

        if !typed.is_empty() && asked.is_none() {
            let notice = serenity::CreateInteractionResponseMessage::new().content(prose::NOT_A_PERCENT.said(data.book.prose(card.owner))).ephemeral(true);

            form.create_response(ctx, serenity::CreateInteractionResponse::Message(notice)).await?;
            return Ok(());
        }

        form.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;
        card.magnification = asked;

        if let Some(edit) = recarded(data, &card).await? {
            followed(data, form, Dialed::Card(card));
            form.edit_response(ctx, edit).await?;
        }

        return Ok(());
    }

    let Some((tag, mut sheet)) = Sheet::read(&form.data.custom_id) else { return Ok(()) };

    if form.user.id.get() != sheet.owner {
        return Ok(());
    }

    let typed = typed(form);

    match tag {
        "sv" => return on_level(ctx, form, data, sheet, &typed).await,
        "sm" => {}
        _ => return Ok(()),
    }

    let prefs = data.book.get(sheet.owner);
    let Some((_guard, library)) = open(data, &prefs.language).await? else { return Ok(()) };
    let Some(cat) = library.cat(sheet.id) else { return Ok(()) };
    let words: Vec<&str> = typed.split_whitespace().collect();

    form.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    sheet.talents = if words.is_empty() {
        None
    } else {
        match talents::levels(&library, cat, &grammar::talents_of(&words)) {
            Ok(levels) => talents::encoded(&levels, cat.talent_data.as_ref().map_or(0, |held| held.groups.len())),
            Err(trouble) => {
                let notice = serenity::CreateInteractionResponseFollowup::new().content(format!("{}\n{}", trouble.told(prefs.prose), talents::listed(&library, cat, None))).ephemeral(true);

                form.create_followup(ctx, notice).await?;
                return Ok(());
            }
        }
    };

    if let Some(edit) = redrawn(data, &sheet).await? {
        followed(data, form, Dialed::Sheet(sheet));
        form.edit_response(ctx, edit).await?;
    }

    Ok(())
}
