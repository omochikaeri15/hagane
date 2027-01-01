use std::collections::HashMap;
use std::sync::{MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use poise::serenity_prelude::{self as serenity, Builder};
use tracing::warn;

use codex::combat::{Entity, Foe, Switches};
use foundry::domains::cat::{level, orbs as foundry_orbs};
use foundry::systems::combat::lens::{self as combat_lens, Lens};

use crate::export::statblock;
use crate::library::Library;
use crate::people::prefs::Buttons;
use crate::prose::{self, Prose};
use crate::request::talents;
use crate::request::grammar::{self, Versus};
use crate::store::demand::Subject;

use super::{Data, Error, open};
use super::presses::refuse;
use super::statblocks::{BUILD, Card, Sheet, recarded, redrawn};
use super::talents::{ORB_PART, on_orbs, orb_page, talents_rows};
use super::versus::{ENEMY_HINT, ENEMY_LIMIT, orb_names, settle, versus_rows};
use super::voice::{retiring, touched};

pub(super) const DIAL: &str = "rv|";
const PANEL_LIFE: Duration = Duration::from_secs(14 * 60);

#[derive(Clone)]
pub(super) enum Dialed {
    Sheet(Sheet),
    Card(Card),
}

impl Dialed {
    pub(super) fn lens(&self) -> Lens {
        match self {
            Dialed::Sheet(sheet) => sheet.lens,
            Dialed::Card(card) => card.lens,
        }
    }

    pub(super) fn subject(&self) -> Subject {
        match self {
            Dialed::Sheet(sheet) => Subject::Cat(sheet.id, sheet.form),
            Dialed::Card(card) => Subject::Enemy(card.id),
        }
    }

    pub(super) fn versus(&self) -> Versus {
        match self {
            Dialed::Sheet(sheet) => sheet.versus,
            Dialed::Card(_) => Versus::default(),
        }
    }

    pub(super) fn with(self, lens: Lens) -> Self {
        match self {
            Dialed::Sheet(sheet) => Dialed::Sheet(Sheet { lens, ..sheet }),
            Dialed::Card(card) => Dialed::Card(Card { lens, ..card }),
        }
    }

    pub(super) fn against(self, versus: Versus) -> Self {
        match self {
            Dialed::Sheet(sheet) => Dialed::Sheet(Sheet { versus, ..sheet }),
            Dialed::Card(card) => Dialed::Card(card),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Seat {
    Private,
    Public(Buttons),
}

#[derive(Clone, Copy)]
pub(super) enum Board {
    Versus,
    Talents(usize),
}

impl Board {
    pub(super) fn of(part: &str) -> Self {
        match part {
            _ if part.starts_with(ORB_PART) => Board::Talents(orb_page(part)),
            _ => Board::Versus,
        }
    }

    pub(super) fn said(self, prose: Prose, seat: Seat, note: Option<&str>) -> String {
        let line = match (self, seat) {
            (Board::Versus, Seat::Public(_)) => &prose::VERSUS_ASK,
            (Board::Versus, Seat::Private) => &prose::VERSUS_PANEL,
            (Board::Talents(_), _) => &prose::TALENTS_PANEL,
        };

        note.map_or_else(|| line.said(prose).to_owned(), |note| format!("{}\n{note}", line.said(prose)))
    }

    pub(super) fn gone(self, prose: Prose, public: bool) -> String {
        let button = match self {
            Board::Versus => "Versus",
            Board::Talents(_) => BUILD,
        };

        if public { prose::MENU_GONE.said(prose).to_owned() } else { prose::PANEL_GONE.filled(prose, &[("button", button)]) }
    }

    pub(super) fn rows(self, key: u64, dialed: &Dialed, stats: &Entity, library: &Library, seat: Seat) -> Vec<serenity::CreateActionRow> {
        match (self, dialed) {
            (Board::Versus, _) => versus_rows(key, dialed, stats, dialed_spirit(library, dialed).as_ref(), &orb_names(library), seat, &[]),
            (Board::Talents(page), Dialed::Sheet(sheet)) => talents_rows(key, library, sheet, page),
            (Board::Talents(_), Dialed::Card(_)) => Vec::new(),
        }
    }
}

struct Panel {
    owner: u64,
    message: u64,
    token: String,
    dialed: Dialed,
    seat: Seat,
    due: Instant,
}

pub(super) struct Opened {
    pub(super) key: u64,
    pub(super) token: String,
    pub(super) message: u64,
    pub(super) dialed: Dialed,
    pub(super) seat: Seat,
}

#[derive(Default)]
pub(super) struct Panels {
    next: u64,
    held: HashMap<u64, Panel>,
}

impl Panels {
    pub(super) fn keep(&mut self, owner: u64, message: u64, token: String, dialed: Dialed, seat: Seat) -> u64 {
        let now = Instant::now();
        let key = self.next;

        self.held.retain(|_, panel| panel.due > now);
        self.next += 1;
        self.held.insert(key, Panel { owner, message, token, dialed, seat, due: now + PANEL_LIFE });
        key
    }

    pub(super) fn find(&self, key: &str, owner: u64) -> Option<Opened> {
        let key = u64::from_str_radix(key, 16).ok()?;

        self.held.get(&key).filter(|panel| panel.owner == owner && panel.due > Instant::now()).map(|panel| Opened { key, token: panel.token.clone(), message: panel.message, dialed: panel.dialed.clone(), seat: panel.seat })
    }

    fn foreign(&self, key: &str, owner: u64) -> bool {
        u64::from_str_radix(key, 16).ok().and_then(|key| self.held.get(&key)).is_some_and(|panel| panel.owner != owner)
    }

    fn store(&mut self, key: u64, dialed: &Dialed) {
        if let Some(panel) = self.held.get_mut(&key) {
            panel.dialed = dialed.clone();
            panel.due = Instant::now() + PANEL_LIFE;
        }
    }

    pub(super) fn forget(&mut self, key: u64) {
        self.held.remove(&key);
    }

    pub(super) fn follow(&mut self, message: u64, dialed: &Dialed) {
        for panel in self.held.values_mut().filter(|panel| panel.message == message && panel.seat == Seat::Private) {
            panel.dialed = dialed.clone();
        }
    }
}

pub(super) fn panels(data: &Data) -> MutexGuard<'_, Panels> {
    data.panels.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn dialed_stats(library: &Library, dialed: &Dialed) -> Option<Entity> {
    match dialed {
        Dialed::Card(card) => library.enemy(card.id).map(|enemy| enemy.stats.clone()),
        Dialed::Sheet(sheet) => sheet_stats(library, sheet, statblock::cat_stats),
    }
}

pub(super) fn dialed_spirit(library: &Library, dialed: &Dialed) -> Option<Entity> {
    match dialed {
        Dialed::Card(_) => None,
        Dialed::Sheet(sheet) => sheet_stats(library, sheet, statblock::spirit_stats),
    }
}

fn sheet_stats(library: &Library, sheet: &Sheet, read: fn(&Library, statblock::Shown<'_>) -> Option<Entity>) -> Option<Entity> {
    let cat = library.cat(sheet.id)?;
    let caps = cat.unitbuy.level_caps();
    let levels = sheet.talents.as_deref().and_then(talents::decoded);
    let shown = sheet.level.as_deref().map_or_else(|| library.level_for(cat, sheet.form, levels.as_ref()), |level| level::capped(level, caps));
    let total = level::total(&shown, caps);
    let worn = statblock::worn(library, cat, sheet.form, total, &sheet.orbs);

    read(library, statblock::Shown { cat, form: sheet.form, level: total, level_input: &shown, talents: levels.as_ref(), orbs: &worn })
}

pub(super) async fn open_panel(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, dialed: Dialed, board: Board) -> Result<(), Error> {
    press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    let owner = press.user.id.get();
    let prefs = data.book.get(owner);
    let Some((_guard, library)) = open(data, &prefs.language).await? else { return Ok(()) };
    let Some(stats) = dialed_stats(&library, &dialed) else { return Ok(()) };
    let key = panels(data).keep(owner, press.message.id.get(), press.token.clone(), dialed.clone(), Seat::Private);
    let panel = serenity::CreateInteractionResponseFollowup::new().content(board.said(prefs.prose, Seat::Private, None)).components(board.rows(key, &dialed, &stats, &library, Seat::Private)).ephemeral(true);

    let sent = press.create_followup(ctx, panel).await?;

    retiring(ctx, &press.token, sent.id, PANEL_LIFE, board.gone(prefs.prose, false));
    Ok(())
}

pub(super) async fn redial(ctx: &serenity::Context, data: &Data, opened: &Opened) -> Result<bool, Error> {
    if let Seat::Public(_) = opened.seat {
        panels(data).store(opened.key, &opened.dialed);
        return Ok(true);
    }

    panels(data).follow(opened.message, &opened.dialed);

    let edit = match &opened.dialed {
        Dialed::Sheet(sheet) => redrawn(data, sheet).await?,
        Dialed::Card(card) => recarded(data, card).await?,
    };
    let Some(edit) = edit else { return Ok(true) };

    if let Err(err) = edit.execute(&ctx.http, &opened.token).await {
        warn!(key = opened.key, "A panel could not redraw its statblock: {}", err);
        return Ok(false);
    }

    Ok(true)
}

pub(super) fn public(message: &serenity::Message) -> bool {
    !message.flags.is_some_and(|flags| flags.contains(serenity::MessageFlags::EPHEMERAL))
}

pub(super) async fn on_dial(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let owner = press.user.id.get();
    let prefs = data.book.get(owner);
    let (key, part) = rest.split_once('|').unwrap_or((rest, ""));
    let board = Board::of(part);

    if panels(data).foreign(key, owner) {
        return refuse(ctx, press, data).await;
    }

    let found = panels(data).find(key, owner);
    let Some(Opened { key, token, message, dialed, seat }) = found else {
        let gone = serenity::CreateInteractionResponseMessage::new().content(board.gone(prefs.prose, public(&press.message))).ephemeral(true);

        press.create_response(ctx, serenity::CreateInteractionResponse::Message(gone)).await?;
        return Ok(());
    };

    if let Board::Talents(page) = board {
        return on_orbs(ctx, press, data, Opened { key, token, message, dialed, seat }, page, part).await;
    }

    if let Seat::Public(_) = seat {
        touched(data, Some(press.message.id), &press.token);
    }

    if part == "e" {
        let input = serenity::CreateInputText::new(serenity::InputTextStyle::Short, "Name, ID, or alias", "enemy").placeholder(ENEMY_HINT).max_length(ENEMY_LIMIT);
        let modal = serenity::CreateModal::new(format!("{DIAL}{key:x}|f"), "Search for Enemy").components(vec![serenity::CreateActionRow::InputText(input)]);

        press.create_response(ctx, serenity::CreateInteractionResponse::Modal(modal)).await?;
        return Ok(());
    }

    if let ("d", Seat::Public(buttons)) = (part, seat) {
        return settle(ctx, press, data, Opened { key, token, message, dialed, seat }, buttons).await;
    }

    let values = match &press.data.kind {
        serenity::ComponentInteractionDataKind::StringSelect { values } => values.clone(),
        _ => Vec::new(),
    };
    let Some((guard, library)) = open(data, &prefs.language).await? else { return Ok(()) };
    let Some(stats) = dialed_stats(&library, &dialed) else { return Ok(()) };
    let held = dialed.lens();
    let picked = values.first().map(String::as_str).unwrap_or_default();
    let on = |lens: Lens| Lens { versus: true, ..lens };
    let (dialed, note) = match part {
        "b" => (dialed.with(Lens { versus: !held.versus, ..held }), None),
        "h" => (dialed.with(on(Lens { hits: grammar::hits_of(picked).unwrap_or(held.hits), ..held })), None),
        "m" => (dialed.with(on(Lens { mode: grammar::gauge_of(picked).unwrap_or(held.mode), switches: Switches::default(), spirit: Switches::default(), ..held })), None),
        "s" => {
            let foe = dialed.versus().against(&stats);
            let switches = combat_lens::held_switches(&stats, foe).into_iter().fold(held.switches, |switches, (switch, _)| {
                let lit = values.iter().any(|value| value == grammar::switch_word(switch));

                if lit == switch.by_default(held.mode) { switches.cleared(switch) } else { switches.set(switch, lit) }
            });
            let lent = dialed_spirit(&library, &dialed).map_or_else(Vec::new, |spirit| combat_lens::held_switches(&spirit, foe));
            let spirit = lent.into_iter().fold(held.spirit, |spirit, (switch, _)| {
                let lit = values.iter().any(|value| *value == grammar::spirit_word(switch));

                if lit == switch.by_default(held.mode) { spirit.cleared(switch) } else { spirit.set(switch, lit) }
            });
            let switches = foundry_orbs::toggles(&stats.orbs).into_iter().fold(switches, |switches, (switch, worn)| {
                let lit = values.iter().any(|value| value == grammar::switch_word(switch));

                if lit == worn.toggled(Switches::default(), held.mode) { switches.cleared(switch) } else { switches.set(switch, lit) }
            });

            (dialed.with(on(Lens { switches, spirit, ..held })), None)
        }
        "v" => (dialed.against(grammar::versus_picked(&values)).with(on(held)), None),
        "p" => {
            let Some(enemy) = picked.parse().ok().and_then(|id| library.enemy(id)) else { return Ok(()) };

            (dialed.against(Versus { foe: Foe::of(&enemy.stats), aimed: false }).with(on(held)), Some(prose::VERSUS_FOUND.filled(prefs.prose, &[("enemy", &enemy.display_name())])))
        }
        _ => return Ok(()),
    };
    let stats = dialed_stats(&library, &dialed).unwrap_or(stats);
    let turned = serenity::CreateInteractionResponseMessage::new().content(board.said(prefs.prose, seat, note.as_deref())).components(board.rows(key, &dialed, &stats, &library, seat));

    drop(guard);
    press.create_response(ctx, serenity::CreateInteractionResponse::UpdateMessage(turned)).await?;

    if !redial(ctx, data, &Opened { key, token, message, dialed, seat }).await? {
        let gone = serenity::EditInteractionResponse::new().content(board.gone(prefs.prose, false)).components(Vec::new());

        press.edit_response(ctx, gone).await?;
    }

    Ok(())
}

pub(super) fn followed(data: &Data, form: &serenity::ModalInteraction, dialed: Dialed) {
    if let Some(message) = &form.message {
        panels(data).follow(message.id.get(), &dialed);
    }
}
