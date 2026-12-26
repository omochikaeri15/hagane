use std::rc::Rc;

use dioxus::prelude::*;

use crate::platform::Platform;
use dioxus::core::spawn_forever;
use tracing::warn;

use crate::platform::edit::{AuditView, BcuCommand, BoardView, EditCommand, MergeBody, MergeView, Reach, Stroke};
use crate::platform::mods::ModCommand;
use crate::systems::context;
use crate::systems::lock;
use crate::widget::{Popup, Tip, drawer};

use super::{Caches, hold, state};

const TITLE: &str = "Manage Mod";
const WIDTH: f32 = 348.0;
const NARROW_WIDTH: f32 = 320.0;
const VIEWER_WIDTH: f32 = 640.0;
const FLASH_MS: u32 = 2000;
const CONFIRM_MS: u32 = 3000;
const CONFIRM_LABEL: &str = "Confirm?";
const FAILED_LABEL: &str = "Failed!";
const END_LABEL: &str = "End";
const END_CONFIRM_LABEL: &str = "Continue?";
const APPLY_LABEL: &str = "Apply";
const SKIP_LABEL: &str = "Skip";
const UNMOUNTED: &str = "Enable this mod first";
const BACKUP_HINT: &str = "Saves the whole mod as a backup\nReplaces the last backup\nA backup is deleted with its mod";
const RESTORE_HINT: &str = "Deletes every file in the mod and brings the backup back\nThe backup is kept";
const RESTORE_EMPTY_HINT: &str = "This mod has no backup yet";
const AUDIT_HINT: &str = "Compares every table in the mod to the game's\nShows each file's changes so you can pick what to take\nStages you changed are left alone";
const APPEND_HINT: &str = "Adds every row and column the game has that the mod doesn't\nNever changes what's already in the mod\nStages you changed are left alone";
const BCM_HINT: &str = "Merges another mod into this one\nNew files are added as they are\nFiles both mods changed are shown so you can pick what to keep";
const BCM_ACCEPT: &str = ".bcm";
const BCU_HINT: &str = "Brings a BCU pack's units, enemies, stages and art into this mod\nLists everything so you can say what each one replaces\nFiles and stats are rewritten for the game";
const BCU_ACCEPT: &str = ".bcuzip";
const BOARD_WIDTH: f32 = 720.0;
const PASSWORD_HINT: &str = "Password";
const UNLOCK_LABEL: &str = "Unlock";
const WRONG_LABEL: &str = "Incorrect!";
const FILL_LABEL: &str = "Fill Down";
const CLEAR_LABEL: &str = "Clear";
const IMPORT_LABEL: &str = "Import";
const MERGE_WIDTH: f32 = 720.0;
const WHOLE_NOTE: &str = "This file isnt a table\nIt can only be kept or taken whole";
const KILOBYTE: f64 = 1024.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Backup,
    Restore,
    Audit,
    Append,
    Bcm,
    Bcu,
}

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
            Self::Bcu => "Reading...",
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

#[derive(Clone, Copy)]
pub(super) struct Managing {
    pub(super) open: Signal<bool>,
    pub(super) audit_open: Signal<bool>,
    pub(super) audit: Signal<Option<Rc<AuditView>>>,
    pub(super) merge_open: Signal<bool>,
    pub(super) merge: Signal<Option<Rc<MergeView>>>,
    pub(super) board_open: Signal<bool>,
    pub(super) board: Signal<Option<Rc<BoardView>>>,
    busy: Signal<Option<Action>>,
    flash: Signal<Option<(Action, bool)>>,
    flash_round: Signal<u32>,
    note: Signal<String>,
}

impl Managing {
    pub(super) fn new() -> Self {
        Self {
            open: Signal::new(false),
            audit_open: Signal::new(false),
            audit: Signal::new(None),
            merge_open: Signal::new(false),
            merge: Signal::new(None),
            board_open: Signal::new(false),
            board: Signal::new(None),
            busy: Signal::new(None),
            flash: Signal::new(None),
            flash_round: Signal::new(0),
            note: Signal::new(String::new()),
        }
    }

