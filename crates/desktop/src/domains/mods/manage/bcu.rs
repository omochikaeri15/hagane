use std::path::PathBuf;
use std::sync::Arc;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, mouse_area, responsive, row, rule, scrollable, space, text, text_input, Column};
use iced::{widget, Background, Color, Element, Font, Length, Padding, Size, Task, Theme};

use foundry::common::game::ids::IdWidths;
use foundry::domains::mods::bcu::{self, Desk, Kind, Landed, Ledger, Note, Pack, Probe, Seat, Wish};
use foundry::domains::stage::StageRegistry;
use foundry::Vault;

use crate::app::theme;
use crate::common::dialog;
use crate::common::feedback::Slot;
use crate::common::glyphs::{self, Ruler};
use crate::common::row_window::{self, RowWindow};
use crate::domains::studio::Muster;
use crate::widget::{picker, popup, smooth_scroll};

use super::super::{RULE_PADDING, RULE_THICKNESS, SCROLLBAR_GAP};
use super::{plural, Verdict};

const PASSWORD: popup::Spec = popup::Spec::new(popup::Kind::ModPassword, Size::new(304.0, 150.0));
const BOARD: popup::Spec = popup::Spec::new(popup::Kind::ModRig, Size::new(780.0, 520.0));

const PADDING: f32 = 12.0;
const STEP: f32 = 9.0;
const LABEL: f32 = 13.0;
const NOTE: f32 = 12.0;
const SEAT_WIDTH: f32 = 216.0;
const ACTION_GAP: f32 = 8.0;
const ACTION_WIDTH: f32 = theme::POPUP_ACTION_BUTTON_WIDTH;

const ROW_HEIGHT: f32 = 30.0;
const ROW_PADDING: f32 = 6.0;
const KIND_WIDTH: f32 = 84.0;
const AIM_WIDTH: f32 = 140.0;
const STATUS_WIDTH: f32 = 230.0;
const NOTES_HEIGHT: f32 = 92.0;
const FOCUS_TINT: f32 = 0.12;
const NAME_BAR: f32 = 4.0;
const NAME_BAR_GAP: f32 = 2.0;

const PASSWORD_TITLE: &str = "Pack Password";
const PASSWORD_HINT: &str = "Password...";
const PASSWORD_ASK: &str = "This pack is password protected";
const WRONG_LABEL: &str = "Incorrect!";
const BOARD_TITLE: &str = "Import Pack";
const SEARCH_HINT: &str = "Search Pack...";
const UNPLACED: &str = "Nothing in the game by that";
const IDLE_NOTE: &str = "Type what each one replaces, then Import\nFill Down counts up from the row you last typed in\nAnything left blank is skipped";
const FRESH_NOTE: &str = "Made when you import, then filled from the pack";

#[derive(Debug, Clone)]
pub enum Message {
    Password(popup::Message),
    Board(popup::Message),
    Picked(Option<PathBuf>),
    Probed(u64, Result<Arc<Probe>, String>),
    Typed(String),
    Unlock,
    WrongExpired,
    Opened(u64, Result<(Arc<Pack>, Ledger), String>),
    Searched(String),
    Aimed(usize, String),
    Focused(usize),
    Fill,
    Clear,
    Import,
    Landed(u64, Vec<(usize, Result<Landed, String>)>, Ledger),
    Scrolled(f32),
    Done,
}

