mod audit;
mod bcu;
mod merge;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use tracing::{error, info};

use foundry::common::architecture;
use foundry::common::glyphs;
use foundry::domains::mods::update::{self, Summary};
use foundry::systems::backup;

use crate::pages::Context;
use crate::{ActionFace, AppWindow, DialogKind, Mods, Shell, Tone, bridge};

use super::{Shared, finder};

const FAILED_LABEL: &str = "Failed!";
const CONFIRM_LABEL: &str = "Confirm?";
const RESTORED_NOTE: &str = "Restored the mod from its backup";
const NO_BACKUP_NOTE: &str = "This mod has no backup yet";
const STAGES_LOADING: &str = "Stages are still loading\nTry again in a moment";
const SCANNING: &str = "The game data is still loading\\nTry again in a moment";
const MOUNTING: &str = "The mod is still mounting\nTry again in a moment";
const CONFIRM_MS: u64 = 2000;
const FLASH_MS: u64 = 2000;
const CHAR_WIDTH: f32 = 7.5;
const LINE_PADDING: f32 = 8.0;
const GUTTER_GAP: f32 = 10.0;
const CONTEXT: usize = 3;
const END_LABEL: &str = "End";
const END_CONFIRM_LABEL: &str = "Continue?";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Backup,
    Restore,
    Bcm,
    Bcu,
    Audit,
    Append,
}

const ACTIONS: [Action; 6] = [Action::Backup, Action::Restore, Action::Bcm, Action::Bcu, Action::Audit, Action::Append];

impl Action {
    fn idle(self) -> &'static str {
        match self {
            Self::Backup => "Backup",
            Self::Restore => "Restore",
            Self::Audit => "Audit",
            Self::Append => "Append",
            Self::Bcm => "BCM",
            Self::Bcu => "BCU",
        }
    }

    fn busy(self) -> &'static str {
        match self {
            Self::Backup => "Saving...",
            Self::Restore => "Restoring...",
            Self::Audit => "Comparing...",
            Self::Append => "Appending...",
            Self::Bcm => "Merging...",
            Self::Bcu => "Importing...",
        }
    }

    fn done(self) -> &'static str {
        match self {
            Self::Backup => "Saved!",
            Self::Restore => "Restored!",
            Self::Audit => "Audited!",
            Self::Append => "Appended!",
            Self::Bcm => "Merged!",
            Self::Bcu => "Imported!",
        }
    }
}

struct Verdict {
    note: String,
    passed: bool,
    changed: bool,
    flash: bool,
}

impl Verdict {
    fn quiet() -> Self {
        Self { note: String::new(), passed: true, changed: false, flash: false }
    }

    fn refused(reason: &str) -> Self {
        Self { note: reason.to_owned(), passed: false, changed: false, flash: true }
    }
}

#[derive(Default)]
struct State {
    busy: Option<Action>,
    armed: bool,
    flash: Option<(Action, bool)>,
    subject: Option<String>,
    note: String,
    confirm: Timer,
    flashing: Timer,
}

#[derive(Clone)]
struct Hub {
    state: Rc<RefCell<State>>,
    audit: Rc<RefCell<audit::State>>,
    merge: Rc<RefCell<merge::State>>,
    bcu: Rc<RefCell<bcu::State>>,
    mods: Shared,
    ctx: Rc<Context>,
}

impl Hub {
    fn target(&self) -> Option<String> {
        self.mods.borrow().data.selected_mod.clone()
    }

    fn engaged(&self) -> bool {
        self.audit.borrow().viewing() || self.merge.borrow().active() || self.bcu.borrow().active()
    }
}

fn plural(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ if noun.ends_with('h') => format!("{count} {noun}es"),
        _ if noun.ends_with('y') => format!("{count} {}ies", noun.trim_end_matches('y')),
        _ => format!("{count} {noun}s"),
    }
}

fn spared(count: usize) -> Option<String> {
    (count > 0).then(|| format!("Left {} alone", plural(count, "changed stage")))
}

fn columns(text: &str) -> f32 {
    text.chars().map(|glyph| if glyphs::ideograph(glyph) { 2.0 } else { 1.0 }).sum()
}

fn span(gutter: usize, widest: f32) -> (f32, f32) {
    let gutter = CHAR_WIDTH * gutter.max(1) as f32;

    (gutter, LINE_PADDING * 2.0 + gutter + GUTTER_GAP + CHAR_WIDTH * widest)
}

