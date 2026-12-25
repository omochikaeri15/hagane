mod bcu;
mod merge;

use std::collections::HashSet;
use std::sync::Arc;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, responsive, row, rule, scrollable, space, text, Column};
use iced::{widget, Background, Color, Element, Font, Length, Padding, Size, Task, Theme};
use iced::widget::text::Shaping;

use foundry::common::architecture;
use foundry::domains::mods::bcu::Seat;
use foundry::domains::mods::update::{self, Audit, Entry, Mark, Picks, Shown, Summary, Survey, Tally};
use foundry::domains::stage::StageRegistry;
use foundry::systems::backup;
use foundry::Vault;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_SHORT_LABEL, FAILURE_LABEL};
use crate::common::glyphs;
use crate::common::row_window::{self, RowWindow};
use crate::common::watcher;
use crate::domains::studio::Muster;
use crate::widget::{hover_hint, popup, smooth_scroll, subsection};

use super::{POPUP_PADDING, RULE_PADDING, RULE_THICKNESS, SCROLLBAR_GAP};

pub(super) use bcu::Wishes;

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::ModManage, Size::new(348.0, 334.0));
const VIEWER: popup::Spec = popup::Spec::new(popup::Kind::ModAudit, Size::new(640.0, 460.0));

const ACTION_WIDTH: f32 = 154.0;
const ACTION_GAP: f32 = 8.0;
const SECTION_GAP: f32 = 14.0;
const NOTE_SIZE: f32 = 13.0;

const QUEUE_WIDTH: f32 = theme::POPUP_ACTION_BUTTON_WIDTH;

const CONTEXT: usize = 3;
const LINE_SIZE: f32 = 12.0;
const LINE_HEIGHT: f32 = 18.0;
const LINE_PADDING: f32 = 8.0;
const CHAR_WIDTH: f32 = LINE_SIZE * 0.65;
const GUTTER_GAP: f32 = 10.0;
const SCROLL_TAIL: f32 = 14.0;
const SCROLLBAR_ALLOWANCE: f32 = 14.0;
const SCROLLBAR_WIDTH: f32 = 6.0;
const SCROLLBAR_MARGIN: f32 = 2.0;
const TINT_IDLE: f32 = 0.08;
const TINT_QUEUED: f32 = 0.24;

const BACKUP_HINT: &str = "Saves the whole mod as a backup\nReplaces the last backup\nManage backups under Settings > Files > Disk";
const RESTORE_HINT: &str = "Deletes every file in the mod and brings the backup back\nThe backup is kept";
const RESTORE_EMPTY_HINT: &str = "This mod has no backup yet";
const AUDIT_HINT: &str = "Compares every table in the mod to the game's\nShows each file's changes so you can pick what to take\nStages you changed are left alone";
const APPEND_HINT: &str = "Adds every row and column the game has that the mod doesn't\nNever changes what's already in the mod\nStages you changed are left alone";
const BCM_HINT: &str = "Merges another mod into this one\nNew files are added as they are\nFiles both mods changed are shown so you can pick what to keep";
const BCU_HINT: &str = "Brings a BCU pack's units, enemies, stages and art into this mod\nLists everything so you can say what each one replaces\nFiles and stats are rewritten for the game";
const END_LABEL: &str = "End";
const END_CONFIRM_LABEL: &str = "Continue?";
const MOUNTING: &str = "The mod is still mounting\nTry again in a moment";
const STAGES_LOADING: &str = "Stages are still loading\nTry again in a moment";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Backup,
    Restore,
    Audit,
    Append,
    Bcm,
    Bcu,
}

pub(super) struct Verdict {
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
        Self { note: reason.to_string(), passed: false, changed: false, flash: true }
    }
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

#[derive(Debug, Clone)]
pub enum Outcome {
    BackedUp(Result<usize, String>),
    Restored(Result<(), String>),
    Appended(Result<Summary, String>),
    Surveyed(Result<Survey, String>),
    Compared(Result<Option<Arc<Audit>>, String>),
    Applied(Result<(), String>),
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Viewer(popup::Message),
    Open,
    Start(Action),
    RestoreExpired,
    Finished(u64, Outcome),
    Queue(Mark),
    Settle,
    End,
    EndExpired,
    Scrolled(f32),
    FlashExpired,
    RefusalExpired,
    Merge(merge::Message),
    Bcu(bcu::Message),
}

