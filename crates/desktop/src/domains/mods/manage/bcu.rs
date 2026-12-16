use std::path::PathBuf;
use std::sync::Arc;

use iced::alignment::Horizontal;
use iced::widget::{column, container, scrollable, text, text_input, Column};
use iced::{Element, Length, Size, Task, Theme};

use foundry::domains::mods::bcu::{Landed, Ledger, Note, Pack, Probe, Seat};
use foundry::domains::stage::StageRegistry;
use foundry::Vault;

use crate::app::theme;
use crate::common::dialog;
use crate::common::feedback::{Slot, FAILURE_LABEL};
use crate::domains::studio::Muster;
use crate::widget::{picker, popup, smooth_scroll};

use super::super::SCROLLBAR_GAP;
use super::{plural, Verdict};

const PASSWORD: popup::Spec = popup::Spec::new(popup::Kind::ModPassword, Size::new(304.0, 150.0));
const RIG: popup::Spec = popup::Spec::new(popup::Kind::ModRig, Size::new(340.0, 300.0));

const PADDING: f32 = 12.0;
const STEP: f32 = 9.0;
const LABEL: f32 = 13.0;
const NOTE: f32 = 12.0;
const SEAT_WIDTH: f32 = 216.0;
const ACTION_GAP: f32 = 8.0;
const ACTION_WIDTH: f32 = (SEAT_WIDTH - ACTION_GAP) / 2.0;

const PASSWORD_TITLE: &str = "Pack Password";
const PASSWORD_HINT: &str = "Password...";
const PASSWORD_ASK: &str = "This pack is password protected";
const WRONG_LABEL: &str = "Incorrect!";

#[derive(Debug, Clone)]
pub enum Message {
    Password(popup::Message),
    Rig(popup::Message),
    Picked(Option<PathBuf>),
    Probed(u64, Result<Arc<Probe>, String>),
    Typed(String),
    Unlock,
    WrongExpired,
    Opened(u64, Result<Arc<Pack>, String>),
    Aimed(String),
    Apply,
    Skip,
    Landed(u64, Result<Landed, String>),
    RefusalExpired,
}

impl Message {
    pub(super) fn writes(&self) -> bool {
        matches!(self, Message::Apply)
    }
}

pub struct State {
    password: popup::State,
    rig: popup::State,
    target: Option<String>,
    epoch: u64,
    probe: Option<Arc<Probe>>,
    asking: bool,
    typed: String,
    wrong: Slot<()>,
    opening: bool,
    pack: Option<Arc<Pack>>,
    cursor: usize,
    aimed: String,
    seat: Seat,
    ledger: Ledger,
    notes: Vec<Note>,
    refusal: Slot<()>,
    landing: bool,
    imported: usize,
    skipped: usize,
    faulted: usize,
    title: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            password: popup::State::default(),
            rig: popup::State::default(),
            target: None,
            epoch: 0,
            probe: None,
            asking: false,
            typed: String::new(),
            wrong: Slot::default(),
            opening: false,
            pack: None,
            cursor: 0,
            aimed: String::new(),
            seat: Seat::None,
            ledger: Ledger::default(),
            notes: Vec::new(),
            refusal: Slot::default(),
            landing: false,
            imported: 0,
            skipped: 0,
            faulted: 0,
            title: String::new(),
        }
    }
}

impl State {
    pub(super) fn reset(&mut self, target: Option<&str>) {
        self.epoch += 1;
        self.target = target.map(str::to_owned);
        self.ledger = Ledger::default();
        self.leave();
    }

    pub(super) fn asking(&self) -> bool {
        self.asking
    }

    pub(super) fn placing(&self) -> bool {
        self.pack.is_some()
    }

    pub(super) fn active(&self) -> bool {
        self.asking || self.placing()
    }

    pub(super) fn touched(&self) -> bool {
        self.imported > 0
    }

    fn leave(&mut self) {
        self.probe = None;
        self.asking = false;
        self.typed.clear();
        self.wrong.clear();
        self.opening = false;
        self.pack = None;
        self.cursor = 0;
        self.aimed.clear();
        self.seat = Seat::None;
        self.notes.clear();
        self.refusal.clear();
        self.landing = false;
        self.imported = 0;
        self.skipped = 0;
        self.faulted = 0;
    }

    fn close(&mut self, headline: &str) -> Verdict {
        let (replays, unread) = self.pack.as_ref().map_or((0, 0), |pack| (pack.replays, pack.unread));
        let changed = self.imported > 0;

        let mut lines = vec![
            headline.to_string(),
            format!("Imported {}, skipped {}", plural(self.imported, "item"), self.skipped),
        ];

        if self.faulted > 0 {
            lines.push(format!("{} came with a warning in red", plural(self.faulted, "item")));
        }

        if replays > 0 {
            lines.push(format!("Left out {}, only BCU plays them", plural(replays, "replay")));
        }

        if unread > 0 {
            lines.push(format!("{} in the pack couldn't be read, check the log", plural(unread, "entry")));
        }

        self.epoch += 1;
        self.leave();

        Verdict { note: lines.join("\n"), passed: true, changed, flash: true }
    }

