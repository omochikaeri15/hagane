use std::sync::Arc;

use poise::serenity_prelude as serenity;

use codex::combat::{Entity, Foe, Worn};
use foundry::domains::cat::orbs as foundry_orbs;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::systems::combat::lens::{self as combat_lens, Lens};
use foundry::systems::combat::registry::get_display_def;

use crate::prose;
use crate::library::Library;
use crate::people::prefs::Buttons;
use crate::request::fuzzy;
use crate::request::alias::{Aliases, Target};
use crate::request::grammar::{self, Kind, Lookup, Versus};
use crate::store::demand::Topic;

use super::{Data, Error, blocking, counted, open};
use super::panels::{Board, DIAL, Dialed, Opened, Seat, dialed_spirit, dialed_stats, panels, public, redial};
use super::presses::typed;
use super::settings::BLANK;
use super::statblocks::{card_face, card_png, sheet_face, sheet_png};
use super::voice::{Post, Voice, expiring, touched, waits};

pub(super) const ENEMY_HINT: &str = "teacher bear, 12-e, or an alias";
const PANEL_PICKS: usize = 25;
const SPIRIT_LABEL: &str = "Conjure: ";
const ORB_LABEL: &str = "Orb: ";
pub(super) const ENEMY_LIMIT: u16 = 100;

pub(super) fn orb_names(library: &Library) -> impl Fn(&Worn) -> String + '_ {
    let titles = foundry_orbs::Titles::load(&library.vault.vfs);
    let list = library.vault.vds.cats.orbs(&library.vault.vfs);

    move |worn: &Worn| list.get(worn.id as usize).map_or_else(|| format!("Orb {}", worn.slot + 1), |orb| titles.title(library.context().names, orb))
}

pub(super) fn versus_rows(key: u64, dialed: &Dialed, stats: &Entity, spirit: Option<&Entity>, named: &dyn Fn(&Worn) -> String, seat: Seat, found: &[&EnemyEntry]) -> Vec<serenity::CreateActionRow> {
    let custom = |part: &str| format!("{DIAL}{key:x}|{part}");
    let lens = dialed.lens();
    let versus = dialed.versus();
    let mut top = Vec::new();

    if let Dialed::Sheet(_) = dialed {
        top.push(serenity::CreateButton::new(custom("e")).label("Search for Enemy").style(serenity::ButtonStyle::Secondary));
    }

    match seat {
        Seat::Public(_) => {
            if !top.is_empty() {
                top.push(serenity::CreateButton::new(custom("-")).label(BLANK).style(serenity::ButtonStyle::Secondary).disabled(true));
            }

            top.push(serenity::CreateButton::new(custom("d")).label("Done").style(serenity::ButtonStyle::Primary));
        }
        Seat::Private => {
            let style = if lens.versus { serenity::ButtonStyle::Primary } else { serenity::ButtonStyle::Secondary };

            top.push(serenity::CreateButton::new(custom("b")).label(combat_lens::block_label(lens.versus)).style(style));
        }
    }

    let mut rows = vec![serenity::CreateActionRow::Buttons(top)];

    if let Dialed::Sheet(_) = dialed {
        let picks = if found.is_empty() {
            let aimed = serenity::CreateSelectMenuOption::new("Targets", grammar::TARGETS).description("Every trait this cat has something for, but Metal").default_selection(versus.aimed);
            let traits = Foe::LABELS.into_iter().map(|label| serenity::CreateSelectMenuOption::new(get_display_def(label).name, grammar::trait_word(label)).default_selection(versus.foe.has(label)));
            let options: Vec<serenity::CreateSelectMenuOption> = std::iter::once(aimed).chain(traits).collect();
            let most = u8::try_from(options.len()).unwrap_or(u8::MAX);

            serenity::CreateSelectMenu::new(custom("v"), serenity::CreateSelectMenuKind::String { options }).placeholder("No traits").min_values(0).max_values(most)
        } else {
            let options = found.iter().map(|enemy| serenity::CreateSelectMenuOption::new(enemy.display_name(), enemy.id.to_string()).description(enemy.id_str())).collect();

            serenity::CreateSelectMenu::new(custom("p"), serenity::CreateSelectMenuKind::String { options }).placeholder("Pick an enemy")
        };

        rows.push(serenity::CreateActionRow::SelectMenu(picks));
    }

    let shown = combat_lens::shown_hits(stats, lens.hits);
    let hits = combat_lens::hit_choices(stats).into_iter().map(|hits| serenity::CreateSelectMenuOption::new(combat_lens::hits_label(hits), grammar::hits_word(hits)).default_selection(hits == shown)).collect();
    let modes = combat_lens::MODES.into_iter().map(|mode| serenity::CreateSelectMenuOption::new(combat_lens::mode_label(mode), grammar::gauge_word(mode)).default_selection(mode == lens.mode)).collect();

    rows.push(serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(custom("h"), serenity::CreateSelectMenuKind::String { options: hits }).disabled(!combat_lens::picks_hits(stats))));
    rows.push(serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(custom("m"), serenity::CreateSelectMenuKind::String { options: modes })));

    let foe = versus.against(stats);
    let held = combat_lens::held_switches(stats, foe);
    let toggles = foundry_orbs::toggles(&stats.orbs);
    let lent = spirit.map_or_else(Vec::new, |spirit| combat_lens::held_switches(spirit, foe));

    if !held.is_empty() || !toggles.is_empty() || !lent.is_empty() {
        let options: Vec<serenity::CreateSelectMenuOption> = held
            .iter()
            .map(|(switch, identity)| serenity::CreateSelectMenuOption::new(get_display_def(*identity).name, grammar::switch_word(*switch)).default_selection(lens.switches.lit(*switch, lens.mode)))
            .chain(toggles.iter().map(|(switch, worn)| serenity::CreateSelectMenuOption::new(format!("{ORB_LABEL}{}", named(worn)), grammar::switch_word(*switch)).default_selection(worn.toggled(lens.switches, lens.mode))))
            .chain(lent.iter().map(|(switch, identity)| serenity::CreateSelectMenuOption::new(format!("{SPIRIT_LABEL}{}", get_display_def(*identity).name), grammar::spirit_word(*switch)).default_selection(lens.spirit.lit(*switch, lens.mode))))
            .collect();
        let most = u8::try_from(options.len()).unwrap_or(u8::MAX);

        rows.push(serenity::CreateActionRow::SelectMenu(serenity::CreateSelectMenu::new(custom("s"), serenity::CreateSelectMenuKind::String { options }).placeholder("Nothing counted").min_values(0).max_values(most)));
    }

    rows
}

