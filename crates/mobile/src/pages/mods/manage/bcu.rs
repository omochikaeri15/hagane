use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use tracing::error;

use foundry::common::game::ids::IdWidths;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::mods::bcu::{self, Desk, Ground, Landed, Ledger, Note, Pack, Probe, Seat};
use foundry::domains::stage::{GlobalMapId, GlobalStageId};
use foundry::domains::studio::Roster;
use foundry::systems::editor::maker::{self, Fresh, Wanted};
use foundry::systems::editor::{Focus, Realm};

use crate::pages::mods::finder;
use crate::{ActionFace, AppWindow, BoardLine, BoardNote, DialogKind, Mods, Shell, Tone, bridge, picker};

use super::{Action, Hub, Verdict, conclude, plural, reload};

const PICK_TITLE: &str = "BCU Pack";
const PICK_TYPES: [&str; 1] = ["bcuzip"];
const WRONG_LABEL: &str = "Incorrect!";
const UNPLACED: &str = "Nothing in the game by that";
const IDLE_NOTE: &str = "Type what each one replaces, then Import\nFill Down counts up from the row you last typed in\nAnything left blank is skipped";
const FRESH_NOTE: &str = "Made when you import, then filled from the pack";
const LOADING_NOTE: &str = "Stages are still loading, try again in a moment";
const WRONG_MS: u64 = 2000;
const NOTE_MS: u64 = 250;
const PLAIN: i32 = 0;
const WEAK: i32 = 1;
const SUCCESS: i32 = 2;
const WARNING: i32 = 3;
const DANGER: i32 = 4;

struct Muster<'a> {
    cats: &'a [CatEntry],
    enemies: &'a [EnemyEntry],
}

impl Roster for Muster<'_> {
    fn cat(&self, id: u32, form: usize) -> Option<String> {
        let held = self.cats.iter().find(|cat| cat.id == id)?;

        held.forms.get(form)?.then(|| held.names.get(form).and_then(Clone::clone).unwrap_or_default())
    }

    fn cat_named(&self, name: &str) -> Option<(u32, usize)> {
        if name.trim().is_empty() {
            return None;
        }

        self.cats.iter().find_map(|cat| {
            let form = cat.names.iter().position(|held| held.as_deref() == Some(name))?;

            Some((cat.id, form))
        })
    }

    fn enemy(&self, id: u32) -> Option<String> {
        self.enemies.iter().find(|enemy| enemy.id == id).map(|enemy| enemy.name.clone())
    }

    fn enemy_named(&self, name: &str) -> Option<u32> {
        if name.trim().is_empty() {
            return None;
        }

        self.enemies.iter().find(|enemy| enemy.name == name).map(|enemy| enemy.id)
    }
}

enum Status {
    Pending,
    Imported { warned: bool },
    Failed(String),
}

struct Line {
    typed: String,
    seat: Seat,
    caption: String,
    status: Status,
}

impl Line {
    fn pending(&self) -> bool {
        matches!(self.status, Status::Pending)
    }

