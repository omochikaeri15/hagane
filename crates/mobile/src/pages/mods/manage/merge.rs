use std::sync::Arc;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use tracing::error;

use foundry::domains::mods::update::merge::{self, Conflict, Reach, Session, Shown, Side};

use crate::{ActionFace, AppWindow, DialogKind, MergeLine, MergePiece, Mods, Shell, Tone, bridge, picker};

use super::{Action, CONTEXT, END_CONFIRM_LABEL, END_LABEL, FAILED_LABEL, Hub, Verdict, columns, conclude, plural, span};

const HOLD_MS: u64 = 2000;
const SEPARATOR: &str = " | ";
const PICK_TITLE: &str = "Select Mod";
const PICK_TYPES: [&str; 2] = ["bcm", "zip"];
const WHOLE_NOTE: &str = "This file isnt a table\nIt can only be kept or taken whole";
const KILOBYTE: f64 = 1024.0;
const REACHES: [Reach; 3] = [Reach::Cell, Reach::Row, Reach::Column];
const GAP: i32 = 0;
const SAME: i32 = 1;
const ONLY: i32 = 2;
const PAIR: i32 = 3;
const UNPICKABLE: i32 = -1;

pub(super) struct State {
    epoch: u64,
    session: Option<Arc<Session>>,
    cursor: usize,
    changed: usize,
    conflict: Option<Conflict>,
    taken: Side,
    reach: Reach,
    settling: bool,
    ending: bool,
    refused: bool,
    end_timer: Timer,
    refusal_timer: Timer,
}

impl Default for State {
    fn default() -> Self {
        Self {
            epoch: 0,
            session: None,
            cursor: 0,
            changed: 0,
            conflict: None,
            taken: Side::Mine,
            reach: Reach::Cell,
            settling: false,
            ending: false,
            refused: false,
            end_timer: Timer::default(),
            refusal_timer: Timer::default(),
        }
    }
}

impl State {
    pub(super) fn active(&self) -> bool {
        self.session.is_some()
    }

    fn viewing(&self) -> bool {
        self.conflict.is_some()
    }

    fn pending(&self) -> bool {
        match self.conflict.as_ref() {
            Some(Conflict::Table(held)) => !held.whole(Side::Mine),
            Some(Conflict::Whole(_)) => self.taken == Side::Theirs,
            None => false,
        }
    }

    fn leave(&mut self) {
        self.session = None;
        self.cursor = 0;
        self.changed = 0;
        self.conflict = None;
        self.settling = false;
        self.ending = false;
        self.refused = false;
        self.end_timer.stop();
        self.refusal_timer.stop();
    }
}

fn size(bytes: u64) -> String {
    format!("{:.1} KB", bytes as f64 / KILOBYTE)
}

fn retrace(ui: &AppWindow, hub: &Hub) {
    let state = hub.merge.borrow();
    let mods = ui.global::<Mods>();

    let Some(Conflict::Table(held)) = state.conflict.as_ref() else {
        mods.set_merge_lines(ModelRc::default());

        return;
    };

    let numbered = |number: Option<usize>| number.map_or_else(String::new, |number| number.to_string());
    let mut digits = 1;
    let mut widest = 0f32;
    let lines: Vec<MergeLine> = held
        .shown(CONTEXT)
        .into_iter()
        .map(|line| {
            let blank = MergeLine { gutter: "".into(), kind: GAP, row: 0, mine: true, kept: false, text: "".into(), pieces: ModelRc::default() };
            let shown = match line {
                Shown::Gap { hidden } => MergeLine { text: format!("  ... {}", plural(hidden, "line")).into(), ..blank },
                Shown::Same { number, text } => MergeLine { gutter: number.to_string().into(), kind: SAME, text: format!("  {text}").into(), ..blank },
                Shown::Only { row, number, side, text, kept } => {
                    MergeLine { gutter: numbered(number).into(), kind: ONLY, row: i32::try_from(row).unwrap_or(0), mine: side == Side::Mine, kept, text: text.into(), ..blank }
                }
                Shown::Pair { row, number, side, pieces } => {
                    let across: f32 = pieces.iter().map(|piece| columns(&piece.text)).sum();
                    let cells: Vec<MergePiece> = pieces
                        .into_iter()
                        .map(|piece| MergePiece {
                            column: piece.column.and_then(|column| i32::try_from(column).ok()).unwrap_or(UNPICKABLE),
                            picked: piece.picked,
                            clash: piece.clash,
                            text: piece.text.into(),
                        })
                        .collect();

                    widest = widest.max(across + 2.0);

                    MergeLine { gutter: numbered(number).into(), kind: PAIR, row: i32::try_from(row).unwrap_or(0), mine: side == Side::Mine, pieces: ModelRc::new(VecModel::from(cells)), ..blank }
                }
            };

            digits = digits.max(shown.gutter.len());
            widest = widest.max(columns(&shown.text) + 2.0);
            shown
        })
        .collect();
    let (gutter, wide) = span(digits, widest);

    mods.set_merge_lines(ModelRc::new(VecModel::from(lines)));
    mods.set_diff_gutter(gutter);
    mods.set_diff_wide(wide);
}

