use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use tracing::{error, info};

use foundry::common::system::architecture;
use foundry::domains::import;
use foundry::systems::backup;

use crate::pages::Context;
use crate::{AppWindow, BackupRow, DialogKind, Settings, Shell, Tone, bridge};

const CREATE_LABEL: &str = "Create Database Backup";
const CREATED_LABEL: &str = "Created!";
const FAILED_LABEL: &str = "Failed!";
const READY_LABEL: &str = "Ready";
const DONE_LABEL: &str = "Done";
const UNKNOWN_DATE: &str = "Unknown";
const RESTORE_MARK: &str = "+";
const DELETE_MARK: &str = "\u{00d7}";
const CONFIRM_MARK: &str = "?";
const CONFIRM_MS: u64 = 2000;
const FLASH_MS: u64 = 2000;
const STATUS_MS: u64 = 3000;
const PROGRESS_MS: u64 = 100;
const KB: f64 = 1024.0;
const MB: f64 = KB * 1024.0;
const GB: f64 = MB * 1024.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Create,
    Restore,
}

impl Work {
    fn verb(self) -> &'static str {
        match self {
            Self::Create => "Creating",
            Self::Restore => "Restoring",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Restore,
    Delete,
}

struct Listed {
    name: String,
    saved: String,
    size: String,
}

#[derive(Default)]
struct State {
    rows: Vec<Listed>,
    game: bool,
    running: Option<(Work, String)>,
    deleting: bool,
    armed: Option<(Mark, String)>,
    progress: Arc<AtomicU32>,
    confirm: Timer,
    flash: Timer,
    settled: Timer,
    ticking: Timer,
}

type Shared = Rc<RefCell<State>>;

fn sized(size: u64) -> String {
    let size = size as f64;

    if size >= GB {
        format!("{:.1} GB", size / GB)
    } else if size >= MB {
        format!("{:.1} MB", size / MB)
    } else if size >= KB {
        format!("{:.1} KB", size / KB)
    } else {
        format!("{size:.1} B")
    }
}

fn listing() -> (Vec<Listed>, bool) {
    backup::tidy();

    let rows = backup::list()
        .into_iter()
        .map(|held| Listed { saved: held.saved.map_or_else(|| UNKNOWN_DATE.to_owned(), backup::stamp), size: sized(held.size), name: held.name })
        .collect();

    (rows, architecture::game_present())
}

fn run(work: Work, name: &str, emit: impl Fn(f32) + Sync) -> Result<(), String> {
    match work {
        Work::Create => backup::create(name, emit).map(|_| ()),
        Work::Restore => {
            backup::restore(name, emit)?;

            if backup::is_game(name) {
                import::forget_imports();
            }

            Ok(())
        }
    }
}

fn progress(work: Work, name: &str, ratio: f32) -> String {
    format!("{} \"{name}\" | {}%", work.verb(), (ratio.clamp(0.0, 1.0) * 100.0) as i32)
}

fn show(ui: &AppWindow, state: &Shared) {
    let settings = ui.global::<Settings>();
    let held = state.borrow();
    let mark = |wanted: Mark, name: &str, resting: &str| match held.armed.as_ref() {
        Some((armed, target)) if *armed == wanted && target == name => CONFIRM_MARK.into(),
        _ => resting.into(),
    };
    let rows: Vec<BackupRow> = held
        .rows
        .iter()
        .map(|row| BackupRow {
            name: row.name.as_str().into(),
            saved: row.saved.as_str().into(),
            size: row.size.as_str().into(),
            restore: mark(Mark::Restore, &row.name, RESTORE_MARK),
            remove: mark(Mark::Delete, &row.name, DELETE_MARK),
        })
        .collect();

    settings.set_backups(ModelRc::new(VecModel::from(rows)));
    settings.set_backup_game(held.game && held.running.is_none() && !held.deleting);
}

fn status(ui: &AppWindow, ratio: f32, label: &str) {
    let settings = ui.global::<Settings>();

    settings.set_backup_ratio(ratio);
    settings.set_backup_status(label.into());
}

fn refresh(ui: &AppWindow, state: &Shared) {
    let landing = Rc::clone(state);

    bridge::offload(ui, "backups", listing, move |ui, (rows, game)| {
        {
            let mut held = landing.borrow_mut();

            held.rows = rows;
            held.game = game;
        }

        show(ui, &landing);
    });
}

fn rest(ui: &AppWindow, state: &Shared) {
    let (landing, weak) = (Rc::clone(state), ui.as_weak());

    state.borrow().settled.start(TimerMode::SingleShot, Duration::from_millis(STATUS_MS), move || {
        if let Some(ui) = weak.upgrade().filter(|_| landing.borrow().running.is_none()) {
            status(&ui, 1.0, READY_LABEL);
        }
    });
}

fn flash(ui: &AppWindow, state: &Shared, passed: bool) {
    let settings = ui.global::<Settings>();
    let weak = ui.as_weak();

    settings.set_backup_create_label(if passed { CREATED_LABEL } else { FAILED_LABEL }.into());
    settings.set_backup_create_tone(if passed { Tone::StatusSuccess } else { Tone::StatusDanger });
    state.borrow().flash.start(TimerMode::SingleShot, Duration::from_millis(FLASH_MS), move || {
        if let Some(ui) = weak.upgrade() {
            let settings = ui.global::<Settings>();

            settings.set_backup_create_label(CREATE_LABEL.into());
            settings.set_backup_create_tone(Tone::Primary);
        }
    });
}

fn finish(ui: &AppWindow, state: &Shared, context: &Rc<Context>, outcome: Result<(), String>) {
    let Some((work, name)) = state.borrow_mut().running.take() else {
        return;
    };

    state.borrow().ticking.stop();

    match &outcome {
        Ok(()) => {
            info!(name, restored = work == Work::Restore, "Backup job finished");
            status(ui, 1.0, DONE_LABEL);
        }
        Err(reason) => {
            error!("The backup job for {name} failed: {reason}");
            status(ui, 1.0, &format!("Failed | {reason}"));
        }
    }

    if work == Work::Create {
        flash(ui, state, outcome.is_ok());
    }

    if work == Work::Restore && outcome.is_ok() {
        let config = context.state.settings().scanner_config(context.engine.mounted());

        context.engine.rebuild(ui, config);
    }

    rest(ui, state);
    refresh(ui, state);
}

fn start(ui: &AppWindow, state: &Shared, context: &Rc<Context>, work: Work, name: String) {
    let counter = Arc::new(AtomicU32::new(0f32.to_bits()));

    {
        let mut held = state.borrow_mut();

        held.armed = None;
        held.confirm.stop();
        held.settled.stop();
        held.progress = Arc::clone(&counter);
        held.running = Some((work, name.clone()));
    }

    status(ui, 0.0, &progress(work, &name, 0.0));
    show(ui, state);

    let (watched, weak, shown) = (Rc::clone(state), ui.as_weak(), name.clone());

    state.borrow().ticking.start(TimerMode::Repeated, Duration::from_millis(PROGRESS_MS), move || {
        if let Some(ui) = weak.upgrade().filter(|_| watched.borrow().running.is_some()) {
            let ratio = f32::from_bits(watched.borrow().progress.load(Ordering::Relaxed));

            status(&ui, ratio, &progress(work, &shown, ratio));
        }
    });

    let (landing, ctx) = (Rc::clone(state), Rc::clone(context));

    bridge::offload(
        ui,
        "backup",
        move || run(work, &name, |ratio| counter.store(ratio.to_bits(), Ordering::Relaxed)),
        move |ui, outcome| finish(ui, &landing, &ctx, outcome),
    );
}

fn request(ui: &AppWindow, state: &Shared, context: &Rc<Context>, mark: Mark, index: i32) {
    let wanted = {
        let held = state.borrow();

        if held.running.is_some() || held.deleting {
            return;
        }

        usize::try_from(index).ok().and_then(|index| held.rows.get(index)).map(|row| row.name.clone())
    };

    let Some(name) = wanted else {
        return;
    };

    let armed = (mark, name);

    if state.borrow().armed.as_ref() != Some(&armed) {
        let (landing, weak) = (Rc::clone(state), ui.as_weak());

        state.borrow_mut().armed = Some(armed);
        state.borrow().confirm.start(TimerMode::SingleShot, Duration::from_millis(CONFIRM_MS), move || {
            landing.borrow_mut().armed = None;

            if let Some(ui) = weak.upgrade() {
                show(&ui, &landing);
            }
        });

        return show(ui, state);
    }

    let (mark, name) = armed;

    state.borrow_mut().armed = None;
    state.borrow().confirm.stop();

    if mark == Mark::Restore {
        return start(ui, state, context, Work::Restore, name);
    }

    state.borrow_mut().deleting = true;
    show(ui, state);

    let landing = Rc::clone(state);

    bridge::offload(ui, "backup-delete", move || backup::delete(&name).inspect_err(|err| error!("The backup could not be deleted: {err}")), move |ui, outcome| {
        landing.borrow_mut().deleting = false;

        if let Err(reason) = outcome {
            status(ui, 1.0, &format!("Failed | {reason}"));
            rest(ui, &landing);
        }

        refresh(ui, &landing);
    });
}

pub fn wire(window: &AppWindow, context: &Rc<Context>) {
    let settings = window.global::<Settings>();
    let state: Shared = Rc::new(RefCell::new(State::default()));
    let on = |state: &Shared, context: &Rc<Context>, window: &AppWindow| (Rc::clone(state), Rc::clone(context), window.as_weak());

    let (held, _, weak) = on(&state, context, window);
    settings.on_open_backups(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<Settings>().set_backups_open(true);
            ui.global::<Shell>().invoke_summon(DialogKind::Backups);
            show(&ui, &held);
            refresh(&ui, &held);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_backup_create(move || {
        let ready = {
            let held = held.borrow();

            held.game && held.running.is_none() && !held.deleting
        };

        if let Some(ui) = weak.upgrade().filter(|_| ready) {
            start(&ui, &held, &ctx, Work::Create, architecture::GAME.to_owned());
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_backup_restore(move |index| {
        if let Some(ui) = weak.upgrade() {
            request(&ui, &held, &ctx, Mark::Restore, index);
        }
    });

    let (held, ctx, weak) = on(&state, context, window);
    settings.on_backup_delete(move |index| {
        if let Some(ui) = weak.upgrade() {
            request(&ui, &held, &ctx, Mark::Delete, index);
        }
    });
}