impl Message {
    pub(super) fn writes(&self) -> bool {
        match self {
            Message::Start(_) | Message::Settle => true,
            Message::Merge(msg) => msg.writes(),
            Message::Bcu(msg) => msg.writes(),
            _ => false,
        }
    }
}

struct Line {
    gutter: String,
    body: String,
    mark: Option<Mark>,
    shaping: Shaping,
}

pub struct State {
    pub is_open: bool,
    popup: popup::State,
    viewer: popup::State,
    target: Option<String>,
    epoch: u64,
    busy: Option<Action>,
    flash: Slot<(Action, bool)>,
    confirm: Slot<()>,
    refusal: Slot<()>,
    ending: Slot<()>,
    backed: bool,
    note: String,
    entries: Vec<Entry>,
    cursor: usize,
    changed: usize,
    spared: usize,
    audit: Option<Arc<Audit>>,
    lines: Vec<Line>,
    title: String,
    picks: Picks,
    settling: bool,
    offset: f32,
    widest: f32,
    gutter: f32,
    list: widget::Id,
    remount: Option<String>,
    restored: bool,
    merge: merge::State,
    bcu: bcu::State,
}

impl Default for State {
    fn default() -> Self {
        Self {
            is_open: false,
            popup: popup::State::default(),
            viewer: popup::State::default(),
            target: None,
            epoch: 0,
            busy: None,
            flash: Slot::default(),
            confirm: Slot::default(),
            refusal: Slot::default(),
            ending: Slot::default(),
            backed: false,
            note: String::new(),
            entries: Vec::new(),
            cursor: 0,
            changed: 0,
            spared: 0,
            audit: None,
            lines: Vec::new(),
            title: String::new(),
            picks: Picks::default(),
            settling: false,
            offset: 0.0,
            widest: 0.0,
            gutter: 0.0,
            list: widget::Id::unique(),
            remount: None,
            restored: false,
            merge: merge::State::default(),
            bcu: bcu::State::default(),
        }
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

fn appended(summary: Summary) -> String {
    let mut lines = match summary.files {
        0 => vec!["Nothing to append".to_string()],
        files => vec![
            format!("Updated {}", plural(files, "file")),
            format!("Added {}, widened {}", plural(summary.added, "row"), plural(summary.suggested, "row")),
        ],
    };

    lines.extend(spared(summary.spared));

    if summary.failed > 0 {
        lines.push(format!("{} couldn't be written, check the log", plural(summary.failed, "file")));
    }

    lines.join("\n")
}

impl State {
    pub(super) fn follow(&mut self, target: Option<&str>) {
        if self.target.as_deref() == target {
            return;
        }

        if self.changed > 0 || self.merge.touched() || self.bcu.touched() {
            self.remount = self.target.take();
        }

        self.epoch += 1;
        self.target = target.map(str::to_owned);
        self.backed = target.is_some_and(backup::held);
        self.busy = None;
        self.flash.clear();
        self.confirm.clear();
        self.note.clear();
        self.leave();
        self.merge.reset(target);
        self.bcu.reset(target);

        if target.is_none() {
            self.is_open = false;
        }
    }

    pub(super) fn auditing(&self) -> bool {
        self.audit.is_some()
    }

    pub(super) fn merging(&self) -> bool {
        self.merge.viewing()
    }

    pub(super) fn asking(&self) -> bool {
        self.bcu.asking()
    }

    pub(super) fn placing(&self) -> bool {
        self.bcu.placing()
    }

    pub(super) fn aim_at(&mut self, muster: &Muster<'_>, stages: &StageRegistry) {
        self.bcu.aim_at(muster, stages);
    }

    pub(super) fn take_wishes(&mut self) -> Option<bcu::Wishes> {
        self.bcu.take_wishes()
    }

    pub(super) fn granted(&mut self, epoch: u64, made: Vec<Result<Seat, String>>, vault: &Arc<Vault>) -> Task<Message> {
        self.bcu.granted(epoch, made, vault).map(Message::Bcu)
    }

    pub(super) fn take_refresh(&mut self) -> bool {
        self.bcu.take_refresh()
    }

    fn engaged(&self) -> bool {
        self.auditing() || self.merge.active() || self.bcu.active()
    }

    fn conclude(&mut self, action: Action, verdict: Option<Verdict>) -> Task<Message> {
        let Some(verdict) = verdict else {
            return Task::none();
        };

        self.busy = None;

        if verdict.changed {
            self.remount = self.target.clone();
        }

        if !verdict.flash {
            return Task::none();
        }

        self.note = verdict.note;
        self.flash.set((action, verdict.passed), Message::FlashExpired)
    }

    pub(super) fn take_remount(&mut self) -> Option<String> {
        self.remount.take()
    }

    pub(super) fn take_restored(&mut self) -> bool {
        std::mem::take(&mut self.restored)
    }

    fn leave(&mut self) {
        self.entries.clear();
        self.cursor = 0;
        self.changed = 0;
        self.spared = 0;
        self.audit = None;
        self.lines.clear();
        self.picks = Picks::default();
        self.settling = false;
        self.refusal.clear();
        self.ending.clear();
    }

    fn close(&mut self, headline: &str) {
        let total = self.entries.len();

        if self.changed > 0 {
            self.remount = self.target.clone();
        }

        self.note = [format!("{headline}\nChanged {} of {total}", plural(self.changed, "file"))]
            .into_iter()
            .chain(spared(self.spared))
            .collect::<Vec<String>>()
            .join("\n");
        self.busy = None;
        self.leave();
    }

    pub fn update(&mut self, message: Message, vault: &Arc<Vault>, stages: &StageRegistry, enforce: bool, locked: bool, barred: Option<&'static str>) -> Task<Message> {
        match message {
            Message::Merge(merge::Message::Picked(Some(_))) if locked => self.conclude(Action::Bcm, Some(Verdict::refused(MOUNTING))),
            Message::Bcu(bcu::Message::Picked(Some(_))) if locked => self.conclude(Action::Bcu, Some(Verdict::refused(MOUNTING))),
            Message::Merge(msg) => {
                let (task, verdict) = self.merge.update(msg, vault, enforce);

                Task::batch([task.map(Message::Merge), self.conclude(Action::Bcm, verdict)])
            }
            Message::Bcu(msg) => {
                let (task, verdict) = self.bcu.update(msg, vault);

                Task::batch([task.map(Message::Bcu), self.conclude(Action::Bcu, verdict)])
            }
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                }

                Task::none()
            }
            Message::Viewer(msg) => {
                if self.viewer.update(msg, VIEWER) && self.auditing() {
                    self.epoch += 1;
                    self.close("Audit stopped");
                }

                Task::none()
            }
            Message::Open => {
                self.is_open = true;
                self.backed = self.target.as_deref().is_some_and(backup::held);
                popup::raise(POPUP.kind());

                Task::none()
            }
            Message::Start(action) => {
                if let Some(reason) = barred {
                    return self.conclude(action, Some(Verdict::refused(reason)));
                }

                self.start(action, vault, stages)
            }
            Message::RestoreExpired => {
                self.confirm.expire();
                Task::none()
            }
            Message::Finished(epoch, outcome) => {
                if epoch != self.epoch {
                    return Task::none();
                }

                self.finish(outcome)
            }
            Message::Queue(mark) => {
                if self.settling {
                    return Task::none();
                }

                match mark {
                    Mark::Added => self.picks.added = !self.picks.added,
                    Mark::Suggested => self.picks.suggested = !self.picks.suggested,
                    Mark::Removed => self.picks.removed = !self.picks.removed,
                    Mark::Kept => {}
                }

                Task::none()
            }
            Message::Settle => self.settle(),
            Message::End => {
                if self.settling || !self.auditing() {
                    return Task::none();
                }

                if !self.ending.is_set() {
                    return self.ending.set((), Message::EndExpired);
                }

                self.epoch += 1;
                self.close("Audit ended");

                Task::none()
            }
            Message::EndExpired => {
                self.ending.expire();
                Task::none()
            }
            Message::Scrolled(offset) => {
                self.offset = offset;
                Task::none()
            }
            Message::FlashExpired => {
                self.flash.expire();
                Task::none()
            }
            Message::RefusalExpired => {
                self.refusal.expire();
                Task::none()
            }
        }
    }