    pub(super) fn begin() -> Task<Message> {
        Task::perform(dialog::file("BCU Pack", &["bcuzip"]), Message::Picked)
    }

    pub(super) fn aim_at(&mut self, muster: &Muster<'_>, stages: &StageRegistry) {
        let (Some(pack), Some(name)) = (self.pack.as_ref(), self.target.as_deref()) else {
            return;
        };

        let seat = pack.resolve(muster.vfs, self.cursor, &self.aimed, muster, stages);

        if seat == self.seat {
            return;
        }

        self.notes = match seat.ready() {
            true => pack
                .convert(muster.vfs, name, self.cursor, &seat, &self.ledger)
                .map_or_else(|reason| vec![Note { text: reason, grave: true }], |converted| converted.notes),
            false => Vec::new(),
        };
        self.seat = seat;
    }

    pub(super) fn update(&mut self, message: Message, vault: &Arc<Vault>) -> (Task<Message>, Option<Verdict>) {
        match message {
            Message::Password(msg) => {
                if self.password.update(msg, PASSWORD) && self.asking {
                    self.epoch += 1;
                    self.leave();

                    return (Task::none(), Some(Verdict::quiet()));
                }

                (Task::none(), None)
            }
            Message::Rig(msg) => {
                if self.rig.update(msg, RIG) && self.placing() {
                    return (Task::none(), Some(self.close("Import stopped")));
                }

                (Task::none(), None)
            }
            Message::Picked(None) => (Task::none(), Some(Verdict::quiet())),
            Message::Picked(Some(path)) => {
                let epoch = self.epoch;

                let task = Task::perform(
                    smol::unblock(move || Probe::read(&path).map(Arc::new)),
                    move |result| Message::Probed(epoch, result),
                );

                (task, None)
            }
            Message::Probed(epoch, result) => {
                if epoch != self.epoch {
                    return (Task::none(), None);
                }

                match result {
                    Ok(probe) if probe.protected() => {
                        self.probe = Some(probe);
                        self.asking = true;
                        self.typed.clear();
                        popup::raise(PASSWORD.kind());

                        (Task::none(), None)
                    }
                    Ok(probe) => {
                        self.probe = Some(probe);

                        (self.open(), None)
                    }
                    Err(reason) => (Task::none(), Some(Verdict { note: reason, passed: false, changed: false, flash: true })),
                }
            }
            Message::Typed(typed) => {
                self.typed = typed;
                (Task::none(), None)
            }
            Message::Unlock => {
                if self.opening || !self.asking {
                    return (Task::none(), None);
                }

                if !self.probe.as_ref().is_some_and(|probe| probe.unlocks(&self.typed)) {
                    return (self.wrong.set((), Message::WrongExpired), None);
                }

                (self.open(), None)
            }
            Message::WrongExpired => {
                self.wrong.expire();
                (Task::none(), None)
            }
            Message::Opened(epoch, result) => {
                if epoch != self.epoch {
                    return (Task::none(), None);
                }

                self.opening = false;
                self.asking = false;
                self.typed.clear();

                match result {
                    Ok(pack) if pack.items.is_empty() => {
                        self.pack = Some(pack);

                        (Task::none(), Some(self.close("Nothing to import in this pack")))
                    }
                    Ok(pack) => {
                        self.pack = Some(pack);
                        self.cursor = 0;
                        self.present();

                        (Task::none(), None)
                    }
                    Err(reason) => {
                        self.epoch += 1;
                        self.leave();

                        (Task::none(), Some(Verdict { note: reason, passed: false, changed: false, flash: true }))
                    }
                }
            }
            Message::Aimed(typed) => {
                self.aimed = typed;
                (Task::none(), None)
            }
            Message::Apply => {
                if self.landing || !self.seat.ready() {
                    return (Task::none(), None);
                }

                let (Some(pack), Some(name)) = (self.pack.clone(), self.target.clone()) else {
                    return (Task::none(), None);
                };

                let (cursor, seat, epoch) = (self.cursor, self.seat.clone(), self.epoch);
                let ledger = self.ledger.clone();
                let vault = Arc::clone(vault);

                self.landing = true;

                let task = Task::perform(
                    smol::unblock(move || pack.install(&vault.vfs, &name, cursor, &seat, &ledger)),
                    move |result| Message::Landed(epoch, result),
                );

                (task, None)
            }
            Message::Skip => {
                if self.landing || !self.placing() {
                    return (Task::none(), None);
                }

                self.skipped += 1;

                (Task::none(), self.advance())
            }
            Message::Landed(epoch, result) => {
                if epoch != self.epoch {
                    return (Task::none(), None);
                }

                self.landing = false;

                match result {
                    Ok(landed) => {
                        if let Some(pack) = self.pack.as_ref() {
                            pack.record(&mut self.ledger, self.cursor, &self.seat);
                        }

                        self.imported += 1;
                        self.faulted += usize::from(landed.notes.iter().any(|note| note.grave));

                        (Task::none(), self.advance())
                    }
                    Err(reason) => {
                        self.notes = vec![Note { text: reason, grave: true }];

                        (self.refusal.set((), Message::RefusalExpired), None)
                    }
                }
            }
            Message::RefusalExpired => {
                self.refusal.expire();
                (Task::none(), None)
            }
        }
    }

