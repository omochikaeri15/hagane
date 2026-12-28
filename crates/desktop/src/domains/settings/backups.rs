use std::thread;
use std::time::Duration;

use iced::alignment::Vertical;
use iced::futures::channel::mpsc;
use iced::widget::{button, column, container, progress_bar, row, scrollable, text, Column};
use iced::{Alignment, Element, Length, Size, Task, Theme};
use tracing::error;

use foundry::common::system::architecture;
use foundry::domains::import;
use foundry::systems::backup;

use crate::app::theme;
use crate::common::feedback::{Slot, FAILURE_LABEL};
use crate::common::watcher;
use crate::widget::{hover_hint, popup, smooth_scroll};

use super::disk::format_size;

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Backups, Size::new(620.0, 440.0));
const CREATE_WIDTH: f32 = 230.0;
const CONTENT_PADDING: f32 = 20.0;
const SECTION_GAP: f32 = 14.0;
const STATUS_GAP: f32 = 6.0;
const STATUS_SIZE: f32 = 13.0;
const LABEL_SIZE: f32 = 13.0;
const CELL_SIZE: f32 = 12.0;
const MARK_WIDTH: f32 = 18.0;
const DATE_WIDTH: f32 = 140.0;
const SIZE_WIDTH: f32 = 100.0;
const ROW_GAP: f32 = 10.0;
const ROW_PADDING: [f32; 2] = [6.0, 10.0];
const SCROLLBAR_WIDTH: f32 = 8.0;
const SCROLLBAR_MARGIN: f32 = 2.0;
const STATUS_HOLD: Duration = Duration::from_secs(3);
const RESTORE_MARK: &str = "+";
const CLOSE_LABEL: &str = "\u{00d7}";
const CONFIRM_MARK: &str = "?";
const READY_LABEL: &str = "Ready";
const DONE_LABEL: &str = "Done";
const EMPTY_LABEL: &str = "No backups yet";
const UNKNOWN_DATE: &str = "Unknown";
const CREATE_HINT: &str = "Saves the whole \"game\" folder as a backup\nReplaces the last one";
const NO_GAME_HINT: &str = "There is no \"game\" folder to back up";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Restore,
    Delete,
}

#[derive(Debug, Clone)]
pub struct Row {
    name: String,
    saved: String,
    size: String,
}

#[derive(Debug, Clone)]
pub enum Update {
    Progress(f32),
    Finished(Result<(), String>),
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Open,
    Listed(Vec<Row>, bool),
    Create,
    Restore(usize),
    Delete(usize),
    Job(Update),
    Deleted(Result<(), String>),
    ConfirmExpired,
    FlashExpired,
    StatusExpired,
}

struct Status {
    ratio: f32,
    label: String,
}

impl Default for Status {
    fn default() -> Self {
        Self { ratio: 1.0, label: READY_LABEL.to_owned() }
    }
}

impl Status {
    fn at(ratio: f32, label: impl Into<String>) -> Self {
        Self { ratio, label: label.into() }
    }

    fn progress(work: Work, name: &str, ratio: f32) -> Self {
        let ratio = ratio.clamp(0.0, 1.0);

        Self::at(ratio, format!("{} \"{name}\" | {}%", work.verb(), (ratio * 100.0) as i32))
    }
}

#[derive(Default)]
pub struct State {
    pub is_open: bool,
    popup: popup::State,
    rows: Vec<Row>,
    game: bool,
    running: Option<(Work, String)>,
    deleting: bool,
    status: Status,
    confirm: Slot<(Mark, String)>,
    flash: Slot<bool>,
    settled: Slot<()>,
    restored: Option<String>,
}