    fn begin(self, action: Action) {
        let (mut busy, mut flash, mut note) = (self.busy, self.flash, self.note);

        busy.set(Some(action));
        flash.set(None);
        note.set(String::new());
    }

    pub(super) fn landed(self, platform: &Platform, text: String, passed: bool) {
        let (mut busy, mut note) = (self.busy, self.note);
        let action = busy.peek().unwrap_or(Action::Audit);

        busy.set(None);
        note.set(text);
        hold(platform, self.flash, self.flash_round, Some((action, passed)), None, FLASH_MS);
    }

    pub(super) fn viewing(self, view: Option<AuditView>) {
        let (mut audit, mut open, mut busy) = (self.audit, self.audit_open, self.busy);
        let shown = view.is_some();

        if shown {
            busy.set(None);
        }

        audit.set(view.map(Rc::new));

        if *open.peek() != shown {
            open.set(shown);
        }
    }

    pub(super) fn joining(self, view: Option<MergeView>) {
        let (mut merge, mut open, mut busy) = (self.merge, self.merge_open, self.busy);
        let shown = view.is_some();

        if shown {
            busy.set(None);
        }

        merge.set(view.map(Rc::new));

        if *open.peek() != shown {
            open.set(shown);
        }
    }

    pub(super) fn boarding(self, view: Option<BoardView>) {
        let (mut board, mut open, mut busy) = (self.board, self.board_open, self.busy);
        let shown = view.is_some();

        if shown && *busy.peek() == Some(Action::Bcu) {
            busy.set(None);
        }

        board.set(view.map(Rc::new));

        if *open.peek() != shown {
            open.set(shown);
        }
    }

    pub(super) fn failed(self, platform: &Platform, text: String) {
        if self.busy.peek().is_some() {
            self.landed(platform, text, false);
        }
    }

    fn refuse(self, text: &str) {
        let mut note = self.note;

        note.set(text.to_owned());
    }
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 { format!("1 {noun}") } else { format!("{count} {noun}s") }
}