pub(super) async fn ask_versus(voice: Voice<'_>, library: &Library, dialed: Dialed, buttons: Buttons) -> Result<(), Error> {
    let Some(stats) = dialed_stats(library, &dialed) else {
        return voice.say(prose::FAILED.said(voice.prose())).await;
    };
    let seat = Seat::Public(buttons);
    let key = panels(voice.data()).keep(voice.user().get(), 0, String::new(), dialed.clone(), seat);
    let rows = Board::Versus.rows(key, &dialed, &stats, library, seat);
    let posted = voice.post(Post::text(Board::Versus.said(voice.prose(), seat, None)).rows(rows)).await?;

    expiring(voice, &posted).await;
    Ok(())
}

pub(super) async fn settle(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, opened: Opened, buttons: Buttons) -> Result<(), Error> {
    press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;
    panels(data).forget(opened.key);
    waits(data).remove(&press.message.id.get());

    let prefs = data.book.get(press.user.id.get());
    let Some((_guard, library)) = open(data, &prefs.language).await? else { return Ok(()) };
    let dialed = opened.dialed.clone().with(Lens { versus: true, ..opened.dialed.lens() });
    let rendered = {
        let (library, dialed, cache) = (Arc::clone(&library), dialed.clone(), Arc::clone(&data.cache));

        blocking(data, move || match &dialed {
            Dialed::Sheet(sheet) => sheet_png(&library, &cache, sheet),
            Dialed::Card(card) => card_png(&library, &cache, card),
        })
        .await?
    };
    let served = rendered.is_ok().then(|| Topic::Statblock(dialed.subject()));
    let post = match rendered {
        Ok((bytes, name)) => {
            let rows = match &dialed {
                Dialed::Sheet(sheet) => sheet_face(&library, sheet, buttons),
                Dialed::Card(card) => card_face(card, buttons),
            };

            Post::file(bytes, name).rows(rows)
        }
        Err(trouble) => Post::text(trouble.told(prefs.prose)),
    };

    press.edit_response(ctx, post.edit()).await?;
    counted(Voice::Press(ctx, press, data), served);
    Ok(())
}