    fn start(&mut self, action: Action, vault: &Arc<Vault>, stages: &StageRegistry) -> Task<Message> {
        if self.busy.is_some() || self.engaged() {
            return Task::none();
        }

        let Some(name) = self.target.clone() else {
            return Task::none();
        };



        if action == Action::Restore {
            if !self.backed {
                return Task::none();
            }

            if !self.confirm.is_set() {
                return self.confirm.set((), Message::RestoreExpired);
            }
        }

        let updating = matches!(action, Action::Audit | Action::Append);
        let spared: HashSet<Box<str>> = if updating { stages.grounds.values().cloned().collect() } else { HashSet::new() };

        if updating && spared.is_empty() && vault.vfs.count(architecture::GAME) > 0 {
            self.note = STAGES_LOADING.to_string();
            return Task::none();
        }

        let vault = Arc::clone(vault);

        let job: Box<dyn FnOnce() -> Outcome + Send> = match action {
            Action::Backup => Box::new(move || Outcome::BackedUp(backup::create(&name, |_| {}))),
            Action::Restore => {
                watcher::suspend();

                Box::new(move || {
                    let restored = backup::restore(&name, |_| {});

                    watcher::resume();
                    Outcome::Restored(restored)
                })
            }
            Action::Audit => Box::new(move || Outcome::Surveyed(update::survey(&vault.vfs, &name, &spared))),
            Action::Append => Box::new(move || Outcome::Appended(update::append(&vault.vfs, &name, &spared))),
            Action::Bcm => return self.launch(action, merge::State::begin().map(Message::Merge)),
            Action::Bcu => return self.launch(action, bcu::State::begin().map(Message::Bcu)),
        };

        let epoch = self.epoch;

        self.launch(action, Task::perform(smol::unblock(job), move |outcome| Message::Finished(epoch, outcome)))
    }