fn listing() -> (Vec<Row>, bool) {
    let rows = backup::list()
        .into_iter()
        .map(|held| Row {
            saved: held.saved.map_or_else(|| UNKNOWN_DATE.to_owned(), backup::stamp),
            size: format_size(held.size),
            name: held.name,
        })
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

impl State {
    pub fn take_restored(&mut self) -> Option<String> {
        self.restored.take()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                    self.confirm.clear();
                }

                Task::none()
            }
            Message::Open => {
                self.is_open = true;
                popup::raise(POPUP.kind());

                self.refresh()
            }
            Message::Listed(rows, game) => {
                self.rows = rows;
                self.game = game;

                Task::none()
            }
            Message::Create => {
                if self.running.is_some() || self.deleting || !self.game {
                    return Task::none();
                }

                self.start(Work::Create, architecture::GAME.to_owned())
            }
            Message::Restore(at) => self.request(Mark::Restore, at),
            Message::Delete(at) => self.request(Mark::Delete, at),
            Message::Job(Update::Progress(ratio)) => {
                if let Some((work, name)) = &self.running {
                    self.status = Status::progress(*work, name, ratio);
                }

                Task::none()
            }
            Message::Job(Update::Finished(result)) => self.finish(result),
            Message::Deleted(result) => {
                self.deleting = false;

                let Err(reason) = result else {
                    return self.refresh();
                };

                self.status = Status::at(1.0, format!("Failed | {reason}"));

                Task::batch([self.settled.set_after((), Message::StatusExpired, STATUS_HOLD), self.refresh()])
            }
            Message::ConfirmExpired => {
                self.confirm.expire();
                Task::none()
            }
            Message::FlashExpired => {
                self.flash.expire();
                Task::none()
            }
            Message::StatusExpired => {
                self.settled.expire();

                if self.running.is_none() {
                    self.status = Status::default();
                }

                Task::none()
            }
        }
    }

    fn refresh(&self) -> Task<Message> {
        Task::perform(smol::unblock(listing), |(rows, game)| Message::Listed(rows, game))
    }

    fn request(&mut self, mark: Mark, at: usize) -> Task<Message> {
        if self.running.is_some() || self.deleting {
            return Task::none();
        }

        let Some(name) = self.rows.get(at).map(|held| held.name.clone()) else {
            return Task::none();
        };

        let armed = (mark, name);

        if !self.confirm.take(&armed) {
            return self.confirm.set(armed, Message::ConfirmExpired);
        }

        let (mark, name) = armed;

        match mark {
            Mark::Restore => self.start(Work::Restore, name),
            Mark::Delete => self.delete(name),
        }
    }

    fn delete(&mut self, name: String) -> Task<Message> {
        self.deleting = true;

        Task::perform(smol::unblock(move || backup::delete(&name)), Message::Deleted)
    }

    fn start(&mut self, work: Work, name: String) -> Task<Message> {
        self.confirm.clear();
        self.flash.clear();
        self.settled.clear();
        self.status = Status::progress(work, &name, 0.0);

        let job = name.clone();

        self.running = Some((work, name));

        if work == Work::Restore {
            watcher::suspend();
        }

        let (sender, receiver) = mpsc::unbounded();

        let spawned = thread::Builder::new().name("backup".to_owned()).spawn(move || {
            let progress = sender.clone();
            let result = run(work, &job, |ratio| {
                let _ = progress.unbounded_send(Update::Progress(ratio));
            });

            if work == Work::Restore {
                watcher::resume();
            }

            let _ = sender.unbounded_send(Update::Finished(result));
        });

        if let Err(err) = spawned {
            error!("Failed to spawn the backup thread: {}", err);

            if work == Work::Restore {
                watcher::resume();
            }

            return self.finish(Err(format!("The backup could not be started: {err}")));
        }

        Task::stream(receiver).map(Message::Job)
    }

    fn finish(&mut self, result: Result<(), String>) -> Task<Message> {
        let Some((work, name)) = self.running.take() else {
            return Task::none();
        };

        let passed = result.is_ok();

        self.status = match result {
            Ok(()) => Status::at(1.0, DONE_LABEL),
            Err(reason) => Status::at(1.0, format!("Failed | {reason}")),
        };

        if work == Work::Restore && passed {
            self.restored = Some(name);
        }

        let settled = self.settled.set_after((), Message::StatusExpired, STATUS_HOLD);
        let flash = if work == Work::Create { self.flash.set(passed, Message::FlashExpired) } else { Task::none() };

        Task::batch([settled, flash, self.refresh()])
    }

    pub fn view(&self, window: Size) -> Element<'_, Message> {
        self.popup.view("Manage Backups", POPUP, window, Message::Popup, move || self.content(), None)
    }

    fn content(&self) -> Element<'_, Message> {
        let idle = self.running.is_none();

        let create = match (self.running.as_ref().map(|(work, _)| *work), self.flash.get().copied()) {
            (Some(Work::Create), _) => theme::sized_button("Creating...", CREATE_WIDTH, theme::warning_status),
            (_, Some(true)) => theme::sized_button("Created!", CREATE_WIDTH, theme::success_status),
            (_, Some(false)) => theme::sized_button(FAILURE_LABEL, CREATE_WIDTH, theme::danger_status),
            _ => theme::sized_button("Create Database Backup", CREATE_WIDTH, theme::primary_button)
                .on_press_maybe((idle && self.game).then_some(Message::Create)),
        };

        let create = hover_hint(create, if self.game { CREATE_HINT } else { NO_GAME_HINT });

        let status = column![
            theme::centered_text(self.status.label.as_str()).size(STATUS_SIZE).width(Length::Fill),
            progress_bar(0.0..=1.0, self.status.ratio),
        ]
            .spacing(STATUS_GAP);

        let header = container(
            row![
                theme::centered_text(RESTORE_MARK).size(CELL_SIZE).width(Length::Fixed(MARK_WIDTH)),
                theme::table_cell_text("Backup Name", Length::Fill).size(LABEL_SIZE),
                theme::table_cell_text("Last Backup Date", Length::Fixed(DATE_WIDTH)).size(LABEL_SIZE),
                theme::table_cell_text("Size on Disk", Length::Fixed(SIZE_WIDTH)).size(LABEL_SIZE),
                theme::centered_text(CLOSE_LABEL).size(CELL_SIZE).width(Length::Fixed(MARK_WIDTH)),
            ]
                .spacing(ROW_GAP)
                .align_y(Vertical::Center),
        )
            .style(theme::zebra_table_header)
            .padding(ROW_PADDING)
            .width(Length::Fill);

        let body: Element<'_, Message> = if self.rows.is_empty() {
            container(text(EMPTY_LABEL).size(LABEL_SIZE).style(text::secondary))
                .padding(ROW_PADDING)
                .center_x(Length::Fill)
                .into()
        } else {
            let rows = self
                .rows
                .iter()
                .enumerate()
                .fold(Column::with_capacity(self.rows.len()), |rows, (at, held)| rows.push(self.row(at, held, idle)));

            smooth_scroll(
                scrollable(rows)
                    .direction(scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(SCROLLBAR_WIDTH).margin(SCROLLBAR_MARGIN)))
                    .height(Length::Fill),
            )
                .into()
        };

        container(
            column![create, status, column![header, body].height(Length::Fill)]
                .spacing(SECTION_GAP)
                .align_x(Alignment::Center),
        )
            .padding(CONTENT_PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn row<'a>(&'a self, at: usize, held: &'a Row, idle: bool) -> Element<'a, Message> {
        let armed = |mark: Mark| self.confirm.get().is_some_and(|(armed, name)| *armed == mark && *name == held.name);

        let mark = |kind: Mark, label: &'static str, style: theme::ButtonStyleFn, message: Message| {
            button(theme::centered_text(if armed(kind) { CONFIRM_MARK } else { label }).size(CELL_SIZE))
                .width(Length::Fixed(MARK_WIDTH))
                .padding(0)
                .on_press_maybe(idle.then_some(message))
                .style(style)
        };

        container(
            row![
                mark(Mark::Restore, RESTORE_MARK, theme::success_button, Message::Restore(at)),
                theme::table_cell_text(held.name.as_str(), Length::Fill).size(LABEL_SIZE),
                theme::table_cell_text(held.saved.as_str(), Length::Fixed(DATE_WIDTH)).size(LABEL_SIZE),
                theme::table_cell_text(held.size.as_str(), Length::Fixed(SIZE_WIDTH)).size(LABEL_SIZE),
                mark(Mark::Delete, CLOSE_LABEL, theme::danger_button, Message::Delete(at)),
            ]
                .spacing(ROW_GAP)
                .align_y(Vertical::Center),
        )
            .style(move |theme: &Theme| theme::zebra_table_row(theme, at))
            .padding(ROW_PADDING)
            .width(Length::Fill)
            .into()
    }
}