enum Foes<'a> {
    Nothing,
    One(&'a EnemyEntry),
    Several(Vec<&'a EnemyEntry>),
}

fn foes_like<'a>(library: &'a Library, aliases: &Aliases, typed: &str) -> Foes<'a> {
    let direct = grammar::enemy_number(typed).and_then(|id| library.enemy(id)).or_else(|| aliased(library, aliases, typed)).or_else(|| library.enemy_named(typed));

    if let Some(enemy) = direct {
        return Foes::One(enemy);
    }

    let found = library.search_enemies(typed, fuzzy::CLOSENESS);
    let best = found.first().map(|(_, score)| *score);

    match (found.first(), found.iter().filter(|(_, score)| Some(*score) == best).count()) {
        (None, _) => Foes::Nothing,
        (Some((enemy, _)), 1) => Foes::One(enemy),
        _ => Foes::Several(found.into_iter().take(PANEL_PICKS).map(|(enemy, _)| enemy).collect()),
    }
}

pub(super) async fn on_search(ctx: &serenity::Context, form: &serenity::ModalInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let owner = form.user.id.get();
    let prefs = data.book.get(owner);
    let notice = |text: String| serenity::CreateInteractionResponse::Message(serenity::CreateInteractionResponseMessage::new().content(text).ephemeral(true));
    let shown = form.message.as_deref().is_some_and(public);
    let found = panels(data).find(rest.split_once('|').map_or(rest, |(key, _)| key), owner);
    let Some(Opened { key, token, message, dialed, seat }) = found else {
        form.create_response(ctx, notice(Board::Versus.gone(prefs.prose, shown))).await?;
        return Ok(());
    };

    if let Seat::Public(_) = seat {
        touched(data, form.message.as_ref().map(|message| message.id), &form.token);
    }
    let Some((guard, library)) = open(data, &prefs.language).await? else {
        form.create_response(ctx, notice(prose::WARMING.said(prefs.prose).to_owned())).await?;
        return Ok(());
    };
    let typed = typed(form);
    let (picked, note, picks) = match foes_like(&library, &prefs.aliases, typed.trim()) {
        Foes::Nothing => {
            drop(guard);
            form.create_response(ctx, notice(prose::NO_ENEMY.said(prefs.prose).to_owned())).await?;
            return Ok(());
        }
        Foes::One(enemy) => (Some(dialed.clone().against(Versus { foe: Foe::of(&enemy.stats), aimed: false }).with(Lens { versus: true, ..dialed.lens() })), prose::VERSUS_FOUND.filled(prefs.prose, &[("enemy", &enemy.display_name())]), Vec::new()),
        Foes::Several(picks) => (None, prose::SEARCH_PICK.filled(prefs.prose, &[("name", typed.trim())]), picks),
    };
    let shown = picked.as_ref().unwrap_or(&dialed);
    let Some(stats) = dialed_stats(&library, shown) else { return Ok(()) };
    let turned = serenity::CreateInteractionResponseMessage::new().content(Board::Versus.said(prefs.prose, seat, Some(&note))).components(versus_rows(key, shown, &stats, dialed_spirit(&library, shown).as_ref(), &orb_names(&library), seat, &picks));

    drop(guard);
    form.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;

    let Some(dialed) = picked else { return Ok(()) };

    if !redial(ctx, data, &Opened { key, token, message, dialed, seat }).await? {
        let gone = serenity::EditInteractionResponse::new().content(Board::Versus.gone(prefs.prose, false)).components(Vec::new());

        form.edit_response(ctx, gone).await?;
    }

    Ok(())
}

fn aliased<'a>(library: &'a Library, aliases: &Aliases, name: &str) -> Option<&'a EnemyEntry> {
    match aliases.keyed(&fuzzy::normalized(name))? {
        Target::Typed(target) => library.enemy_named(target),
        Target::Known(Kind::Enemy, unit) | Target::Original(Kind::Enemy, unit) => unit.parse().ok().and_then(|id| library.enemy(id)),
        Target::Known(..) | Target::Original(..) => None,
    }
}

pub(super) fn foes<'a>(library: &'a Library, aliases: &'a Aliases) -> impl Fn(Lookup<'_>) -> Option<Foe> + 'a {
    move |lookup| {
        let found = match lookup {
            Lookup::Numbered(id) => library.enemy(id),
            Lookup::Named(name) => aliased(library, aliases, name).or_else(|| library.enemy_named(name)),
            Lookup::Close(name) => aliased(library, aliases, name).or_else(|| library.find_enemy(name)),
        };

        found.map(|enemy| Foe::of(&enemy.stats))
    }
}

#[cfg(test)]
mod tests {
    use crate::discord::statblocks::{CARD_ASK, CARD_PAGE, CARD_VERSUS, Card, Sheet, WHOLE};
    use crate::people::prefs::FORMS;
    use crate::request::grammar::Page;