fn paint(ui: &AppWindow, hub: &Hub) {
    let state = hub.merge.borrow();
    let mods = ui.global::<Mods>();
    let (tabled, mine, theirs, whole) = match state.conflict.as_ref() {
        Some(Conflict::Table(held)) => (true, held.whole(Side::Mine), held.whole(Side::Theirs), String::new()),
        Some(Conflict::Whole(held)) => (false, state.taken == Side::Mine, state.taken == Side::Theirs, format!("{WHOLE_NOTE}\n\nMine {}\nTheirs {}", size(held.mine), size(held.theirs))),
        None => (false, false, false, String::new()),
    };
    let (label, tone) = match (state.refused, state.pending()) {
        (true, _) => (FAILED_LABEL, Tone::StatusDanger),
        (false, true) => ("Apply", Tone::Success),
        (false, false) => ("Skip", Tone::Danger),
    };

    mods.set_merge_tabled(tabled);
    mods.set_merge_mine(mine);
    mods.set_merge_theirs(theirs);
    mods.set_merge_whole(whole.into());
    mods.set_merge_reach(REACHES.iter().position(|reach| *reach == state.reach).map_or(0, |at| at as i32));
    mods.set_diff_free(!state.settling);
    mods.set_diff_verdict(ActionFace { label: label.into(), tone, enabled: true });
    mods.set_diff_end(if state.ending { END_CONFIRM_LABEL } else { END_LABEL }.into());
}

fn close(ui: &AppWindow, hub: &Hub, headline: &str) {
    let verdict = {
        let mut state = hub.merge.borrow_mut();
        let (total, added, failed) = state.session.as_ref().map_or((0, 0, 0), |session| (session.entries.len(), session.added, session.failed));
        let touched = state.changed > 0 || added > 0;
        let mut lines = vec![headline.to_owned()];

        if added > 0 {
            lines.push(format!("Added {}", plural(added, "new file")));
        }

        if total > 0 {
            lines.push(format!("Changed {} of {total} shared", plural(state.changed, "file")));
        }

        if failed > 0 {
            lines.push(format!("{} couldn't be read or written, check the log", plural(failed, "file")));
        }

        state.epoch += 1;
        state.leave();

        Verdict { note: lines.join("\n"), passed: failed == 0, changed: touched, flash: true }
    };

    ui.global::<Mods>().set_merge_open(false);
    conclude(ui, hub, Action::Bcm, verdict);
}

fn present(ui: &AppWindow, hub: &Hub, conflict: Conflict) {
    let title = {
        let state = hub.merge.borrow();
        let total = state.session.as_ref().map_or(0, |session| session.entries.len());
        let clashes = match &conflict {
            Conflict::Table(held) => held.clashes,
            Conflict::Whole(_) => 0,
        };

        ["Merge".to_owned(), conflict.name().to_owned(), format!("{} of {total}", state.cursor + 1)]
            .into_iter()
            .chain((clashes > 0).then(|| plural(clashes, "clash")))
            .collect::<Vec<String>>()
            .join(SEPARATOR)
    };

    {
        let mut state = hub.merge.borrow_mut();

        state.conflict = Some(conflict);
        state.taken = Side::Mine;
        state.ending = false;
        state.settling = false;
    }

    let mods = ui.global::<Mods>();

    mods.set_merge_title(title.into());
    retrace(ui, hub);
    paint(ui, hub);
    mods.set_merge_open(true);
    ui.global::<Shell>().invoke_summon(DialogKind::ModsMerge);
}

fn compare(ui: &AppWindow, hub: &Hub) {
    let (entry, epoch) = {
        let state = hub.merge.borrow();

        (state.session.as_ref().and_then(|session| session.entries.get(state.cursor).cloned()), state.epoch)
    };

    let Some(entry) = entry else {
        return close(ui, hub, "Merge done");
    };

    let landing = hub.clone();

    hub.merge.borrow_mut().settling = true;
    paint(ui, hub);
    bridge::offload(ui, "mod-merge", move || merge::compare(&entry).map(|found| found.map(Box::new)), move |ui, found| {
        if landing.merge.borrow().epoch != epoch {
            return;
        }

        match found {
            Ok(Some(conflict)) => present(ui, &landing, *conflict),
            _ => advance(ui, &landing),
        }
    });
}

fn advance(ui: &AppWindow, hub: &Hub) {
    hub.merge.borrow_mut().cursor += 1;
    compare(ui, hub);
}

fn refuse(ui: &AppWindow, hub: &Hub) {
    let (landing, weak) = (hub.clone(), ui.as_weak());

    hub.merge.borrow_mut().refused = true;
    hub.merge.borrow().refusal_timer.start(TimerMode::SingleShot, Duration::from_millis(HOLD_MS), move || {
        landing.merge.borrow_mut().refused = false;

        if let Some(ui) = weak.upgrade() {
            paint(&ui, &landing);
        }
    });
}