impl Message {
    pub(super) fn writes(&self) -> bool {
        matches!(self, Message::Import)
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
    span: f32,
}

impl Line {
    fn shown(&self) -> (&str, fn(&Theme) -> text::Style) {
        match (&self.status, self.seat.ready()) {
            (Status::Imported { warned: false }, _) => ("Imported", text::success),
            (Status::Imported { warned: true }, _) => ("Imported with a warning", text::warning),
            (Status::Failed(_), _) => ("Failed", text::danger),
            (Status::Pending, true) => (self.caption.as_str(), plain),
            (Status::Pending, false) if self.typed.trim().is_empty() => ("", plain),
            (Status::Pending, false) => (UNPLACED, weak),
        }
    }
}

fn measure(lines: &mut [Line], rows: impl IntoIterator<Item = usize>, ruler: &mut Ruler) -> f32 {
    for at in rows {
        if let Some(line) = lines.get_mut(at) {
            line.span = ruler.width(line.shown().0).ceil();
        }
    }

    lines.iter().map(|line| line.span).fold(0.0, f32::max).min(STATUS_WIDTH)
}

fn plain(_theme: &Theme) -> text::Style {
    text::Style { color: None }
}

fn weak(theme: &Theme) -> text::Style {
    text::Style { color: Some(theme::weak_text_color(theme)) }
}

pub(crate) struct Wishes {
    pub(crate) epoch: u64,
    pub(crate) target: String,
    pub(crate) wanted: Vec<(Wish, usize)>,
}

pub struct State {
    password: popup::State,
    board: popup::State,
    target: Option<String>,
    epoch: u64,
    probe: Option<Arc<Probe>>,
    asking: bool,
    typed: String,
    wrong: Slot<()>,
    opening: bool,
    pack: Option<Arc<Pack>>,
    lines: Vec<Line>,
    shown: Vec<usize>,
    query: String,
    current: Option<usize>,
    notes: Vec<Note>,
    dirty: Vec<usize>,
    stale: bool,
    ledger: Ledger,
    landing: bool,
    plan: Vec<(usize, Seat)>,
    wishing: Vec<usize>,
    asked: Vec<usize>,
    authored: bool,
    refresh: bool,
    offset: f32,
    list: widget::Id,
    ruler: Ruler,
    status_width: f32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            password: popup::State::default(),
            board: popup::State::default(),
            target: None,
            epoch: 0,
            probe: None,
            asking: false,
            typed: String::new(),
            wrong: Slot::default(),
            opening: false,
            pack: None,
            lines: Vec::new(),
            shown: Vec::new(),
            query: String::new(),
            current: None,
            notes: Vec::new(),
            dirty: Vec::new(),
            stale: false,
            ledger: Ledger::default(),
            landing: false,
            plan: Vec::new(),
            wishing: Vec::new(),
            asked: Vec::new(),
            authored: false,
            refresh: false,
            offset: 0.0,
            list: widget::Id::unique(),
            ruler: Ruler::new(Font::DEFAULT, LABEL),
            status_width: 0.0,
        }
    }
}

impl State {
    pub(super) fn reset(&mut self, target: Option<&str>) {
        self.epoch += 1;
        self.target = target.map(str::to_owned);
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
        self.lines.iter().any(|line| matches!(line.status, Status::Imported { .. }))
    }

    fn leave(&mut self) {
        self.probe = None;
        self.asking = false;
        self.typed.clear();
        self.wrong.clear();
        self.opening = false;
        self.pack = None;
        self.lines.clear();
        self.shown.clear();
        self.query.clear();
        self.current = None;
        self.notes.clear();
        self.dirty.clear();
        self.stale = false;
        self.ledger = Ledger::default();
        self.landing = false;
        self.plan.clear();
        self.wishing.clear();
        self.asked.clear();
        self.authored = false;
        self.status_width = 0.0;
    }

    pub(super) fn take_wishes(&mut self) -> Option<Wishes> {
        if self.wishing.is_empty() {
            return None;
        }

        let (pack, target) = self.pack.as_ref().zip(self.target.clone())?;

        self.asked = std::mem::take(&mut self.wishing);

        let wishes = self
            .asked
            .iter()
            .filter_map(|at| {
                let wish = self.lines.get(*at)?.seat.wish()?.clone();

                Some((wish, pack.group(*at).unwrap_or(*at)))
            })
            .collect();

        Some(Wishes { epoch: self.epoch, target, wanted: wishes })
    }