#[component]
pub(super) fn Manage(caches: Caches) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let mods = state();
    let lock = lock::lock();
    let managing = mods.managing;
    let narrow = (drawer::drawers().narrow)();
    let mut confirming = use_signal(|| false);
    let mut confirm_round = use_signal(|| 0u32);
    let chosen = mods.chosen();
    let busy = (managing.busy)();
    let flash = (managing.flash)();
    let note = (managing.note)();
    let backed = chosen.as_ref().is_some_and(|info| info.backed);
    let enabled = chosen.as_ref().is_some_and(|info| (mods.enabled)().as_deref() == Some(&*info.id));
    let subject = chosen.as_ref().map(|info| info.id.clone());

    use_effect(use_reactive!(|subject| {
        let (mut busy, mut flash, mut note) = (managing.busy, managing.flash, managing.note);
        let mut open = managing.open;

        busy.set(None);
        flash.set(None);
        note.set(String::new());

        if subject.is_none() && *open.peek() {
            open.set(false);
        }
    }));

    let start = Callback::new({
        let (platform, caches) = (platform.clone(), caches.clone());

        move |action: Action| {
            let Some(info) = mods.chosen() else {
                return;
            };

            if action != Action::Backup && lock.refused() {
                return;
            }

            if action == Action::Restore {
                let next = *confirm_round.peek() + 1;

                confirm_round.set(next);

                if !confirming() {
                    confirming.set(true);

                    let sleeper = platform.clone();

                    spawn(async move {
                        sleeper.host().sleep(CONFIRM_MS).await;

                        if *confirm_round.peek() == next {
                            confirming.set(false);
                        }
                    });

                    return;
                }

                confirming.set(false);
            }

            if matches!(action, Action::Audit | Action::Append | Action::Bcm | Action::Bcu) && !enabled {
                managing.refuse(UNMOUNTED);

                return;
            }

            let config = settings.peek().scanner_config(None);
            let files = info.files;

            if matches!(action, Action::Bcm | Action::Bcu) {
                let choosing = platform.host().choose_file(if action == Action::Bcm { BCM_ACCEPT } else { BCU_ACCEPT });
                let (platform, caches) = (platform.clone(), caches.clone());

                spawn_forever(async move {
                    match choosing.await {
                        Ok(Some(chosen)) => {
                            managing.begin(action);

                            let command = match action {
                                Action::Bcu => EditCommand::Bcu(BcuCommand::Open { file: chosen.token, config: settings.peek().scanner_config(None) }),
                                _ => EditCommand::Merge { file: chosen.token },
                            };

                            mods.editing.send(mods, &platform, &caches, settings, command);
                        }
                        Ok(None) => {}
                        Err(fault) => warn!("A mod could not be picked for merging: {fault}"),
                    }
                });

                return;
            }

            managing.begin(action);

            match action {
                Action::Backup => mods.run(&platform, &caches, ModCommand::Backup(info.id.clone()), |_| {}, move |platform, outcome| match outcome {
                    Ok(()) => managing.landed(platform, format!("Saved {} to its backup", plural(files, "file")), true),
                    Err(reason) => managing.landed(platform, reason, false),
                }),
                Action::Restore => mods.run(&platform, &caches, ModCommand::Restore(info.id.clone()), |_| {}, move |platform, outcome| match outcome {
                    Ok(()) => managing.landed(platform, "Restored the mod from its backup".to_owned(), true),
                    Err(reason) => managing.landed(platform, reason, false),
                }),
                Action::Audit => mods.editing.send(mods, &platform, &caches, settings, EditCommand::Audit { config }),
                Action::Append => mods.editing.send(mods, &platform, &caches, settings, EditCommand::Append { config }),
                Action::Bcm | Action::Bcu => {}
            }
        }
    });
    let action = move |action: Action, hint: &'static str| {
        let flashed = flash.filter(|(held, _)| *held == action).map(|(_, passed)| passed);
        let ready = busy.is_none() && !(managing.audit_open)() && !(managing.merge_open)() && (action != Action::Restore || backed);
        let idle = if action == Action::Restore { "btn btn-danger manage-action" } else { "btn btn-primary manage-action" };
        let (label, class, pressable) = match (busy == Some(action), flashed) {
            (true, _) => (action.busy(), "btn btn-status-warning manage-action", false),
            (false, Some(true)) => (action.done(), "btn btn-status-success manage-action", false),
            (false, Some(false)) => (FAILED_LABEL, "btn btn-status-danger manage-action", false),
            (false, None) => (if action == Action::Restore && confirming() { CONFIRM_LABEL } else { action.idle() }, idle, true),
        };

        rsx! {
            Tip { text: hint.to_owned(), hover: true,
                button {
                    class: "{class}",
                    disabled: pressable && !ready,
                    onclick: move |_| {
                        if pressable {
                            start.call(action);
                        }
                    },
                    "{label}"
                }
            }
        }
    };

    rsx! {
        Popup { title: TITLE, open: managing.open, width: if narrow { NARROW_WIDTH } else { WIDTH }, class: "manage-popup",
            div { class: "manage-body",
                div { class: "manage-section",
                    div { class: "subsection-title", "Data" }
                    div { class: "manage-row",
                        {action(Action::Backup, BACKUP_HINT)}
                        {action(Action::Restore, if backed { RESTORE_HINT } else { RESTORE_EMPTY_HINT })}
                    }
                }
                div { class: "manage-section",
                    div { class: "subsection-title", "Import" }
                    div { class: "manage-row",
                        {action(Action::Bcm, BCM_HINT)}
                        {action(Action::Bcu, BCU_HINT)}
                    }
                }
                div { class: "manage-section",
                    div { class: "subsection-title", "Update" }
                    div { class: "manage-row",
                        {action(Action::Audit, AUDIT_HINT)}
                        {action(Action::Append, APPEND_HINT)}
                    }
                }
                if !note.is_empty() {
                    div { class: "manage-note", "{note}" }
                }
            }
        }
        Viewer { caches: caches.clone() }
        Merger { caches: caches.clone() }
        Board { caches }
    }
}