fn settle(ui: &AppWindow, hub: &Hub) {
    let (conflict, pending, epoch) = {
        let state = hub.merge.borrow();

        if state.settling {
            return;
        }

        (state.conflict.clone(), state.pending(), state.epoch)
    };

    if !pending {
        return advance(ui, hub);
    }

    let Some(conflict) = conflict else {
        return;
    };

    let landing = hub.clone();

    hub.merge.borrow_mut().settling = true;
    paint(ui, hub);
    bridge::offload(
        ui,
        "mod-merge-apply",
        move || {
            let applied = match conflict {
                Conflict::Table(held) => held.apply(),
                Conflict::Whole(held) => held.take().map(|()| true),
            };

            applied.inspect_err(|err| error!("The merged file could not be written: {err}"))
        },
        move |ui, applied| {
            if landing.merge.borrow().epoch != epoch {
                return;
            }

            match applied {
                Ok(wrote) => {
                    landing.merge.borrow_mut().changed += usize::from(wrote);
                    advance(ui, &landing);
                }
                Err(_) => {
                    refuse(ui, &landing);
                    compare(ui, &landing);
                }
            }
        },
    );
}

fn opened(ui: &AppWindow, hub: &Hub, epoch: u64, outcome: Result<Arc<Session>, String>) {
    if hub.merge.borrow().epoch != epoch {
        return;
    }

    match outcome {
        Ok(session) => {
            {
                let mut state = hub.merge.borrow_mut();

                state.session = Some(session);
                state.cursor = 0;
                state.changed = 0;
            }

            compare(ui, hub);
        }
        Err(reason) => conclude(ui, hub, Action::Bcm, Verdict { note: reason, passed: false, changed: false, flash: true }),
    }
}

pub(super) fn begin(ui: &AppWindow, hub: &Hub) {
    let landing = hub.clone();

    conclude(ui, hub, Action::Bcm, Verdict::quiet());
    picker::open(ui, &hub.ctx, PICK_TITLE, &PICK_TYPES, Box::new(move |ui, ctx, path| {
        let Some(name) = landing.target().filter(|_| landing.state.borrow().busy.is_none() && !landing.engaged()) else {
            return;
        };
        let (vault, enforce, epoch) = (ctx.engine.vault(), ctx.state.settings().game_data.enforce_key_validation, landing.merge.borrow().epoch);
        let held = landing.clone();

        super::launch(ui, &landing, Action::Bcm);
        bridge::offload(ui, "mod-merge-open", move || merge::open(&vault.vfs, &name, &path, enforce).map(Arc::new).inspect_err(|err| error!("The mod could not be opened for a merge: {err}")), move |ui, outcome| {
            opened(ui, &held, epoch, outcome);
        });
    }));
}

pub(super) fn wire(window: &AppWindow, hub: &Hub) {
    let shown = window.global::<Mods>();
    let edit = |hub: &Hub, weak: &slint::Weak<AppWindow>, change: &dyn Fn(&mut State)| {
        if hub.merge.borrow().settling {
            return;
        }

        change(&mut hub.merge.borrow_mut());

        if let Some(ui) = weak.upgrade() {
            retrace(&ui, hub);
            paint(&ui, hub);
        }
    };

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_merge_reach_set(move |index| {
        edit(&held, &weak, &|state| {
            if let Some(reach) = usize::try_from(index).ok().and_then(|index| REACHES.get(index)) {
                state.reach = *reach;
            }
        });
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_merge_pick(move |row, column, mine| {
        edit(&held, &weak, &|state| {
            let reach = state.reach;

            if let (Some(Conflict::Table(table)), Ok(row), Ok(column)) = (state.conflict.as_mut(), usize::try_from(row), usize::try_from(column)) {
                table.pick(row, column, if mine { Side::Mine } else { Side::Theirs }, reach);
            }
        });
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_merge_flip(move |row| {
        edit(&held, &weak, &|state| {
            if let (Some(Conflict::Table(table)), Ok(row)) = (state.conflict.as_mut(), usize::try_from(row)) {
                table.flip(row);
            }
        });
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_merge_take(move |mine| {
        edit(&held, &weak, &|state| {
            let side = if mine { Side::Mine } else { Side::Theirs };

            match state.conflict.as_mut() {
                Some(Conflict::Table(table)) => table.take(side),
                Some(Conflict::Whole(_)) => state.taken = side,
                None => {}
            }
        });
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_merge_settle(move || {
        if let Some(ui) = weak.upgrade() {
            settle(&ui, &held);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_merge_end(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };

        {
            let state = held.merge.borrow();

            if state.settling || !state.viewing() {
                return;
            }
        }

        if held.merge.borrow().ending {
            return close(&ui, &held, "Merge ended");
        }

        let (landing, inner) = (held.clone(), ui.as_weak());

        held.merge.borrow_mut().ending = true;
        held.merge.borrow().end_timer.start(TimerMode::SingleShot, Duration::from_millis(HOLD_MS), move || {
            landing.merge.borrow_mut().ending = false;

            if let Some(ui) = inner.upgrade() {
                paint(&ui, &landing);
            }
        });
        paint(&ui, &held);
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_merge_closed(move || {
        if let Some(ui) = weak.upgrade().filter(|_| held.merge.borrow().viewing()) {
            close(&ui, &held, "Merge stopped");
        }
    });
}