    pub(super) fn granted(&mut self, epoch: u64, made: Vec<Result<Seat, String>>, vault: &Arc<Vault>) -> Task<Message> {
        let authored = made.iter().any(Result::is_ok);

        if epoch != self.epoch || self.asked.is_empty() {
            self.refresh |= authored;

            return Task::none();
        }

        self.authored |= authored;

        let asked = std::mem::take(&mut self.asked);
        let mut plan = std::mem::take(&mut self.plan);

        for (at, result) in asked.iter().copied().zip(made) {
            let Some(line) = self.lines.get_mut(at) else {
                continue;
            };

            match result {
                Ok(seat) => {
                    line.caption = seat.caption(IdWidths::of(vault)).unwrap_or_default();
                    line.seat = seat.clone();

                    if let Some(held) = plan.iter_mut().find(|(row, _)| *row == at) {
                        held.1 = seat;
                    }
                }
                Err(reason) => {
                    line.status = Status::Failed(reason);
                    plan.retain(|(row, _)| *row != at);
                }
            }
        }

        self.status_width = measure(&mut self.lines, asked, &mut self.ruler);
        self.stale = true;

        if plan.is_empty() {
            self.landing = false;
            self.refresh = std::mem::take(&mut self.authored);

            return Task::none();
        }

        self.launch(plan, vault)
    }

    pub(super) fn take_refresh(&mut self) -> bool {
        std::mem::take(&mut self.refresh)
    }

    fn launch(&mut self, plan: Vec<(usize, Seat)>, vault: &Arc<Vault>) -> Task<Message> {
        let (Some(pack), Some(name)) = (self.pack.clone(), self.target.clone()) else {
            self.landing = false;

            return Task::none();
        };

        let epoch = self.epoch;
        let mut ledger = self.ledger.clone();
        let vault = Arc::clone(vault);

        self.landing = true;

        Task::perform(
            smol::unblock(move || {
                let landed = pack.install_many(&vault.vfs, &name, &plan, &mut ledger);

                (landed, ledger)
            }),
            move |(landed, ledger)| Message::Landed(epoch, landed, ledger),
        )
    }

    fn close(&mut self, headline: &str) -> Verdict {
        let (replays, unread) = self.pack.as_ref().map_or((0, 0), |pack| (pack.replays, pack.unread));
        let count = |held: fn(&Status) -> bool| self.lines.iter().filter(|line| held(&line.status)).count();
        let imported = count(|status| matches!(status, Status::Imported { .. }));
        let warned = count(|status| matches!(status, Status::Imported { warned: true }));
        let failed = count(|status| matches!(status, Status::Failed(_)));

        let mut lines = vec![headline.to_string(), format!("Imported {} of {}", plural(imported, "item"), self.lines.len())];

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

        self.epoch += 1;
        self.leave();

        Verdict { note: lines.join("\n"), passed: failed == 0, changed: imported > 0, flash: true }
    }

    pub(super) fn begin() -> Task<Message> {
        Task::perform(dialog::file("BCU Pack", &["bcuzip"]), Message::Picked)
    }