    fn launch(&mut self, action: Action, task: Task<Message>) -> Task<Message> {
        self.busy = Some(action);
        self.flash.clear();
        self.confirm.clear();
        self.note.clear();

        task
    }

    fn landed(&mut self, action: Action, passed: bool) -> Task<Message> {
        self.busy = None;
        self.backed = self.target.as_deref().is_some_and(backup::held);

        self.flash.set((action, passed), Message::FlashExpired)
    }

    fn finish(&mut self, outcome: Outcome) -> Task<Message> {
        match outcome {
            Outcome::BackedUp(result) => {
                let passed = result.is_ok();

                self.note = result.map_or_else(|reason| reason, |files| format!("Saved {} to its backup", plural(files, "file")));
                self.landed(Action::Backup, passed)
            }
            Outcome::Restored(result) => {
                let passed = result.is_ok();

                self.restored = true;
                self.remount = self.target.clone();
                self.note = result.map_or_else(|reason| reason, |()| "Restored the mod from its backup".to_string());
                self.landed(Action::Restore, passed)
            }
            Outcome::Appended(result) => {
                let passed = result.as_ref().is_ok_and(|summary| summary.failed == 0);

                if result.as_ref().is_ok_and(|summary| summary.files > 0) {
                    self.remount = self.target.clone();
                }

                self.note = result.map_or_else(|reason| reason, appended);
                self.landed(Action::Append, passed)
            }
            Outcome::Surveyed(Ok(survey)) if survey.entries.is_empty() => {
                self.note = ["Nothing to audit".to_string()].into_iter().chain(spared(survey.spared)).collect::<Vec<String>>().join("\n");
                self.landed(Action::Audit, true)
            }
            Outcome::Surveyed(Ok(survey)) => {
                self.entries = survey.entries;
                self.spared = survey.spared;
                self.cursor = 0;
                self.changed = 0;

                self.compare()
            }
            Outcome::Surveyed(Err(reason)) => {
                self.note = reason;
                self.landed(Action::Audit, false)
            }
            Outcome::Compared(Ok(Some(audit))) => {
                self.present(audit);
                Task::none()
            }
            Outcome::Compared(_) => self.advance(),
            Outcome::Applied(Ok(())) => {
                self.changed += 1;
                self.advance()
            }
            Outcome::Applied(Err(_)) => Task::batch([self.refusal.set((), Message::RefusalExpired), self.compare()]),
        }
    }