    fn open(&mut self) -> Task<Message> {
        let Some(probe) = self.probe.clone() else {
            return Task::none();
        };

        let epoch = self.epoch;
        let password = self.typed.clone();

        self.opening = true;

        Task::perform(
            smol::unblock(move || probe.open(&password).map(Arc::new)),
            move |result| Message::Opened(epoch, result),
        )
    }

    fn advance(&mut self) -> Option<Verdict> {
        self.cursor += 1;

        if self.pack.as_ref().is_some_and(|pack| self.cursor < pack.items.len()) {
            self.present();
            return None;
        }

        Some(self.close("Import done"))
    }

    fn present(&mut self) {
        let total = self.pack.as_ref().map_or(0, |pack| pack.items.len());
        let label = self.pack.as_ref().and_then(|pack| pack.items.get(self.cursor)).map_or("", |item| item.kind.label());

        self.title = format!("Import {}{}{} of {}", label, theme::HEADER_SEPARATOR, self.cursor + 1, total);
        self.aimed.clear();
        self.seat = Seat::None;
        self.notes.clear();
        self.refusal.clear();

        popup::raise(RIG.kind());
    }

    pub(super) fn password_view(&self, window: Size) -> Option<Element<'_, Message>> {
        if !self.asking {
            return None;
        }

        Some(self.password.view(PASSWORD_TITLE, PASSWORD, window, Message::Password, move || {
            let field = text_input(PASSWORD_HINT, &self.typed)
                .secure(true)
                .size(LABEL)
                .padding(picker::COMBO_PADDING)
                .width(Length::Fixed(SEAT_WIDTH))
                .on_input_maybe((!self.opening).then_some(Message::Typed))
                .on_submit(Message::Unlock)
                .style(theme::rounded_input);

            let filled = !self.typed.is_empty();

            let go = match (self.wrong.is_set(), self.opening) {
                (true, _) => theme::sized_button(WRONG_LABEL, SEAT_WIDTH, theme::danger_status),
                (false, true) => theme::sized_button("Opening...", SEAT_WIDTH, theme::warning_status),
                (false, false) => {
                    let style: theme::ButtonStyleFn = if filled { theme::success_button } else { theme::neutral_button };

                    theme::sized_button("Unlock", SEAT_WIDTH, style).on_press_maybe(filled.then_some(Message::Unlock))
                }
            };

            let body = column![text(PASSWORD_ASK).size(LABEL), field, go].spacing(STEP).align_x(Horizontal::Center);

            container(body).padding(PADDING).width(Length::Fill).center_x(Length::Fill).into()
        }, None))
    }

    pub(super) fn rig_view(&self, window: Size) -> Option<Element<'_, Message>> {
        let item = self.pack.as_ref()?.items.get(self.cursor)?;

        Some(self.rig.view(&self.title, RIG, window, Message::Rig, move || {
            let ready = self.seat.ready();
            let free = !self.landing;

            let field = text_input(item.kind.hint(), &self.aimed)
                .size(LABEL)
                .padding(picker::COMBO_PADDING)
                .width(Length::Fixed(SEAT_WIDTH))
                .on_input_maybe(free.then_some(Message::Aimed))
                .on_submit(Message::Apply)
                .style(theme::rounded_input);

            let landing = self.seat.caption().unwrap_or_else(|| item.kind.prompt().to_string());

            let apply = match (self.refusal.is_set(), self.landing) {
                (true, _) => theme::sized_button(FAILURE_LABEL, ACTION_WIDTH, theme::danger_status),
                (false, true) => theme::sized_button("Importing...", ACTION_WIDTH, theme::warning_status),
                (false, false) => {
                    let style: theme::ButtonStyleFn = if ready { theme::success_button } else { theme::neutral_button };

                    theme::sized_button("Apply", ACTION_WIDTH, style).on_press_maybe(ready.then_some(Message::Apply))
                }
            };

            let skip = theme::sized_button("Skip", ACTION_WIDTH, theme::danger_button).on_press_maybe(free.then_some(Message::Skip));

            let mut body = column![
                text(format!("Import \"{}\" to?", item.name)).size(LABEL),
                field,
                text(landing).size(LABEL).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) }),
                iced::widget::row![apply, skip].spacing(ACTION_GAP),
            ]
                .spacing(STEP)
                .align_x(Horizontal::Center);

            if !self.notes.is_empty() {
                let mut notes = Column::with_capacity(self.notes.len()).spacing(4).width(Length::Fill);

                for note in &self.notes {
                    let style: fn(&Theme) -> text::Style = if note.grave { text::danger } else { text::secondary };

                    notes = notes.push(text(note.text.as_str()).size(NOTE).style(style));
                }

                body = body.push(notes);
            }

            smooth_scroll(
                scrollable(container(body).padding(PADDING).width(Length::Fill).center_x(Length::Fill))
                    .spacing(SCROLLBAR_GAP)
                    .height(Length::Fill),
            )
                .into()
        }, None))
    }
}