    fn refilter(&mut self) {
        let Some(pack) = self.pack.as_ref() else {
            self.shown.clear();
            return;
        };

        let wanted = self.query.trim().to_lowercase();

        self.shown = pack
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| wanted.is_empty() || item.name.to_lowercase().contains(&wanted) || item.kind.label().to_lowercase().contains(&wanted))
            .map(|(at, _)| at)
            .collect();
    }

    fn ready(&self) -> Vec<(usize, Seat)> {
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, line)| matches!(line.status, Status::Pending) && line.seat.ready())
            .map(|(at, line)| (at, line.seat.clone()))
            .collect()
    }

    pub(super) fn aim_at(&mut self, muster: &Muster<'_>, stages: &StageRegistry) {
        let (Some(pack), Some(name)) = (self.pack.as_ref(), self.target.as_deref()) else {
            return;
        };

        let dirty = std::mem::take(&mut self.dirty);

        for &at in &dirty {
            if let Some(line) = self.lines.get_mut(at) {
                line.seat = pack.resolve(muster.vfs, at, &line.typed, muster, stages);
                line.caption = line.seat.caption(IdWidths::of_rosters(muster.cats, muster.enemies)).unwrap_or_default();
            }
        }

        if !dirty.is_empty() {
            self.status_width = measure(&mut self.lines, dirty, &mut self.ruler);
        }

        if !std::mem::take(&mut self.stale) {
            return;
        }

        let seated = self.current.and_then(|at| self.lines.get(at).map(|line| (at, &line.seat))).filter(|(_, seat)| seat.ready());

        self.notes = seated.map_or_else(Vec::new, |(at, seat)| {
            if seat.wish().is_some() {
                return vec![Note { text: FRESH_NOTE.to_owned(), grave: false }];
            }

            let planned = pack.planned(&self.ledger, self.lines.iter().enumerate().filter(|(_, line)| line.seat.ready()).map(|(at, line)| (at, &line.seat)));

            pack.convert(&Desk::light(muster.vfs, name), at, seat, &planned)
                .map_or_else(|reason| vec![Note { text: reason, grave: true }], |converted| converted.notes)
        });
    }

    fn retype(&mut self, at: usize, typed: String) {
        let Some(line) = self.lines.get_mut(at).filter(|line| matches!(line.status, Status::Pending)) else {
            return;
        };

        line.typed = typed;
        self.dirty.push(at);
        self.stale = true;
    }

    fn fill(&mut self) {
        let Some((pack, from)) = self.pack.clone().zip(self.current) else {
            return;
        };

        let Some(kind) = pack.items.get(from).map(|item| item.kind) else {
            return;
        };

        let mut typed = self.lines.get(from).map_or_else(String::new, |line| line.typed.clone());
        let later: Vec<usize> = (from + 1..self.lines.len()).filter(|at| pack.items.get(*at).is_some_and(|item| item.kind == kind)).collect();

        for at in later {
            let Some(next) = bcu::advance(kind, &typed) else {
                return;
            };

            typed.clone_from(&next);
            self.retype(at, next);
        }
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
            Message::Board(msg) => {
                if self.board.update(msg, BOARD) && self.placing() && !self.landing {
                    return (Task::none(), Some(self.close("Import ended")));
                }

                (Task::none(), None)
            }
            Message::Done => {
                if self.landing || !self.placing() {
                    return (Task::none(), None);
                }

                (Task::none(), Some(self.close("Import ended")))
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
                    Err(reason) => (Task::none(), Some(Verdict::refused(&reason))),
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
                    Ok((pack, _)) if pack.items.is_empty() => {
                        self.pack = Some(pack);

                        (Task::none(), Some(self.close("Nothing to import in this pack")))
                    }
                    Ok((pack, ledger)) => {
                        self.lines = pack
                            .items
                            .iter()
                            .map(|_| Line { typed: String::new(), seat: Seat::None, caption: String::new(), status: Status::Pending, span: 0.0 })
                            .collect();
                        self.status_width = 0.0;
                        self.pack = Some(pack);
                        self.ledger = ledger;
                        self.current = None;
                        self.offset = 0.0;
                        self.list = widget::Id::unique();
                        self.refilter();
                        popup::raise(BOARD.kind());

                        (Task::none(), None)
                    }
                    Err(reason) => {
                        self.epoch += 1;
                        self.leave();

                        (Task::none(), Some(Verdict::refused(&reason)))
                    }
                }
            }
            Message::Searched(query) => {
                self.query = query;
                self.offset = 0.0;
                self.list = widget::Id::unique();
                self.refilter();

                (Task::none(), None)
            }
            Message::Aimed(at, typed) => {
                if !self.landing {
                    self.current = Some(at);
                    self.retype(at, typed);
                }

                (Task::none(), None)
            }
            Message::Focused(at) => {
                self.current = Some(at);
                self.stale = true;

                (Task::none(), None)
            }
            Message::Fill => {
                if !self.landing {
                    self.fill();
                }

                (Task::none(), None)
            }
            Message::Clear => {
                if !self.landing {
                    for at in 0..self.lines.len() {
                        self.retype(at, String::new());
                    }
                }

                (Task::none(), None)
            }
            Message::Import => {
                let plan = self.ready();

                if self.landing || plan.is_empty() || !self.placing() {
                    return (Task::none(), None);
                }

                let wishing: Vec<usize> = plan.iter().filter(|(_, seat)| seat.wish().is_some()).map(|(at, _)| *at).collect();

                if wishing.is_empty() {
                    return (self.launch(plan, vault), None);
                }

                self.landing = true;
                self.plan = plan;
                self.wishing = wishing;

                (Task::none(), None)
            }
            Message::Landed(epoch, landed, ledger) => {
                if epoch != self.epoch {
                    return (Task::none(), None);
                }

                self.landing = false;
                self.ledger = ledger;
                self.stale = true;
                self.refresh = std::mem::take(&mut self.authored);

                let rows: Vec<usize> = landed.iter().map(|(at, _)| *at).collect();

                for (at, result) in landed {
                    let Some(line) = self.lines.get_mut(at) else {
                        continue;
                    };

                    line.status = match result {
                        Ok(held) => Status::Imported { warned: held.notes.iter().any(|note| note.grave) },
                        Err(reason) => Status::Failed(reason),
                    };
                }

                self.status_width = measure(&mut self.lines, rows, &mut self.ruler);

                (Task::none(), None)
            }
            Message::Scrolled(offset) => {
                self.offset = offset;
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
        let name = self.target.clone();

        self.opening = true;

        Task::perform(
            smol::unblock(move || probe.open(&password).map(|pack| (Arc::new(pack), name.as_deref().map_or_else(Ledger::default, Ledger::load)))),
            move |result| Message::Opened(epoch, result),
        )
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

    pub(super) fn board_view(&self, window: Size) -> Option<Element<'_, Message>> {
        let pack = self.pack.as_ref()?;

        Some(self.board.view(BOARD_TITLE, BOARD, window, Message::Board, move || {
            let ready = self.lines.iter().filter(|line| matches!(line.status, Status::Pending) && line.seat.ready()).count();
            let free = !self.landing;

            let search = text_input(SEARCH_HINT, &self.query)
                .size(LABEL)
                .padding(picker::COMBO_PADDING)
                .width(Length::Fill)
                .on_input(Message::Searched)
                .style(theme::rounded_input);

            let tally = text(format!("{} of {} ready", ready, self.lines.len()))
                .size(LABEL)
                .style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) });

            let list = container(responsive(move |size: Size| self.view_list(pack, size)))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::list_panel_container);

            let fillable = free
                && self.current.is_some_and(|at| {
                    pack.items.get(at).zip(self.lines.get(at)).is_some_and(|(item, line)| bcu::advance(item.kind, &line.typed).is_some())
                });

            let go = match (self.landing, ready > 0) {
                (true, _) => theme::sized_button("Importing...", ACTION_WIDTH, theme::warning_status),
                (false, true) => theme::sized_button(format!("Import {ready}"), ACTION_WIDTH, theme::success_button).on_press(Message::Import),
                (false, false) => theme::sized_button("Import", ACTION_WIDTH, theme::neutral_button),
            };

            let footer = row![
                theme::sized_button("Fill Down", ACTION_WIDTH, theme::primary_button).on_press_maybe(fillable.then_some(Message::Fill)),
                theme::sized_button("Clear", ACTION_WIDTH, theme::danger_button).on_press_maybe(free.then_some(Message::Clear)),
                space().width(Length::Fill),
                go,
                theme::sized_button("Done", ACTION_WIDTH, theme::primary_button).on_press_maybe(free.then_some(Message::Done)),
            ]
                .spacing(ACTION_GAP)
                .align_y(Vertical::Center);

            column![
                row![search, tally].spacing(ACTION_GAP).align_y(Vertical::Center),
                space().height(RULE_PADDING),
                list,
                space().height(RULE_PADDING),
                self.view_notes(pack),
                space().height(RULE_PADDING),
                rule::horizontal(RULE_THICKNESS),
                space().height(RULE_PADDING),
                footer,
            ]
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(PADDING)
                .into()
        }, None))
    }

    fn view_notes<'a>(&'a self, pack: &'a Pack) -> Element<'a, Message> {
        let chosen = self.current.and_then(|at| pack.items.get(at).zip(self.lines.get(at)));

        let mut notes = Column::with_capacity(self.notes.len() + 1).spacing(4).width(Length::Fill);

        match chosen {
            None => notes = notes.push(text(IDLE_NOTE).size(NOTE).style(weak)),
            Some((item, line)) => {
                let head = match (&line.status, line.seat.ready()) {
                    (Status::Failed(reason), _) => text(reason.as_str()).size(NOTE).style(text::danger),
                    (_, true) if self.notes.is_empty() => text(format!("{}: nothing to note", item.name)).size(NOTE).style(weak),
                    (_, true) => text(item.name.as_str()).size(NOTE).style(weak),
                    (_, false) => text(item.kind.prompt()).size(NOTE).style(weak),
                };

                notes = notes.push(head);

                for note in &self.notes {
                    let style: fn(&Theme) -> text::Style = if note.grave { text::danger } else { text::secondary };

                    notes = notes.push(text(note.text.as_str()).size(NOTE).style(style));
                }
            }
        }

        container(smooth_scroll(scrollable(notes).spacing(SCROLLBAR_GAP).height(Length::Fill)))
            .width(Length::Fill)
            .height(Length::Fixed(NOTES_HEIGHT))
            .into()
    }

    fn view_list<'a>(&'a self, pack: &'a Pack, size: Size) -> Element<'a, Message> {
        let RowWindow { range, pad_before, pad_after } = row_window::compute_with(self.shown.len(), size.height, self.offset, ROW_HEIGHT, 0.0);
        let mut list = Column::with_capacity(range.len() + 2);

        if pad_before > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_before)));
        }

        for at in self.shown.get(range).unwrap_or_default() {
            if let Some((item, line)) = pack.items.get(*at).zip(self.lines.get(*at)) {
                list = list.push(self.view_line(*at, item.kind, &item.name, line));
            }
        }

        if pad_after > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_after)));
        }

        smooth_scroll(
            scrollable(list)
                .id(self.list.clone())
                .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
                .spacing(SCROLLBAR_GAP)
                .width(Length::Fill)
                .height(Length::Fill),
        )
            .into()
    }

    fn view_line<'a>(&'a self, at: usize, kind: Kind, name: &'a str, line: &'a Line) -> Element<'a, Message> {
        let pending = matches!(line.status, Status::Pending);
        let focused = self.current == Some(at);

        let label = text(kind.label()).size(LABEL).width(Length::Fixed(KIND_WIDTH)).style(weak);

        let bar = scrollable::Scrollbar::new().width(NAME_BAR).scroller_width(NAME_BAR).spacing(NAME_BAR_GAP);
        let named = scrollable(text(name).size(LABEL).shaping(glyphs::shaping(name)).wrapping(text::Wrapping::None))
            .direction(scrollable::Direction::Horizontal(bar))
            .width(Length::Fill);

        let field = text_input(kind.hint(), &line.typed)
            .size(LABEL)
            .padding([3, 6])
            .width(Length::Fixed(AIM_WIDTH))
            .on_input_maybe((pending && !self.landing).then_some(move |typed| Message::Aimed(at, typed)))
            .style(theme::rounded_input);

        let mut content = row![label, named, field].spacing(ACTION_GAP).align_y(Vertical::Center);

        if self.status_width > 0.0 {
            let (shown, style) = line.shown();
            let status = text(shown).size(LABEL).shaping(glyphs::shaping(shown)).wrapping(text::Wrapping::None).style(style);

            content = content.push(container(status).width(Length::Fixed(self.status_width)).clip(true));
        }

        let held = container(content)
            .width(Length::Fill)
            .height(Length::Fixed(ROW_HEIGHT))
            .align_y(Vertical::Center)
            .padding(Padding::default().left(ROW_PADDING).right(ROW_PADDING))
            .style(move |theme: &Theme| container::Style {
                background: focused.then(|| Background::Color(Color { a: FOCUS_TINT, ..theme.palette().primary })),
                ..container::Style::default()
            });

        mouse_area(held).on_press(Message::Focused(at)).into()
    }
}
