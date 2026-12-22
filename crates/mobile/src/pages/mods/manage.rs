use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};
use tracing::{error, info};

use foundry::systems::backup;

use crate::pages::Context;
use crate::{AppWindow, DialogKind, Mods, Shell, Tone, bridge};

use super::Shared;

const BACKUP_LABEL: &str = "Backup";
const RESTORE_LABEL: &str = "Restore";
const SAVING_LABEL: &str = "Saving...";
const RESTORING_LABEL: &str = "Restoring...";
const SAVED_LABEL: &str = "Saved!";
const RESTORED_LABEL: &str = "Restored!";
const FAILED_LABEL: &str = "Failed!";
const CONFIRM_LABEL: &str = "Confirm?";
const RESTORED_NOTE: &str = "Restored the mod from its backup";
const NO_BACKUP_NOTE: &str = "This mod has no backup yet";
const CONFIRM_MS: u64 = 2000;
const FLASH_MS: u64 = 2000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Backup,
    Restore,
}

#[derive(Default)]
struct State {
    busy: bool,
    armed: bool,
    confirm: Timer,
    flash: Timer,
}

type Held = Rc<RefCell<State>>;

fn face(ui: &AppWindow, action: Action, label: &str, tone: Tone) {
    let mods = ui.global::<Mods>();

    match action {
        Action::Backup => {
            mods.set_backup_label(label.into());
            mods.set_backup_tone(tone);
        }
        Action::Restore => {
            mods.set_restore_label(label.into());
            mods.set_restore_tone(tone);
        }
    }
}

fn rest(ui: &AppWindow, action: Action) {
    match action {
        Action::Backup => face(ui, action, BACKUP_LABEL, Tone::Primary),
        Action::Restore => face(ui, action, RESTORE_LABEL, Tone::Danger),
    }
}

fn target(mods: &Shared) -> Option<String> {
    mods.borrow().data.selected_mod.clone()
}

fn sync(ui: &AppWindow, mods: &Shared, note: &str) {
    let held = target(mods).is_some_and(|name| backup::held(&name));
    let shown = ui.global::<Mods>();

    shown.set_restore_ready(held);
    shown.set_manage_note(if note.is_empty() && !held { NO_BACKUP_NOTE } else { note }.into());
}

fn settle(ui: &AppWindow, state: &Held, action: Action, passed: bool) {
    let done = if action == Action::Backup { SAVED_LABEL } else { RESTORED_LABEL };
    let weak = ui.as_weak();

    state.borrow_mut().busy = false;
    face(ui, action, if passed { done } else { FAILED_LABEL }, if passed { Tone::StatusSuccess } else { Tone::StatusDanger });
    state.borrow().flash.start(TimerMode::SingleShot, Duration::from_millis(FLASH_MS), move || {
        if let Some(ui) = weak.upgrade() {
            rest(&ui, action);
        }
    });
}

fn save(ui: &AppWindow, state: &Held, mods: &Shared, name: String) {
    let (landing, listed) = (Rc::clone(state), Rc::clone(mods));

    state.borrow_mut().busy = true;
    face(ui, Action::Backup, SAVING_LABEL, Tone::StatusWarning);
    bridge::offload(ui, "mod-backup", move || backup::create(&name, |_| {}).inspect_err(|err| error!("The mod {name} could not be backed up: {err}")), move |ui, outcome| {
        let note = outcome.as_ref().map_or_else(Clone::clone, |files| format!("Saved {files} files to its backup"));

        settle(ui, &landing, Action::Backup, outcome.is_ok());
        sync(ui, &listed, &note);
    });
}

fn restore(ui: &AppWindow, state: &Held, mods: &Shared, context: &Rc<Context>, name: String) {
    let (landing, listed, ctx, restored) = (Rc::clone(state), Rc::clone(mods), Rc::clone(context), name.clone());

    state.borrow_mut().busy = true;
    face(ui, Action::Restore, RESTORING_LABEL, Tone::StatusWarning);
    bridge::offload(ui, "mod-restore", move || backup::restore(&name, |_| {}).inspect_err(|err| error!("The mod {name} could not be restored: {err}")), move |ui, outcome| {
        let note = outcome.as_ref().map_or_else(Clone::clone, |()| RESTORED_NOTE.to_owned());

        settle(ui, &landing, Action::Restore, outcome.is_ok());
        sync(ui, &listed, &note);

        if outcome.is_ok() {
            info!(name = restored, "Mod restored from its backup");
            super::touched(ui, &listed);
            super::refresh(ui, &listed, &ctx);

            if ctx.engine.mounted().as_deref() == Some(restored.as_str()) {
                let config = ctx.state.settings().scanner_config(ctx.engine.mounted());

                ctx.engine.rebuild(ui, config);
            }
        }
    });
}

pub fn wire(window: &AppWindow, mods: &Shared, context: &Rc<Context>) {
    let shown = window.global::<Mods>();
    let state: Held = Rc::new(RefCell::new(State::default()));

    let (listed, weak) = (Rc::clone(mods), window.as_weak());
    shown.on_open_manage(move || {
        if let Some(ui) = weak.upgrade().filter(|_| target(&listed).is_some()) {
            sync(&ui, &listed, "");
            ui.global::<Mods>().set_manage_open(true);
            ui.global::<Shell>().invoke_summon(DialogKind::ModsManage);
        }
    });

    let (held, listed, weak) = (Rc::clone(&state), Rc::clone(mods), window.as_weak());
    shown.on_manage_backup(move || {
        if let (Some(ui), Some(name), false) = (weak.upgrade(), target(&listed), held.borrow().busy) {
            save(&ui, &held, &listed, name);
        }
    });

    let (held, listed, ctx, weak) = (Rc::clone(&state), Rc::clone(mods), Rc::clone(context), window.as_weak());
    shown.on_manage_restore(move || {
        let (Some(ui), Some(name), false) = (weak.upgrade(), target(&listed), held.borrow().busy) else {
            return;
        };

        if held.borrow().armed {
            held.borrow_mut().armed = false;
            held.borrow().confirm.stop();

            return restore(&ui, &held, &listed, &ctx, name);
        }

        let (landing, inner) = (Rc::clone(&held), ui.as_weak());

        held.borrow_mut().armed = true;
        face(&ui, Action::Restore, CONFIRM_LABEL, Tone::Danger);
        held.borrow().confirm.start(TimerMode::SingleShot, Duration::from_millis(CONFIRM_MS), move || {
            landing.borrow_mut().armed = false;

            if let Some(ui) = inner.upgrade().filter(|_| !landing.borrow().busy) {
                rest(&ui, Action::Restore);
            }
        });
    });
}