    fn compare(&mut self) -> Task<Message> {
        let Some(entry) = self.entries.get(self.cursor).cloned() else {
            self.close("Audit done");
            return Task::none();
        };

        let epoch = self.epoch;

        self.settling = true;

        Task::perform(
            smol::unblock(move || update::audit(&entry).map(|found| found.map(Arc::new))),
            move |result| Message::Finished(epoch, Outcome::Compared(result)),
        )
    }

    fn advance(&mut self) -> Task<Message> {
        self.cursor += 1;
        self.picks = Picks::default();

        self.compare()
    }

    fn settle(&mut self) -> Task<Message> {
        if self.settling {
            return Task::none();
        }

        let Some(audit) = self.audit.clone() else {
            return Task::none();
        };

        if !self.picks.any() {
            return self.advance();
        }

        let picks = self.picks;
        let epoch = self.epoch;

        self.settling = true;

        Task::perform(
            smol::unblock(move || audit.apply(picks)),
            move |result| Message::Finished(epoch, Outcome::Applied(result)),
        )
    }

    fn present(&mut self, audit: Arc<Audit>) {
        let shown = audit.shown(CONTEXT);
        let digits = shown
            .iter()
            .filter_map(|line| match line {
                Shown::Line { number, .. } => Some(number.to_string().len()),
                Shown::Gap { .. } => None,
            })
            .max()
            .unwrap_or(1);

        self.lines = shown
            .into_iter()
            .map(|line| {
                let (gutter, body, mark) = match line {
                    Shown::Line { number, mark, text } => {
                        let sign = match mark {
                            Mark::Kept => ' ',
                            Mark::Added => '+',
                            Mark::Suggested => '?',
                            Mark::Removed => '-',
                        };

                        (number.to_string(), format!("{sign} {text}"), Some(mark))
                    }
                    Shown::Gap { hidden } => (String::new(), format!("  ... {}", plural(hidden, "line")), None),
                };

                Line { shaping: glyphs::shaping(&body), gutter, body, mark }
            })
            .collect();

        self.gutter = CHAR_WIDTH * digits as f32;
        self.widest = self
            .lines
            .iter()
            .map(|line| LINE_PADDING * 2.0 + self.gutter + GUTTER_GAP + CHAR_WIDTH * glyphs::columns(&line.body))
            .fold(0.0, f32::max);

        self.title = format!(
            "Audit{}{}{}{} of {}",
            theme::HEADER_SEPARATOR,
            audit.name,
            theme::HEADER_SEPARATOR,
            self.cursor + 1,
            self.entries.len()
        );

        self.audit = Some(audit);
        self.picks = Picks::default();
        self.ending.clear();
        self.settling = false;
        self.busy = None;
        self.offset = 0.0;
        self.list = widget::Id::unique();

        popup::raise(VIEWER.kind());
    }