fn kilobytes(bytes: u64) -> String {
    format!("{:.1} KB", bytes as f64 / KILOBYTE)
}

fn side_mark(theirs: bool) -> &'static str {
    if theirs { "> " } else { "< " }
}

#[component]
fn Merger(caches: Caches) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let mods = state();
    let managing = mods.managing;
    let mut reach = use_signal(Reach::default);
    let mut ending = use_signal(|| false);
    let mut end_round = use_signal(|| 0u32);
    let open = (managing.merge_open)();
    let view = (managing.merge)();
    let sender = Callback::new({
        let (platform, caches) = (platform.clone(), caches.clone());

        move |command: EditCommand| mods.editing.send(mods, &platform, &caches, settings, command)
    });

    use_effect(use_reactive!(|open| {
        if !open && managing.merge.peek().is_some() {
            sender.call(EditCommand::Part);
        }
    }));

    let title = view.as_ref().map_or_else(String::new, |view| view.title.clone());
    let tabled = view.as_ref().is_some_and(|view| view.whole.is_none());
    let digits = view.as_ref().and_then(|view| view.lines.iter().filter_map(|line| line.number).max()).map_or(1, |widest| widest.to_string().len());
    let reached = reach();
    let choice = move |label: &'static str, active: bool, live: bool, press: EventHandler<()>| {
        let class = match (live, active) {
            (false, _) => "btn btn-inert merge-choice",
            (true, true) => "btn btn-toggle active merge-choice",
            (true, false) => "btn btn-toggle merge-choice",
        };

        rsx! {
            button { class: "{class}", disabled: !live, onclick: move |_| press.call(()), "{label}" }
        }
    };
    let sleeper = platform;

    rsx! {
        Popup { title, open: managing.merge_open, width: MERGE_WIDTH, class: "audit-popup",
            if let Some(view) = view.as_ref() {
                div { class: "audit-body merge-body",
                    match view.whole {
                        Some((mine, theirs)) => rsx! {
                            div { class: "console merge-whole",
                                div { class: "merge-note", "{WHOLE_NOTE}" }
                                div { class: "merge-sizes", "Mine {kilobytes(mine)}\nTheirs {kilobytes(theirs)}" }
                            }
                        },
                        None => rsx! {
                            div { class: "console audit-lines scroll", style: "--audit-gutter: {digits}ch;",
                                for (at, line) in view.lines.iter().enumerate() {
                                    match &line.body {
                                        MergeBody::Gap(text) | MergeBody::Same(text) => rsx! {
                                            div { key: "{at}", class: "audit-line gap",
                                                span { class: "audit-gutter", {line.number.map_or_else(String::new, |number| number.to_string())} }
                                                span { class: "audit-text", "  {text}" }
                                            }
                                        },
                                        MergeBody::Only { row, theirs, text, kept } => {
                                            let row = *row;
                                            let class = match (*theirs, *kept) {
                                                (false, false) => "audit-line merge-only mine",
                                                (false, true) => "audit-line merge-only mine kept",
                                                (true, false) => "audit-line merge-only theirs",
                                                (true, true) => "audit-line merge-only theirs kept",
                                            };

                                            rsx! {
                                                div { key: "{at}", class: "{class}", onclick: move |_| sender.call(EditCommand::Flip(row)),
                                                    span { class: "audit-gutter", {line.number.map_or_else(String::new, |number| number.to_string())} }
                                                    span { class: "audit-text", "{side_mark(*theirs)}{text}" }
                                                }
                                            }
                                        }
                                        MergeBody::Pair { row, theirs, pieces } => {
                                            let (row, theirs) = (*row, *theirs);
                                            let side = if theirs { "theirs" } else { "mine" };

                                            rsx! {
                                                div { key: "{at}", class: "audit-line merge-pair {side}",
                                                    span { class: "audit-gutter", {line.number.map_or_else(String::new, |number| number.to_string())} }
                                                    span { class: "merge-pieces",
                                                        span { class: "merge-mark", "{side_mark(theirs)}" }
                                                        for (order, piece) in pieces.iter().enumerate() {
                                                            match piece.column {
                                                                Some(column) => rsx! {
                                                                    span {
                                                                        key: "{order}",
                                                                        class: match (piece.picked, piece.clash) {
                                                                            (true, true) => "merge-chip picked clash",
                                                                            (true, false) => "merge-chip picked",
                                                                            (false, true) => "merge-chip clash",
                                                                            (false, false) => "merge-chip",
                                                                        },
                                                                        onclick: move |_| sender.call(EditCommand::Pick { row, column, theirs, reach: *reach.peek() }),
                                                                        "{piece.text}"
                                                                    }
                                                                },
                                                                None => rsx! { span { key: "{order}", class: "merge-joint", "{piece.text}" } },
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        },
                    }
                    div { class: "rule" }
                    div { class: "audit-queue",
                        {choice("Cell", tabled && reached == Reach::Cell, tabled, EventHandler::new(move |()| reach.set(Reach::Cell)))}
                        {choice("Row", tabled && reached == Reach::Row, tabled, EventHandler::new(move |()| reach.set(Reach::Row)))}
                        {choice("Column", tabled && reached == Reach::Column, tabled, EventHandler::new(move |()| reach.set(Reach::Column)))}
                        div { class: "merge-gap" }
                        {choice("Mine", view.mine, true, EventHandler::new(move |()| sender.call(EditCommand::Take { theirs: false })))}
                        {choice("Theirs", view.theirs, true, EventHandler::new(move |()| sender.call(EditCommand::Take { theirs: true })))}
                        div { class: "audit-spacer" }
                        button {
                            class: match (view.failed, view.pending) {
                                (true, _) => "btn btn-status-danger btn-popup-action",
                                (false, true) => "btn btn-success btn-popup-action",
                                (false, false) => "btn btn-danger btn-popup-action",
                            },
                            onclick: move |_| sender.call(EditCommand::Join),
                            {if view.failed { FAILED_LABEL } else if view.pending { APPLY_LABEL } else { SKIP_LABEL }}
                        }
                        button {
                            class: "btn btn-danger btn-popup-action",
                            onclick: move |_| {
                                let next = *end_round.peek() + 1;

                                end_round.set(next);

                                if !ending() {
                                    ending.set(true);

                                    let sleeper = sleeper.clone();

                                    spawn(async move {
                                        sleeper.host().sleep(CONFIRM_MS).await;

                                        if *end_round.peek() == next {
                                            ending.set(false);
                                        }
                                    });

                                    return;
                                }

                                ending.set(false);
                                sender.call(EditCommand::Part);
                            },
                            {if ending() { END_CONFIRM_LABEL } else { END_LABEL }}
                        }
                    }
                }
            }
        }
    }
}

fn line_class(stroke: Stroke, queued: bool) -> &'static str {
    match (stroke, queued) {
        (Stroke::Added, false) => "audit-line added",
        (Stroke::Added, true) => "audit-line added queued",
        (Stroke::Suggested, false) => "audit-line suggested",
        (Stroke::Suggested, true) => "audit-line suggested queued",
        (Stroke::Removed, false) => "audit-line removed",
        (Stroke::Removed, true) => "audit-line removed queued",
        (Stroke::Gap, _) => "audit-line gap",
        (Stroke::Kept, _) => "audit-line",
    }
}

fn sign(stroke: Stroke) -> char {
    match stroke {
        Stroke::Added => '+',
        Stroke::Suggested => '?',
        Stroke::Removed => '-',
        Stroke::Kept | Stroke::Gap => ' ',
    }
}

#[component]
fn Viewer(caches: Caches) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let mods = state();
    let managing = mods.managing;
    let mut picks = use_signal(|| (false, false, false));
    let mut ending = use_signal(|| false);
    let mut end_round = use_signal(|| 0u32);
    let open = (managing.audit_open)();
    let view = (managing.audit)();
    let sender = Callback::new({
        let (platform, caches) = (platform.clone(), caches.clone());

        move |command: EditCommand| mods.editing.send(mods, &platform, &caches, settings, command)
    });
    let title = view.as_ref().map_or_else(String::new, |view| view.title.clone());
    let shown = title.clone();

    use_effect(use_reactive!(|open| {
        if !open && managing.audit.peek().is_some() {
            sender.call(EditCommand::End);
        }
    }));

    use_effect(use_reactive!(|shown| {
        if !shown.is_empty() {
            picks.set((false, false, false));
            ending.set(false);
        }
    }));

    let (added, suggested, removed) = picks();
    let any = added || suggested || removed;
    let digits = view.as_ref().and_then(|view| view.lines.iter().filter_map(|line| line.number).max()).map_or(1, |widest| widest.to_string().len());
    let queued = move |stroke: Stroke| match stroke {
        Stroke::Added => added,
        Stroke::Suggested => suggested,
        Stroke::Removed => removed,
        Stroke::Kept | Stroke::Gap => false,
    };
    let queue = move |label: &'static str, active: bool, live: bool, flip: fn(&mut (bool, bool, bool))| {
        let class = match (live, active) {
            (false, _) => "btn btn-inert btn-popup-action",
            (true, true) => "btn btn-toggle active btn-popup-action",
            (true, false) => "btn btn-toggle btn-popup-action",
        };

        rsx! {
            button { class: "{class}", disabled: !live, onclick: move |_| flip(&mut picks.write()), "{label}" }
        }
    };
    let sleeper = platform;

    rsx! {
        Popup { title, open: managing.audit_open, width: VIEWER_WIDTH, class: "audit-popup",
            if let Some(view) = view.as_ref() {
                div { class: "audit-body",
                    div { class: "console audit-lines scroll", style: "--audit-gutter: {digits}ch;",
                        for (at, line) in view.lines.iter().enumerate() {
                            div { key: "{at}", class: line_class(line.stroke, queued(line.stroke)),
                                span { class: "audit-gutter", {line.number.map_or_else(String::new, |number| number.to_string())} }
                                span { class: "audit-text", "{sign(line.stroke)} {line.text}" }
                            }
                        }
                    }
                    div { class: "rule" }
                    div { class: "audit-queue",
                        {queue("Queue +", added, view.added > 0, |held| held.0 = !held.0)}
                        {queue("Queue ?", suggested, view.suggested > 0, |held| held.1 = !held.1)}
                        {queue("Queue -", removed, view.removed > 0, |held| held.2 = !held.2)}
                        div { class: "audit-spacer" }
                        button {
                            class: match (view.failed, any) {
                                (true, _) => "btn btn-status-danger btn-popup-action",
                                (false, true) => "btn btn-success btn-popup-action",
                                (false, false) => "btn btn-danger btn-popup-action",
                            },
                            onclick: move |_| sender.call(EditCommand::Settle { added, suggested, removed }),
                            {if view.failed { FAILED_LABEL } else if any { APPLY_LABEL } else { SKIP_LABEL }}
                        }
                        button {
                            class: "btn btn-danger btn-popup-action",
                            onclick: move |_| {
                                let next = *end_round.peek() + 1;

                                end_round.set(next);

                                if !ending() {
                                    ending.set(true);

                                    let sleeper = sleeper.clone();

                                    spawn(async move {
                                        sleeper.host().sleep(CONFIRM_MS).await;

                                        if *end_round.peek() == next {
                                            ending.set(false);
                                        }
                                    });

                                    return;
                                }

                                ending.set(false);
                                sender.call(EditCommand::End);
                            },
                            {if ending() { END_CONFIRM_LABEL } else { END_LABEL }}
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Board(caches: Caches) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let mods = state();
    let managing = mods.managing;
    let editing = mods.editing;
    let narrow = (drawer::drawers().narrow)();
    let mut password = use_signal(String::new);
    let mut typed = editing.typed;
    let open = (managing.board_open)();
    let view = (managing.board)();
    let texts = typed();
    let sender = Callback::new({
        let (platform, caches) = (platform.clone(), caches.clone());

        move |command: BcuCommand| editing.send(mods, &platform, &caches, settings, EditCommand::Bcu(command))
    });

    use_effect(use_reactive!(|open| {
        if !open && managing.board.peek().is_some() {
            password.set(String::new());
            sender.call(BcuCommand::Leave);
        }
    }));

    let title = view.as_ref().map_or_else(String::new, |view| view.title.clone());

    rsx! {
        Popup { title, open: managing.board_open, width: if narrow { NARROW_WIDTH } else { BOARD_WIDTH }, class: "board-popup",
            if let Some(view) = view.as_ref() {
                div { class: "board-body",
                    if !view.alert.is_empty() {
                        div { class: "board-alert", "{view.alert}" }
                    }
                    if view.locked {
                        div { class: "board-lock",
                            input { class: "input board-password", r#type: "password", placeholder: "{PASSWORD_HINT}", value: "{password}", oninput: move |event| password.set(event.value()) }
                            button { class: if view.wrong { "btn btn-danger" } else { "btn btn-primary" }, onclick: move |_| sender.call(BcuCommand::Unlock(password.peek().clone())), if view.wrong { "{WRONG_LABEL}" } else { "{UNLOCK_LABEL}" } }
                        }
                    } else if !view.lines.is_empty() {
                        div { class: "board-prompt", "{view.prompt}" }
                        div { class: "board-lines console scroll",
                            for (at, line) in view.lines.iter().enumerate() {
                                {
                                    let row = at as u32;
                                    let tone = match line.passed {
                                        Some(true) => "board-status passed",
                                        Some(false) => "board-status failed",
                                        None => "board-status",
                                    };

                                    rsx! {
                                        div { key: "{at}", class: if view.current == Some(row) { "board-line current" } else { "board-line" },
                                            span { class: "board-kind", "{line.kind}" }
                                            span { class: "board-name", "{line.name}" }
                                            input {
                                                class: "input board-input",
                                                r#type: "text",
                                                placeholder: "{line.hint}",
                                                disabled: !line.open,
                                                value: texts.get(&row).cloned().unwrap_or_else(|| line.typed.clone()),
                                                onfocus: move |_| sender.call(BcuCommand::Focus(row)),
                                                oninput: move |event| {
                                                    let value = event.value();

                                                    typed.write().insert(row, value.clone());
                                                    sender.call(BcuCommand::Aim { row, typed: value });
                                                },
                                            }
                                            span { class: "{tone}", "{line.status}" }
                                        }
                                    }
                                }
                            }
                        }
                        if !view.notes.is_empty() {
                            div { class: "board-notes scroll",
                                for (at, note) in view.notes.iter().enumerate() {
                                    div { key: "{at}", class: if note.grave { "board-note grave" } else { "board-note" }, "{note.text}" }
                                }
                            }
                        }
                        div { class: "board-actions",
                            button { class: "btn btn-neutral", disabled: view.current.is_none(), onclick: move |_| sender.call(BcuCommand::Fill), "{FILL_LABEL}" }
                            button { class: "btn btn-neutral", onclick: move |_| sender.call(BcuCommand::Clear), "{CLEAR_LABEL}" }
                            button { class: "btn btn-success", onclick: move |_| sender.call(BcuCommand::Import), "{IMPORT_LABEL}" }
                        }
                    }
                }
            }
        }
    }
}
