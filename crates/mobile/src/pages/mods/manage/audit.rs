use std::sync::Arc;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use tracing::error;

use foundry::domains::mods::update::{self, Audit, Entry, Mark, Picks, Shown, Survey};

use crate::{ActionFace, AppWindow, AuditLine, DialogKind, Mods, Shell, Tone, bridge};

use super::{Action, CONTEXT, END_CONFIRM_LABEL, END_LABEL, FAILED_LABEL, Hub, Verdict, columns, conclude, plural, span, spared};

const HOLD_MS: u64 = 2000;
const SEPARATOR: &str = " | ";
const GAP: i32 = 0;
const KEPT: i32 = 1;
const ADDED: i32 = 2;
const SUGGESTED: i32 = 3;
const REMOVED: i32 = 4;

#[derive(Default)]
pub(super) struct State {
    epoch: u64,
    entries: Vec<Entry>,
    cursor: usize,
    changed: usize,
    spared: usize,
    audit: Option<Arc<Audit>>,
    picks: Picks,
    settling: bool,
    ending: bool,
    refused: bool,
    end_timer: Timer,
    refusal_timer: Timer,
}

impl State {
    pub(super) fn viewing(&self) -> bool {
        self.audit.is_some()
    }

    fn leave(&mut self) {
        self.entries.clear();
        self.cursor = 0;
        self.changed = 0;
        self.spared = 0;
        self.audit = None;
        self.picks = Picks::default();
        self.settling = false;
        self.ending = false;
        self.refused = false;
        self.end_timer.stop();
        self.refusal_timer.stop();
    }
}

fn paint(ui: &AppWindow, hub: &Hub) {
    let state = hub.audit.borrow();
    let tally = state.audit.as_ref().map(|audit| audit.tally).unwrap_or_default();
    let shown = ui.global::<Mods>();
    let (label, tone) = match (state.refused, state.picks.any()) {
        (true, _) => (FAILED_LABEL, Tone::StatusDanger),
        (false, true) => ("Apply", Tone::Success),
        (false, false) => ("Skip", Tone::Danger),
    };

    shown.set_audit_queued(ModelRc::new(VecModel::from(vec![state.picks.added, state.picks.suggested, state.picks.removed])));
    shown.set_audit_offered(ModelRc::new(VecModel::from(vec![tally.added > 0, tally.suggested > 0, tally.removed > 0])));
    shown.set_diff_free(!state.settling);
    shown.set_diff_verdict(ActionFace { label: label.into(), tone, enabled: true });
    shown.set_diff_end(if state.ending { END_CONFIRM_LABEL } else { END_LABEL }.into());
}

fn close(ui: &AppWindow, hub: &Hub, headline: &str) {
    let (total, changed, left) = {
        let state = hub.audit.borrow();

        (state.entries.len(), state.changed, state.spared)
    };
    let note = [format!("{headline}\nChanged {} of {total}", plural(changed, "file"))].into_iter().chain(spared(left)).collect::<Vec<String>>().join("\n");

    {
        let mut state = hub.audit.borrow_mut();

        state.epoch += 1;
        state.leave();
    }

    ui.global::<Mods>().set_audit_open(false);
    conclude(ui, hub, Action::Audit, Verdict { note, passed: true, changed: changed > 0, flash: true });
}

fn present(ui: &AppWindow, hub: &Hub, audit: Arc<Audit>) {
    let shown = audit.shown(CONTEXT);
    let mut digits = 1;
    let mut widest = 0f32;
    let lines: Vec<AuditLine> = shown
        .into_iter()
        .map(|line| {
            let (gutter, body, mark) = match line {
                Shown::Line { number, mark, text } => {
                    let (sign, code) = match mark {
                        Mark::Kept => (' ', KEPT),
                        Mark::Added => ('+', ADDED),
                        Mark::Suggested => ('?', SUGGESTED),
                        Mark::Removed => ('-', REMOVED),
                    };

                    (number.to_string(), format!("{sign} {text}"), code)
                }
                Shown::Gap { hidden } => (String::new(), format!("  ... {}", plural(hidden, "line")), GAP),
            };

            digits = digits.max(gutter.len());
            widest = widest.max(columns(&body));

            AuditLine { gutter: gutter.into(), body: body.into(), mark }
        })
        .collect();
    let (gutter, wide) = span(digits, widest);
    let title = {
        let state = hub.audit.borrow();

        format!("Audit{SEPARATOR}{}{SEPARATOR}{} of {}", audit.name, state.cursor + 1, state.entries.len())
    };
    let mods = ui.global::<Mods>();

    {
        let mut state = hub.audit.borrow_mut();

        state.audit = Some(audit);
        state.picks = Picks::default();
        state.ending = false;
        state.settling = false;
    }

    hub.state.borrow_mut().busy = None;
    mods.set_audit_title(title.into());
    mods.set_audit_lines(ModelRc::new(VecModel::from(lines)));
    mods.set_diff_gutter(gutter);
    mods.set_diff_wide(wide);
    mods.set_audit_open(true);
    ui.global::<Shell>().invoke_summon(DialogKind::ModsAudit);
    super::paint(ui, hub);
    paint(ui, hub);
}