    pub fn view(&self, window: Size, locked: bool) -> Element<'_, Message> {
        self.popup.view("Manage Mod", POPUP, window, Message::Popup, move || {
            let data = row![
                self.action(Action::Backup, locked, BACKUP_HINT),
                self.action(Action::Restore, locked, if self.backed { RESTORE_HINT } else { RESTORE_EMPTY_HINT }),
            ]
                .spacing(ACTION_GAP);

            let updating = row![
                self.action(Action::Audit, locked, AUDIT_HINT),
                self.action(Action::Append, locked, APPEND_HINT),
            ]
                .spacing(ACTION_GAP);

            let importing = row![
                self.action(Action::Bcm, locked, BCM_HINT),
                self.action(Action::Bcu, locked, BCU_HINT),
            ]
                .spacing(ACTION_GAP);

            let mut body = column![subsection("Data", data), subsection("Import", importing), subsection("Update", updating)].spacing(SECTION_GAP);

            if !self.note.is_empty() {
                body = body.push(text(self.note.as_str()).size(NOTE_SIZE).style(text::secondary));
            }

            smooth_scroll(
                scrollable(container(body).width(Length::Fill).padding(POPUP_PADDING))
                    .spacing(SCROLLBAR_GAP)
                    .height(Length::Fill),
            )
                .into()
        }, None)
    }

    fn action<'a>(&'a self, action: Action, locked: bool, hint: &'a str) -> Element<'a, Message> {
        let flashed = self.flash.get().filter(|(flashed, _)| *flashed == action).map(|(_, passed)| *passed);
        let ready = !locked && self.busy.is_none() && !self.engaged() && (action != Action::Restore || self.backed);
        let idle: theme::ButtonStyleFn = if action == Action::Restore { theme::danger_button } else { theme::primary_button };
        let confirming = action == Action::Restore && self.confirm.is_set();

        let button = match (self.busy == Some(action), flashed) {
            (true, _) => theme::sized_button(action.busy(), ACTION_WIDTH, theme::warning_status),
            (false, Some(true)) => theme::sized_button(action.done(), ACTION_WIDTH, theme::success_status),
            (false, Some(false)) => theme::sized_button(FAILURE_LABEL, ACTION_WIDTH, theme::danger_status),
            (false, None) => theme::sized_button(if confirming { CONFIRM_SHORT_LABEL } else { action.idle() }, ACTION_WIDTH, idle)
                .on_press_maybe(ready.then_some(Message::Start(action))),
        };

        hover_hint(button, hint)
    }

    pub fn audit_view(&self, window: Size) -> Option<Element<'_, Message>> {
        let audit = self.audit.as_ref()?;
        let tally = audit.tally;

        Some(self.viewer.view(&self.title, VIEWER, window, Message::Viewer, move || {
            let lines = container(container(responsive(move |size: Size| self.view_lines(size))).padding(theme::CONSOLE_BORDER_WIDTH))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::mock_console_container);

            column![
                lines,
                space().height(RULE_PADDING),
                rule::horizontal(RULE_THICKNESS),
                space().height(RULE_PADDING),
                self.view_queue(tally),
            ]
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(POPUP_PADDING)
                .into()
        }, None))
    }

    pub fn merge_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.merge.view(window).map(|view| view.map(Message::Merge))
    }

    pub fn password_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.bcu.password_view(window).map(|view| view.map(Message::Bcu))
    }

    pub fn rig_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.bcu.board_view(window).map(|view| view.map(Message::Bcu))
    }

    fn view_queue(&self, tally: Tally) -> Element<'_, Message> {
        let free = !self.settling;

        let verdict = match (self.refusal.is_set(), self.picks.any()) {
            (true, _) => theme::sized_button(FAILURE_LABEL, QUEUE_WIDTH, theme::danger_status),
            (false, true) => theme::sized_button("Apply", QUEUE_WIDTH, theme::success_button).on_press_maybe(free.then_some(Message::Settle)),
            (false, false) => theme::sized_button("Skip", QUEUE_WIDTH, theme::danger_button).on_press_maybe(free.then_some(Message::Settle)),
        };

        row![
            queue_button("Queue +", self.picks.added, (free && tally.added > 0).then_some(Message::Queue(Mark::Added))),
            queue_button("Queue ?", self.picks.suggested, (free && tally.suggested > 0).then_some(Message::Queue(Mark::Suggested))),
            queue_button("Queue -", self.picks.removed, (free && tally.removed > 0).then_some(Message::Queue(Mark::Removed))),
            space().width(Length::Fill),
            verdict,
            theme::sized_button(if self.ending.is_set() { END_CONFIRM_LABEL } else { END_LABEL }, QUEUE_WIDTH, theme::danger_button)
                .on_press_maybe(free.then_some(Message::End)),
        ]
            .spacing(ACTION_GAP)
            .align_y(Vertical::Center)
            .into()
    }

    fn queued(&self, mark: Mark) -> bool {
        match mark {
            Mark::Kept => false,
            Mark::Added => self.picks.added,
            Mark::Suggested => self.picks.suggested,
            Mark::Removed => self.picks.removed,
        }
    }

    fn view_lines(&self, size: Size) -> Element<'_, Message> {
        let tail = if self.widest > size.width { SCROLL_TAIL } else { 0.0 };
        let RowWindow { range, pad_before, pad_after } = row_window::compute_with(self.lines.len(), size.height - tail, self.offset, LINE_HEIGHT, 0.0);
        let width = self.widest.max(size.width - SCROLLBAR_ALLOWANCE);
        let font = glyphs::mono();
        let mut list = Column::with_capacity(range.len() + 3);

        if pad_before > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_before)));
        }

        for line in self.lines.get(range).unwrap_or_default() {
            list = list.push(self.view_line(line, width, font));
        }

        if pad_after > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_after)));
        }

        if tail > 0.0 {
            list = list.push(space().height(Length::Fixed(tail)));
        }

        let bar = || scrollable::Scrollbar::new().width(SCROLLBAR_WIDTH).margin(SCROLLBAR_MARGIN);

        smooth_scroll(
            scrollable(list)
                .id(self.list.clone())
                .direction(scrollable::Direction::Both { vertical: bar(), horizontal: bar() })
                .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
                .width(Length::Fill)
                .height(Length::Fill),
        )
            .into()
    }

    fn view_line<'a>(&'a self, line: &'a Line, width: f32, font: Font) -> Element<'a, Message> {
        let mark = line.mark;
        let queued = mark.is_some_and(|mark| self.queued(mark));

        let gutter = text(line.gutter.as_str())
            .font(font)
            .size(LINE_SIZE)
            .width(Length::Fixed(self.gutter))
            .align_x(Horizontal::Right)
            .wrapping(text::Wrapping::None)
            .style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) });

        let body = text(line.body.as_str())
            .font(font)
            .size(LINE_SIZE)
            .shaping(line.shaping)
            .wrapping(text::Wrapping::None)
            .style(move |theme: &Theme| text::Style { color: Some(ink(theme, mark)) });

        container(row![gutter, body].spacing(GUTTER_GAP).align_y(Vertical::Center))
            .width(Length::Fixed(width))
            .height(Length::Fixed(LINE_HEIGHT))
            .align_y(Vertical::Center)
            .padding(Padding::default().left(LINE_PADDING).right(LINE_PADDING))
            .style(move |theme: &Theme| wash(theme, mark, queued))
            .into()
    }
}

fn tone(theme: &Theme, mark: Mark) -> Option<Color> {
    let palette = theme.palette();

    match mark {
        Mark::Kept => None,
        Mark::Added => Some(palette.success),
        Mark::Suggested => Some(palette.warning),
        Mark::Removed => Some(palette.danger),
    }
}

fn ink(theme: &Theme, mark: Option<Mark>) -> Color {
    mark.map_or_else(|| theme::weak_text_color(theme), |mark| tone(theme, mark).unwrap_or(theme.palette().text))
}

fn wash(theme: &Theme, mark: Option<Mark>, queued: bool) -> container::Style {
    let alpha = if queued { TINT_QUEUED } else { TINT_IDLE };

    container::Style {
        background: mark.and_then(|mark| tone(theme, mark)).map(|color| Background::Color(Color { a: alpha, ..color })),
        ..container::Style::default()
    }
}

fn queue_button<'a>(label: &'a str, active: bool, press: Option<Message>) -> Element<'a, Message> {
    let live = press.is_some();

    theme::sized_button(label, QUEUE_WIDTH, move |theme: &Theme, status| match live {
        true => theme::toggle_button(theme, status, active),
        false => theme::inert_button(theme, status),
    })
        .on_press_maybe(press)
        .into()
}