    fn shown(&self) -> (&str, i32) {
        match (&self.status, self.seat.ready()) {
            (Status::Imported { warned: false }, _) => ("Imported", SUCCESS),
            (Status::Imported { warned: true }, _) => ("Imported with a warning", WARNING),
            (Status::Failed(_), _) => ("Failed", DANGER),
            (Status::Pending, true) => (self.caption.as_str(), PLAIN),
            (Status::Pending, false) if self.typed.trim().is_empty() => ("", PLAIN),
            (Status::Pending, false) => (UNPLACED, WEAK),
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    epoch: u64,
    target: String,
    probe: Option<Arc<Probe>>,
    asking: bool,
    typed: String,
    wrong: bool,
    opening: bool,
    pack: Option<Arc<Pack>>,
    lines: Vec<Line>,
    shown: Vec<usize>,
    query: String,
    current: Option<usize>,
    notes: Vec<Note>,
    noting: bool,
    noted: u64,
    alert: String,
    dirty: Vec<usize>,
    ledger: Ledger,
    landing: bool,
    plan: Vec<(usize, Seat)>,
    asked: Vec<usize>,
    authored: bool,
    rows: Rc<VecModel<BoardLine>>,
    wrong_timer: Timer,
    note_timer: Timer,
}

impl State {
    pub(super) fn active(&self) -> bool {
        self.probe.is_some() || self.placing()
    }

    fn placing(&self) -> bool {
        self.pack.is_some()
    }

    fn leave(&mut self) {
        self.target.clear();
        self.probe = None;
        self.asking = false;
        self.typed.clear();
        self.wrong = false;
        self.opening = false;
        self.pack = None;
        self.lines.clear();
        self.shown.clear();
        self.query.clear();
        self.current = None;
        self.notes.clear();
        self.noting = false;
        self.noted += 1;
        self.alert.clear();
        self.dirty.clear();
        self.ledger = Ledger::default();
        self.landing = false;
        self.plan.clear();
        self.asked.clear();
        self.authored = false;
        self.rows = Rc::default();
        self.wrong_timer.stop();
        self.note_timer.stop();
    }

    fn refilter(&mut self) {
        let wanted = self.query.trim().to_lowercase();

        self.shown = self.pack.as_ref().map_or_else(Vec::new, |pack| {
            pack.items
                .iter()
                .enumerate()
                .filter(|(_, item)| wanted.is_empty() || item.name.to_lowercase().contains(&wanted) || item.kind.label().to_lowercase().contains(&wanted))
                .map(|(at, _)| at)
                .collect()
        });
    }

    fn ready(&self) -> Vec<(usize, Seat)> {
        self.lines.iter().enumerate().filter(|(_, line)| line.pending() && line.seat.ready()).map(|(at, line)| (at, line.seat.clone())).collect()
    }

    fn retype(&mut self, at: usize, typed: String) {
        if let Some(line) = self.lines.get_mut(at).filter(|line| line.pending()) {
            line.typed = typed;
            self.dirty.push(at);
        }
    }

    fn row(&self, pack: &Pack, at: usize) -> Option<BoardLine> {
        let (item, line) = pack.items.get(at).zip(self.lines.get(at))?;
        let (status, tone) = line.shown();

        Some(BoardLine {
            kind: item.kind.label().into(),
            name: item.name.as_str().into(),
            hint: item.kind.hint().into(),
            typed: line.typed.as_str().into(),
            status: status.into(),
            tone,
            open: line.pending(),
            focused: self.current == Some(at),
        })
    }
}

fn paint_password(ui: &AppWindow, hub: &Hub) {
    let state = hub.bcu.borrow();
    let (label, tone, enabled) = match (state.wrong, state.opening, state.typed.is_empty()) {
        (true, _, _) => (WRONG_LABEL, Tone::StatusDanger, true),
        (false, true, _) => ("Opening...", Tone::StatusWarning, true),
        (false, false, false) => ("Unlock", Tone::Success, true),
        (false, false, true) => ("Unlock", Tone::Neutral, false),
    };
    let mods = ui.global::<Mods>();

    mods.set_password_face(ActionFace { label: label.into(), tone, enabled });
    mods.set_password_free(!state.opening);
}

fn paint(ui: &AppWindow, hub: &Hub) {
    let state = hub.bcu.borrow();

    let Some(pack) = state.pack.as_ref() else {
        return;
    };

    let ready = state.lines.iter().filter(|line| line.pending() && line.seat.ready()).count();
    let free = !state.landing;
    let chosen = state.current.and_then(|at| pack.items.get(at).zip(state.lines.get(at)));
    let fillable = free && chosen.is_some_and(|(item, line)| bcu::advance(item.kind, &line.typed).is_some());
    let go = match (state.landing, ready > 0) {
        (true, _) => ActionFace { label: "Importing...".into(), tone: Tone::StatusWarning, enabled: true },
        (false, true) => ActionFace { label: format!("Import {ready}").into(), tone: Tone::Success, enabled: true },
        (false, false) => ActionFace { label: "Import".into(), tone: Tone::Neutral, enabled: false },
    };
    let (head, tone): (SharedString, i32) = match chosen {
        _ if !state.alert.is_empty() => (state.alert.as_str().into(), DANGER),
        None => (IDLE_NOTE.into(), WEAK),
        Some((item, line)) => match (&line.status, line.seat.ready()) {
            (Status::Failed(reason), _) => (reason.as_str().into(), DANGER),
            (_, true) if state.notes.is_empty() && !state.noting => (format!("{}: nothing to note", item.name).into(), WEAK),
            (_, true) => (item.name.as_str().into(), WEAK),
            (_, false) => (item.kind.prompt().into(), WEAK),
        },
    };
    let listed = chosen.is_some() && state.alert.is_empty();
    let notes: Vec<BoardNote> = state.notes.iter().filter(|_| listed).map(|note| BoardNote { text: note.text.as_str().into(), grave: note.grave }).collect();
    let mods = ui.global::<Mods>();

    mods.set_board_tally(format!("{ready} of {} ready", state.lines.len()).into());
    mods.set_board_free(free);
    mods.set_board_fillable(fillable);
    mods.set_board_go(go);
    mods.set_board_head(head);
    mods.set_board_head_tone(tone);
    mods.set_board_notes(ModelRc::new(VecModel::from(notes)));
}

fn relist(ui: &AppWindow, hub: &Hub) {
    let rows = {
        let state = hub.bcu.borrow();
        let lines: Vec<BoardLine> = state.pack.as_ref().map_or_else(Vec::new, |pack| state.shown.iter().filter_map(|at| state.row(pack, *at)).collect());

        Rc::new(VecModel::from(lines))
    };

    hub.bcu.borrow_mut().rows = Rc::clone(&rows);
    ui.global::<Mods>().set_board_lines(ModelRc::from(rows));
}

fn retouch(hub: &Hub, rows: &[usize]) {
    let (model, fresh) = {
        let state = hub.bcu.borrow();
        let fresh: Vec<(usize, BoardLine)> = state.pack.as_ref().map_or_else(Vec::new, |pack| {
            rows.iter().filter_map(|at| state.shown.iter().position(|shown| shown == at).zip(state.row(pack, *at))).collect()
        });

        (Rc::clone(&state.rows), fresh)
    };

    for (spot, line) in fresh {
        model.set_row_data(spot, line);
    }
}

fn study(ui: &AppWindow, hub: &Hub) {
    let seated = {
        let state = hub.bcu.borrow();

        state.current.and_then(|at| state.lines.get(at).map(|line| (at, line.seat.clone()))).filter(|(_, seat)| seat.ready())
    };

    let job = seated.filter(|(_, seat)| seat.wish().is_none()).and_then(|(at, seat)| {
        let state = hub.bcu.borrow();
        let pack = state.pack.clone()?;
        let seats: Vec<(usize, Seat)> = state.lines.iter().enumerate().filter(|(_, line)| line.seat.ready()).map(|(at, line)| (at, line.seat.clone())).collect();

        Some((pack, state.target.clone(), at, seat, seats, state.ledger.clone(), state.noted))
    });

    let Some((pack, name, at, seat, seats, ledger, token)) = job else {
        {
            let mut state = hub.bcu.borrow_mut();
            let wished = state.current.and_then(|at| state.lines.get(at)).is_some_and(|line| line.seat.wish().is_some());

            state.notes = if wished { vec![Note { text: FRESH_NOTE.to_owned(), grave: false }] } else { Vec::new() };
            state.noting = false;
        }

        return paint(ui, hub);
    };

    let (vault, landing) = (hub.ctx.engine.vault(), hub.clone());

    bridge::offload(
        ui,
        "mod-bcu-notes",
        move || {
            let planned = pack.planned(&ledger, seats.iter().map(|(at, seat)| (*at, seat)));

            pack.convert(&Desk::light(&vault.vfs, &name), at, &seat, &planned).map_or_else(|reason| vec![Note { text: reason, grave: true }], |converted| converted.notes)
        },
        move |ui, notes| {
            if landing.bcu.borrow().noted != token {
                return;
            }

            {
                let mut state = landing.bcu.borrow_mut();

                state.notes = notes;
                state.noting = false;
            }

            paint(ui, &landing);
        },
    );
}

fn renote(ui: &AppWindow, hub: &Hub) {
    let (landing, weak) = (hub.clone(), ui.as_weak());

    {
        let mut state = hub.bcu.borrow_mut();

        state.noted += 1;
        state.notes.clear();
        state.noting = true;
    }

    paint(ui, hub);
    hub.bcu.borrow().note_timer.start(TimerMode::SingleShot, Duration::from_millis(NOTE_MS), move || {
        if let Some(ui) = weak.upgrade() {
            study(&ui, &landing);
        }
    });
}

fn settle(ui: &AppWindow, hub: &Hub) {
    let Some(scans) = finder::scans(&hub.ctx) else {
        return;
    };

    let vault = hub.ctx.engine.vault();
    let touched = {
        let mut state = hub.bcu.borrow_mut();

        let Some(pack) = state.pack.clone() else {
            return;
        };

        let dirty = std::mem::take(&mut state.dirty);
        let muster = Muster { cats: &scans.0, enemies: &scans.1 };

        for &at in &dirty {
            if let Some(line) = state.lines.get_mut(at) {
                line.seat = pack.resolve(&vault.vfs, at, &line.typed, &muster, &scans.2.registry);
                line.caption = line.seat.caption(IdWidths::of_rosters(&scans.0, &scans.1)).unwrap_or_default();
            }
        }

        dirty
    };

    retouch(hub, &touched);
    renote(ui, hub);
}

fn attend(hub: &Hub, at: usize) {
    let before = {
        let mut state = hub.bcu.borrow_mut();

        state.alert.clear();
        state.current.replace(at)
    };

    if before != Some(at) {
        retouch(hub, &before.into_iter().chain([at]).collect::<Vec<usize>>());
    }
}

fn spot(hub: &Hub, index: i32) -> Option<usize> {
    usize::try_from(index).ok().and_then(|index| hub.bcu.borrow().shown.get(index).copied())
}

fn aim(ui: &AppWindow, hub: &Hub, index: i32, typed: &str) {
    let Some(at) = spot(hub, index) else {
        return;
    };

    {
        let mut state = hub.bcu.borrow_mut();

        if state.landing || state.lines.get(at).is_none_or(|line| !line.pending() || line.typed == typed) {
            return;
        }

        state.retype(at, typed.to_owned());
    }

    attend(hub, at);
    settle(ui, hub);
}

fn focus(ui: &AppWindow, hub: &Hub, index: i32) {
    let Some(at) = spot(hub, index).filter(|at| hub.bcu.borrow().current != Some(*at)) else {
        return;
    };

    attend(hub, at);
    renote(ui, hub);
}

fn fill(ui: &AppWindow, hub: &Hub) {
    {
        let mut state = hub.bcu.borrow_mut();

        let Some((pack, from)) = state.pack.clone().zip(state.current).filter(|_| !state.landing) else {
            return;
        };

        let Some(kind) = pack.items.get(from).map(|item| item.kind) else {
            return;
        };

        let mut typed = state.lines.get(from).map_or_else(String::new, |line| line.typed.clone());
        let later: Vec<usize> = (from + 1..state.lines.len()).filter(|at| pack.items.get(*at).is_some_and(|item| item.kind == kind)).collect();

        for at in later {
            let Some(next) = bcu::advance(kind, &typed) else {
                break;
            };

            typed.clone_from(&next);
            state.retype(at, next);
        }
    }

    settle(ui, hub);
    relist(ui, hub);
}

fn clear(ui: &AppWindow, hub: &Hub) {
    {
        let mut state = hub.bcu.borrow_mut();

        if state.landing || !state.placing() {
            return;
        }

        for at in 0..state.lines.len() {
            state.retype(at, String::new());
        }
    }

    settle(ui, hub);
    relist(ui, hub);
}

fn close(ui: &AppWindow, hub: &Hub, headline: &str) {
    let verdict = {
        let mut state = hub.bcu.borrow_mut();
        let (replays, unread) = state.pack.as_ref().map_or((0, 0), |pack| (pack.replays, pack.unread));
        let imported = state.lines.iter().filter(|line| matches!(line.status, Status::Imported { .. })).count();
        let warned = state.lines.iter().filter(|line| matches!(line.status, Status::Imported { warned: true })).count();
        let failed = state.lines.iter().filter(|line| matches!(line.status, Status::Failed(_))).count();
        let mut lines = vec![headline.to_owned(), format!("Imported {} of {}", plural(imported, "item"), state.lines.len())];

        if warned > 0 {
            lines.push(format!("{} came with a warning in red", plural(warned, "item")));
        }

        if failed > 0 {
            lines.push(format!("{} couldn't be written, check the log", plural(failed, "item")));
        }

        if replays > 0 {
            lines.push(format!("Left out {}, only BCU plays them", plural(replays, "replay")));
        }

        if unread > 0 {
            lines.push(format!("{} in the pack couldn't be read, check the log", plural(unread, "entry")));
        }

        state.epoch += 1;
        state.leave();

        Verdict { note: lines.join("\n"), passed: failed == 0, changed: false, flash: true }
    };
    let mods = ui.global::<Mods>();

    mods.set_board_open(false);
    mods.set_password_open(false);
    mods.set_board_lines(ModelRc::default());
    conclude(ui, hub, Action::Bcu, verdict);
}

fn landed(ui: &AppWindow, hub: &Hub, epoch: u64, landed: Vec<(usize, Result<Landed, String>)>, ledger: Ledger) {
    let wrote = landed.iter().any(|(_, result)| result.is_ok());

    if hub.bcu.borrow().epoch != epoch {
        if wrote {
            reload(ui, hub);
        }

        return;
    }

    let rows: Vec<usize> = landed.iter().map(|(at, _)| *at).collect();
    let authored = {
        let mut state = hub.bcu.borrow_mut();

        state.landing = false;
        state.ledger = ledger;

        for (at, result) in landed {
            if let Some(line) = state.lines.get_mut(at) {
                line.status = match result {
                    Ok(held) => Status::Imported { warned: held.notes.iter().any(|note| note.grave) },
                    Err(reason) => Status::Failed(reason),
                };
            }
        }

        std::mem::take(&mut state.authored)
    };

    retouch(hub, &rows);

    if wrote || authored {
        reload(ui, hub);
    }

    renote(ui, hub);
}

fn launch(ui: &AppWindow, hub: &Hub, plan: Vec<(usize, Seat)>) {
    let job = {
        let state = hub.bcu.borrow();

        state.pack.clone().map(|pack| (pack, state.target.clone(), state.epoch, state.ledger.clone()))
    };

    let Some((pack, name, epoch, mut ledger)) = job else {
        hub.bcu.borrow_mut().landing = false;

        return paint(ui, hub);
    };

    let (vault, landing) = (hub.ctx.engine.vault(), hub.clone());

    bridge::offload(
        ui,
        "mod-bcu-install",
        move || {
            let held = pack.install_many(&vault.vfs, &name, &plan, &mut ledger);

            (held, ledger)
        },
        move |ui, (held, ledger)| landed(ui, &landing, epoch, held, ledger),
    );
}

fn granted(ui: &AppWindow, hub: &Hub, epoch: u64, made: Vec<Result<Fresh, String>>) {
    let authored = made.iter().any(Result::is_ok);

    if hub.bcu.borrow().epoch != epoch {
        if authored {
            reload(ui, hub);
        }

        return;
    }

    let widths = IdWidths::of(&hub.ctx.engine.vault());
    let (asked, plan) = {
        let mut state = hub.bcu.borrow_mut();
        let asked = std::mem::take(&mut state.asked);
        let mut plan = std::mem::take(&mut state.plan);

        state.authored |= authored;

        for (at, result) in asked.iter().copied().zip(made) {
            let Some(line) = state.lines.get_mut(at) else {
                continue;
            };

            match result {
                Ok(fresh) => {
                    let id = GlobalStageId { category: fresh.category, map: fresh.map, stage: fresh.stage };
                    let seat = Seat::Stage(Ground::fresh(&id, fresh.ground, fresh.table, fresh.titles, fresh.global));

                    line.caption = seat.caption(widths).unwrap_or_default();

                    if let Some(held) = plan.iter_mut().find(|(row, _)| *row == at) {
                        held.1.clone_from(&seat);
                    }

                    line.seat = seat;
                }
                Err(reason) => {
                    line.status = Status::Failed(reason);
                    plan.retain(|(row, _)| *row != at);
                }
            }
        }

        (asked, plan)
    };

    retouch(hub, &asked);

    if !plan.is_empty() {
        return launch(ui, hub, plan);
    }

    let authored = {
        let mut state = hub.bcu.borrow_mut();

        state.landing = false;
        std::mem::take(&mut state.authored)
    };

    if authored {
        reload(ui, hub);
    }

    renote(ui, hub);
}

fn author(ui: &AppWindow, hub: &Hub, plan: Vec<(usize, Seat)>, wishing: Vec<usize>) {
    let (target, epoch, wanted) = {
        let state = hub.bcu.borrow();
        let wanted: Vec<Wanted> = wishing
            .iter()
            .filter_map(|at| {
                let wish = state.lines.get(*at)?.seat.wish()?;

                Some(match wish.map {
                    Some(map) => Wanted::Stage(GlobalMapId { category: wish.category.clone(), map }),
                    None => Wanted::Map { category: wish.category.clone(), group: state.pack.as_ref().and_then(|pack| pack.group(*at)).unwrap_or(*at) },
                })
            })
            .collect();

        (state.target.clone(), state.epoch, wanted)
    };
    let focus = Focus { realm: Realm::Stages, cat: None, form: 0, enemy: None, category: None, map: None, stage: None, active_mod: hub.ctx.engine.mounted(), unlocked: false };
    let drafts = finder::scans(&hub.ctx).and_then(|scans| finder::sourced(&hub.ctx, &scans, |sources| maker::plan(sources, &focus, &target, &wanted)));

    let Some(drafts) = drafts else {
        {
            let mut state = hub.bcu.borrow_mut();

            state.landing = false;
            LOADING_NOTE.clone_into(&mut state.alert);
        }

        return paint(ui, hub);
    };

    {
        let mut state = hub.bcu.borrow_mut();

        state.plan = plan;
        state.asked = wishing;
    }

    let (vault, landing) = (hub.ctx.engine.vault(), hub.clone());

    bridge::offload(ui, "mod-bcu-author", move || maker::build(drafts, &vault.vfs), move |ui, made| granted(ui, &landing, epoch, made));
}

fn import(ui: &AppWindow, hub: &Hub) {
    let plan = {
        let mut state = hub.bcu.borrow_mut();

        if state.landing || !state.placing() {
            return;
        }

        let plan = state.ready();

        state.alert.clear();
        state.landing = !plan.is_empty();
        plan
    };

    if plan.is_empty() {
        return;
    }

    paint(ui, hub);

    let wishing: Vec<usize> = plan.iter().filter(|(_, seat)| seat.wish().is_some()).map(|(at, _)| *at).collect();

    if wishing.is_empty() {
        return launch(ui, hub, plan);
    }

    author(ui, hub, plan, wishing);
}

fn opened(ui: &AppWindow, hub: &Hub, epoch: u64, outcome: Result<(Arc<Pack>, Ledger), String>) {
    if hub.bcu.borrow().epoch != epoch {
        return;
    }

    let mods = ui.global::<Mods>();

    {
        let mut state = hub.bcu.borrow_mut();

        state.opening = false;
        state.asking = false;
        state.typed.clear();
    }

    mods.set_password_open(false);
    mods.set_password_typed("".into());

    match outcome {
        Ok((pack, _)) if pack.items.is_empty() => {
            hub.bcu.borrow_mut().pack = Some(pack);
            close(ui, hub, "Nothing to import in this pack");
        }
        Ok((pack, ledger)) => {
            {
                let mut state = hub.bcu.borrow_mut();

                state.lines = pack.items.iter().map(|_| Line { typed: String::new(), seat: Seat::None, caption: String::new(), status: Status::Pending }).collect();
                state.pack = Some(pack);
                state.ledger = ledger;
                state.current = None;
                state.query.clear();
                state.refilter();
            }

            mods.set_board_query("".into());
            relist(ui, hub);
            paint(ui, hub);
            mods.set_board_open(true);
            ui.global::<Shell>().invoke_summon(DialogKind::ModsBoard);
        }
        Err(reason) => {
            {
                let mut state = hub.bcu.borrow_mut();

                state.epoch += 1;
                state.leave();
            }

            conclude(ui, hub, Action::Bcu, Verdict::refused(&reason));
        }
    }
}

fn open(ui: &AppWindow, hub: &Hub) {
    let job = {
        let mut state = hub.bcu.borrow_mut();
        let job = state.probe.clone().map(|probe| (probe, state.typed.clone(), state.target.clone(), state.epoch));

        state.opening = job.is_some();
        job
    };

    let Some((probe, password, name, epoch)) = job else {
        return;
    };

    let landing = hub.clone();

    paint_password(ui, hub);
    bridge::offload(
        ui,
        "mod-bcu-open",
        move || probe.open(&password).map(|pack| (Arc::new(pack), Ledger::load(&name))).inspect_err(|err| error!("The pack could not be opened: {err}")),
        move |ui, outcome| opened(ui, &landing, epoch, outcome),
    );
}

fn unlock(ui: &AppWindow, hub: &Hub) {
    let fits = {
        let state = hub.bcu.borrow();

        if state.opening || !state.asking || state.typed.is_empty() {
            return;
        }

        state.probe.as_ref().is_some_and(|probe| probe.unlocks(&state.typed))
    };

    if fits {
        return open(ui, hub);
    }

    let (landing, weak) = (hub.clone(), ui.as_weak());

    hub.bcu.borrow_mut().wrong = true;
    hub.bcu.borrow().wrong_timer.start(TimerMode::SingleShot, Duration::from_millis(WRONG_MS), move || {
        landing.bcu.borrow_mut().wrong = false;

        if let Some(ui) = weak.upgrade() {
            paint_password(&ui, &landing);
        }
    });
    paint_password(ui, hub);
}

fn probed(ui: &AppWindow, hub: &Hub, epoch: u64, outcome: Result<Arc<Probe>, String>) {
    if hub.bcu.borrow().epoch != epoch {
        return;
    }

    match outcome {
        Ok(probe) if probe.protected() => {
            {
                let mut state = hub.bcu.borrow_mut();

                state.probe = Some(probe);
                state.asking = true;
                state.typed.clear();
            }

            let mods = ui.global::<Mods>();

            mods.set_password_typed("".into());
            paint_password(ui, hub);
            mods.set_password_open(true);
            ui.global::<Shell>().invoke_summon(DialogKind::ModsPassword);
        }
        Ok(probe) => {
            hub.bcu.borrow_mut().probe = Some(probe);
            open(ui, hub);
        }
        Err(reason) => {
            {
                let mut state = hub.bcu.borrow_mut();

                state.epoch += 1;
                state.leave();
            }

            conclude(ui, hub, Action::Bcu, Verdict::refused(&reason));
        }
    }
}

pub(super) fn begin(ui: &AppWindow, hub: &Hub) {
    let landing = hub.clone();

    conclude(ui, hub, Action::Bcu, Verdict::quiet());
    picker::open(ui, &hub.ctx, PICK_TITLE, &PICK_TYPES, Box::new(move |ui, _, path| {
        let Some(name) = landing.target().filter(|_| landing.state.borrow().busy.is_none() && !landing.engaged()) else {
            return;
        };
        let epoch = {
            let mut state = landing.bcu.borrow_mut();

            state.target = name;
            state.epoch
        };
        let held = landing.clone();

        super::launch(ui, &landing, Action::Bcu);
        bridge::offload(ui, "mod-bcu-probe", move || Probe::read(&path).map(Arc::new).inspect_err(|err| error!("The pack could not be read: {err}")), move |ui, outcome| probed(ui, &held, epoch, outcome));
    }));
}

pub(super) fn wire(window: &AppWindow, hub: &Hub) {
    let shown = window.global::<Mods>();

    let held = hub.clone();
    hub.ctx.catalogs.listen(Rc::new(move |ui| {
        if !held.bcu.try_borrow().is_ok_and(|state| state.placing()) {
            return;
        }

        if finder::scans(&held.ctx).is_none() {
            let config = held.ctx.state.settings().scanner_config(held.ctx.engine.mounted());

            return held.ctx.catalogs.load_stages(ui, &held.ctx.engine, config);
        }

        if held.bcu.try_borrow().is_ok_and(|state| !state.dirty.is_empty()) {
            settle(ui, &held);
        }
    }));

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_password_edited(move |typed| {
        held.bcu.borrow_mut().typed = typed.into();

        if let Some(ui) = weak.upgrade() {
            paint_password(&ui, &held);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_password_unlock(move || {
        if let Some(ui) = weak.upgrade() {
            unlock(&ui, &held);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_password_closed(move || {
        let Some(ui) = weak.upgrade().filter(|_| held.bcu.borrow().asking) else {
            return;
        };

        {
            let mut state = held.bcu.borrow_mut();

            state.epoch += 1;
            state.leave();
        }

        conclude(&ui, &held, Action::Bcu, Verdict::quiet());
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_board_search(move |query| {
        {
            let mut state = held.bcu.borrow_mut();

            if state.query == query.as_str() {
                return;
            }

            state.query = query.into();
            state.refilter();
        }

        if let Some(ui) = weak.upgrade() {
            relist(&ui, &held);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_board_aim(move |index, typed| {
        if let Some(ui) = weak.upgrade() {
            aim(&ui, &held, index, &typed);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_board_focus(move |index| {
        if let Some(ui) = weak.upgrade() {
            focus(&ui, &held, index);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_board_fill(move || {
        if let Some(ui) = weak.upgrade() {
            fill(&ui, &held);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_board_clear(move || {
        if let Some(ui) = weak.upgrade() {
            clear(&ui, &held);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_board_import(move || {
        if let Some(ui) = weak.upgrade() {
            import(&ui, &held);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_board_done(move || {
        if let Some(ui) = weak.upgrade().filter(|_| held.bcu.borrow().placing() && !held.bcu.borrow().landing) {
            close(&ui, &held, "Import ended");
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_board_closed(move || {
        let Some(ui) = weak.upgrade().filter(|_| held.bcu.borrow().placing()) else {
            return;
        };

        if held.bcu.borrow().landing {
            return ui.global::<Mods>().set_board_open(true);
        }

        close(&ui, &held, "Import ended");
    });
}