fn compare(ui: &AppWindow, hub: &Hub) {
    let (entry, epoch) = {
        let state = hub.audit.borrow();

        (state.entries.get(state.cursor).cloned(), state.epoch)
    };

    let Some(entry) = entry else {
        return close(ui, hub, "Audit done");
    };

    let landing = hub.clone();

    hub.audit.borrow_mut().settling = true;
    paint(ui, hub);
    bridge::offload(ui, "mod-audit", move || update::audit(&entry).map(|found| found.map(Arc::new)), move |ui, found| {
        if landing.audit.borrow().epoch != epoch {
            return;
        }

        match found {
            Ok(Some(audit)) => present(ui, &landing, audit),
            _ => advance(ui, &landing),
        }
    });
}

fn advance(ui: &AppWindow, hub: &Hub) {
    {
        let mut state = hub.audit.borrow_mut();

        state.cursor += 1;
        state.picks = Picks::default();
    }

    compare(ui, hub);
}

fn refuse(ui: &AppWindow, hub: &Hub) {
    let (landing, weak) = (hub.clone(), ui.as_weak());

    hub.audit.borrow_mut().refused = true;
    hub.audit.borrow().refusal_timer.start(TimerMode::SingleShot, Duration::from_millis(HOLD_MS), move || {
        landing.audit.borrow_mut().refused = false;

        if let Some(ui) = weak.upgrade() {
            paint(&ui, &landing);
        }
    });
}

fn settle(ui: &AppWindow, hub: &Hub) {
    let (audit, picks, epoch) = {
        let state = hub.audit.borrow();

        if state.settling {
            return;
        }

        (state.audit.clone(), state.picks, state.epoch)
    };

    let Some(audit) = audit else {
        return;
    };

    if !picks.any() {
        return advance(ui, hub);
    }

    let landing = hub.clone();

    hub.audit.borrow_mut().settling = true;
    paint(ui, hub);
    bridge::offload(ui, "mod-audit-apply", move || audit.apply(picks).inspect_err(|err| error!("The audited file could not be written: {err}")), move |ui, applied| {
        if landing.audit.borrow().epoch != epoch {
            return;
        }

        if applied.is_ok() {
            landing.audit.borrow_mut().changed += 1;

            return advance(ui, &landing);
        }

        refuse(ui, &landing);
        compare(ui, &landing);
    });
}

pub(super) fn surveyed(ui: &AppWindow, hub: &Hub, outcome: Result<Survey, String>) {
    match outcome {
        Ok(survey) if survey.entries.is_empty() => {
            let note = ["Nothing to audit".to_owned()].into_iter().chain(spared(survey.spared)).collect::<Vec<String>>().join("\n");

            conclude(ui, hub, Action::Audit, Verdict { note, passed: true, changed: false, flash: true });
        }
        Ok(survey) => {
            {
                let mut state = hub.audit.borrow_mut();

                state.entries = survey.entries;
                state.spared = survey.spared;
                state.cursor = 0;
                state.changed = 0;
            }

            compare(ui, hub);
        }
        Err(reason) => conclude(ui, hub, Action::Audit, Verdict { note: reason, passed: false, changed: false, flash: true }),
    }
}

pub(super) fn wire(window: &AppWindow, hub: &Hub) {
    let shown = window.global::<Mods>();

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_audit_queue(move |index| {
        {
            let mut state = held.audit.borrow_mut();
            let tally = state.audit.as_ref().map(|audit| audit.tally).unwrap_or_default();

            if state.settling {
                return;
            }

            match index {
                0 if tally.added > 0 => state.picks.added = !state.picks.added,
                1 if tally.suggested > 0 => state.picks.suggested = !state.picks.suggested,
                2 if tally.removed > 0 => state.picks.removed = !state.picks.removed,
                _ => {}
            }
        }

        if let Some(ui) = weak.upgrade() {
            paint(&ui, &held);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_audit_settle(move || {
        if let Some(ui) = weak.upgrade() {
            settle(&ui, &held);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_audit_end(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };

        {
            let state = held.audit.borrow();

            if state.settling || !state.viewing() {
                return;
            }
        }

        if held.audit.borrow().ending {
            return close(&ui, &held, "Audit ended");
        }

        let (landing, inner) = (held.clone(), ui.as_weak());

        held.audit.borrow_mut().ending = true;
        held.audit.borrow().end_timer.start(TimerMode::SingleShot, Duration::from_millis(HOLD_MS), move || {
            landing.audit.borrow_mut().ending = false;

            if let Some(ui) = inner.upgrade() {
                paint(&ui, &landing);
            }
        });
        paint(&ui, &held);
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_audit_closed(move || {
        if let Some(ui) = weak.upgrade().filter(|_| held.audit.borrow().viewing()) {
            close(&ui, &held, "Audit stopped");
        }
    });
}