fn appended(summary: Summary) -> String {
    let mut lines = match summary.files {
        0 => vec!["Nothing to append".to_owned()],
        files => vec![format!("Updated {}", plural(files, "file")), format!("Added {}, widened {}", plural(summary.added, "row"), plural(summary.suggested, "row"))],
    };

    lines.extend(spared(summary.spared));

    if summary.failed > 0 {
        lines.push(format!("{} couldn't be written, check the log", plural(summary.failed, "file")));
    }

    lines.join("\n")
}

fn paint(ui: &AppWindow, hub: &Hub) {
    let state = hub.state.borrow();
    let backed = hub.target().is_some_and(|name| backup::held(&name));
    let free = state.busy.is_none() && !hub.engaged();
    let faces: Vec<ActionFace> = ACTIONS
        .iter()
        .map(|action| {
            let flashed = state.flash.filter(|(held, _)| held == action).map(|(_, passed)| passed);
            let resting = if *action == Action::Restore { Tone::Danger } else { Tone::Primary };
            let (label, tone) = match (state.busy == Some(*action), flashed) {
                (true, _) => (action.busy(), Tone::StatusWarning),
                (false, Some(true)) => (action.done(), Tone::StatusSuccess),
                (false, Some(false)) => (FAILED_LABEL, Tone::StatusDanger),
                (false, None) if *action == Action::Restore && state.armed => (CONFIRM_LABEL, resting),
                (false, None) => (action.idle(), resting),
            };

            ActionFace { label: label.into(), tone, enabled: tone != resting || (free && (*action != Action::Restore || backed)) }
        })
        .collect();
    let note = if state.note.is_empty() && !backed { NO_BACKUP_NOTE } else { state.note.as_str() };
    let shown = ui.global::<Mods>();

    shown.set_manage_actions(ModelRc::new(VecModel::from(faces)));
    shown.set_manage_note(note.into());
}

fn reload(ui: &AppWindow, hub: &Hub) {
    super::touched(ui, &hub.mods);
    super::refresh(ui, &hub.mods, &hub.ctx);

    let subject = hub.state.borrow().subject.clone();

    if subject.is_some() && hub.ctx.engine.mounted() == subject {
        let config = hub.ctx.state.settings().scanner_config(hub.ctx.engine.mounted());

        hub.ctx.engine.rebuild(ui, config);
    }
}

fn conclude(ui: &AppWindow, hub: &Hub, action: Action, verdict: Verdict) {
    hub.state.borrow_mut().busy = None;

    if verdict.changed {
        reload(ui, hub);
    }

    if verdict.flash {
        let (landing, weak) = (hub.clone(), ui.as_weak());

        {
            let mut state = hub.state.borrow_mut();

            state.note = verdict.note;
            state.flash = Some((action, verdict.passed));
        }

        hub.state.borrow().flashing.start(TimerMode::SingleShot, Duration::from_millis(FLASH_MS), move || {
            landing.state.borrow_mut().flash = None;

            if let Some(ui) = weak.upgrade() {
                paint(&ui, &landing);
            }
        });
    }

    paint(ui, hub);
}

fn launch(ui: &AppWindow, hub: &Hub, action: Action) {
    {
        let mut state = hub.state.borrow_mut();

        state.busy = Some(action);
        state.subject = hub.target();
        state.flash = None;
        state.armed = false;
        state.note.clear();
        state.confirm.stop();
        state.flashing.stop();
    }

    paint(ui, hub);
}

fn grounds(ui: &AppWindow, hub: &Hub) -> Option<HashSet<Box<str>>> {
    let vault = hub.ctx.engine.vault();
    let bundle = hub.ctx.catalogs.stages().ready();
    let spared: HashSet<Box<str>> = bundle.iter().flat_map(|bundle| bundle.registry.grounds.values().cloned()).collect();

    if spared.is_empty() && vault.vfs.count(architecture::GAME) > 0 {
        let config = hub.ctx.state.settings().scanner_config(hub.ctx.engine.mounted());

        hub.ctx.catalogs.load_stages(ui, &hub.ctx.engine, config);

        return None;
    }

    Some(spared)
}

fn confirm(ui: &AppWindow, hub: &Hub) {
    let (landing, weak) = (hub.clone(), ui.as_weak());

    hub.state.borrow_mut().armed = true;
    hub.state.borrow().confirm.start(TimerMode::SingleShot, Duration::from_millis(CONFIRM_MS), move || {
        landing.state.borrow_mut().armed = false;

        if let Some(ui) = weak.upgrade() {
            paint(&ui, &landing);
        }
    });
    paint(ui, hub);
}