    use super::*;

    // Discord refuses a message whose buttons share an ID, so every button of a panel has its own.
    #[test]
    fn panel_button_ids_never_repeat() {
        let card = Card { owner: 1, id: 2, page: Page::Stats, magnification: None, crown: WHOLE, lens: Lens::default() };
        let ids = [card.turned(CARD_PAGE, Page::Stats), card.turned(CARD_PAGE, Page::Graph), card.turned(CARD_PAGE, Page::Details), card.turned(CARD_ASK, card.page), card.turned(CARD_VERSUS, card.page)];

        for (at, id) in ids.iter().enumerate() {
            assert!(!ids[..at].contains(id), "{id} is used twice");
        }

        let sheet = Sheet { owner: 1, id: 25, form: 2, level: None, talents: None, page: Page::Stats, versus: Versus::default(), lens: Lens::default(), orbs: Vec::new() };
        let forms = (0..FORMS.len()).map(|form| sheet.turned("sb", form, sheet.page));
        let pages = [Page::Stats, Page::Graph, Page::Talents, Page::Details].into_iter().map(|page| sheet.turned("sp", sheet.form, page));
        let ids: Vec<String> = forms.chain(pages).chain([sheet.custom("sl", sheet.form), sheet.custom("st", sheet.form), sheet.custom("sx", sheet.form)]).collect();

        for (at, id) in ids.iter().enumerate() {
            assert!(!ids[..at].contains(id), "{id} is used twice");
        }
    }

    fn ids(rows: &serde_json::Value) -> Vec<String> {
        rows.as_array().unwrap().iter().flat_map(|row| row["components"].as_array().unwrap().iter().map(|part| part["custom_id"].as_str().unwrap().to_owned())).collect()
    }

    // The Versus panel offers every trait and reads each one back, inside Discord's 25-option limit, keeps to
    // Discord's five rows, and gives every part its own ID.
    #[test]
    fn the_versus_panel_offers_every_trait() {
        let every = Versus { foe: Foe::from_bits(u16::MAX), aimed: true };
        let sheet = Sheet { owner: 1, id: 25, form: 2, level: None, talents: None, page: Page::Stats, versus: every, lens: Lens::default(), orbs: Vec::new() };
        let striker = Entity { time_until_attack_1: 10, critical_chance: 10, attack_1_damage: 100, attack_1_abilities: 1, attack_count_total: -1, ..Entity::default() };
        let rows = serde_json::to_value(versus_rows(7, &Dialed::Sheet(sheet.clone()), &striker, None, &|_| String::new(), Seat::Private, &[])).unwrap();
        let picks = rows[1]["components"][0]["options"].as_array().unwrap();
        let values: Vec<String> = picks.iter().map(|pick| pick["value"].as_str().unwrap().to_owned()).collect();

        assert!(picks.len() <= 25 && picks.iter().all(|pick| pick["default"] == true));
        assert_eq!(grammar::versus_picked(&values), every);
        assert_eq!(rows.as_array().unwrap().len(), 5, "search, traits, hits, stats, and the switches");

        let ids = ids(&rows);

        for (at, id) in ids.iter().enumerate() {
            assert!(!ids[..at].contains(id), "{id} is used twice");
            assert!(matches!(Board::of(id.rsplit('|').next().unwrap()), Board::Versus));
        }
    }

    // The menu asked for in public carries Done, and an enemy's has no search or traits to show.
    #[test]
    fn the_public_menu_ends_with_done() {
        let sheet = Sheet { owner: 1, id: 25, form: 2, level: None, talents: None, page: Page::Stats, versus: Versus::default(), lens: Lens::default(), orbs: Vec::new() };
        let card = Card { owner: 1, id: 2, page: Page::Stats, magnification: None, crown: WHOLE, lens: Lens::default() };
        let asked = ids(&serde_json::to_value(versus_rows(7, &Dialed::Sheet(sheet), &Entity::default(), None, &|_| String::new(), Seat::Public(Buttons::Off), &[])).unwrap());
        let enemy = ids(&serde_json::to_value(versus_rows(7, &Dialed::Card(card), &Entity::default(), None, &|_| String::new(), Seat::Public(Buttons::Interactive), &[])).unwrap());
        let parts = |ids: &[String]| ids.iter().map(|id| id.rsplit('|').next().unwrap().to_owned()).collect::<Vec<_>>();

        assert_eq!(parts(&asked), ["e", "-", "d", "v", "h", "m"]);
        assert_eq!(parts(&enemy), ["d", "h", "m"]);
    }
}