fn start(ui: &AppWindow, hub: &Hub, action: Action) {
    if hub.state.borrow().busy.is_some() || hub.engaged() {
        return;
    }

    let Some(name) = hub.target() else {
        return;
    };

    if let Some(reason) = hub.ctx.barred() {
        return conclude(ui, hub, action, Verdict::refused(reason));
    }

    if action == Action::Restore {
        if !backup::held(&name) {
            return;
        }

        if !hub.state.borrow().armed {
            return confirm(ui, hub);
        }
    }

    if matches!(action, Action::Bcm | Action::Bcu) && hub.mods.borrow().mounting {
        return conclude(ui, hub, action, Verdict::refused(MOUNTING));
    }

    if action == Action::Bcu && finder::scans(&hub.ctx).is_none() {
        let config = hub.ctx.state.settings().scanner_config(hub.ctx.engine.mounted());

        hub.ctx.catalogs.load_stages(ui, &hub.ctx.engine, config);

        return conclude(ui, hub, action, Verdict::refused(SCANNING));
    }

    let spared = match action {
        Action::Audit | Action::Append => match grounds(ui, hub) {
            Some(spared) => spared,
            None => return conclude(ui, hub, action, Verdict::refused(STAGES_LOADING)),
        },
        _ => HashSet::new(),
    };
    let vault = hub.ctx.engine.vault();
    let landing = hub.clone();

    launch(ui, hub, action);

    match action {
        Action::Backup => bridge::offload(ui, "mod-backup", move || backup::create(&name, |_| {}).inspect_err(|err| error!("The mod {name} could not be backed up: {err}")), move |ui, outcome| {
            let passed = outcome.is_ok();
            let note = outcome.map_or_else(|reason| reason, |files| format!("Saved {} to its backup", plural(files, "file")));

            conclude(ui, &landing, action, Verdict { note, passed, changed: false, flash: true });
        }),
        Action::Restore => bridge::offload(ui, "mod-restore", move || backup::restore(&name, |_| {}).inspect_err(|err| error!("The mod {name} could not be restored: {err}")), move |ui, outcome| {
            let passed = outcome.is_ok();
            let note = outcome.map_or_else(|reason| reason, |()| RESTORED_NOTE.to_owned());

            info!(passed, "Mod restore finished");
            conclude(ui, &landing, action, Verdict { note, passed, changed: passed, flash: true });
        }),
        Action::Append => bridge::offload(ui, "mod-append", move || update::append(&vault.vfs, &name, &spared).inspect_err(|err| error!("The mod {name} could not be appended to: {err}")), move |ui, outcome| {
            let passed = outcome.as_ref().is_ok_and(|summary| summary.failed == 0);
            let changed = outcome.as_ref().is_ok_and(|summary| summary.files > 0);
            let note = outcome.map_or_else(|reason| reason, appended);

            conclude(ui, &landing, action, Verdict { note, passed, changed, flash: true });
        }),
        Action::Audit => bridge::offload(ui, "mod-survey", move || update::survey(&vault.vfs, &name, &spared).inspect_err(|err| error!("The mod {name} could not be surveyed: {err}")), move |ui, outcome| audit::surveyed(ui, &landing, outcome)),
        Action::Bcm => merge::begin(ui, hub),
        Action::Bcu => bcu::begin(ui, hub),
    }
}

pub fn wire(window: &AppWindow, mods: &Shared, context: &Rc<Context>) {
    let shown = window.global::<Mods>();
    let hub = Hub { state: Rc::default(), audit: Rc::default(), merge: Rc::default(), bcu: Rc::default(), mods: Rc::clone(mods), ctx: Rc::clone(context) };

    paint(window, &hub);

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_open_manage(move || {
        if let Some(ui) = weak.upgrade().filter(|_| held.target().is_some()) {
            paint(&ui, &held);
            ui.global::<Mods>().set_manage_open(true);
            ui.global::<Shell>().invoke_summon(DialogKind::ModsManage);
        }
    });

    let (held, weak) = (hub.clone(), window.as_weak());
    shown.on_manage_start(move |index| {
        if let (Some(ui), Some(action)) = (weak.upgrade(), usize::try_from(index).ok().and_then(|index| ACTIONS.get(index))) {
            start(&ui, &held, *action);
        }
    });

    audit::wire(window, &hub);
    merge::wire(window, &hub);
    bcu::wire(window, &hub);
}
