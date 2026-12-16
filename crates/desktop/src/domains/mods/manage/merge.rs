use std::path::PathBuf;
use std::sync::Arc;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, mouse_area, responsive, row, rule, scrollable, space, text, Column, Row};
use iced::{widget, Background, Border, Color, Element, Font, Length, Padding, Size, Task, Theme};

use foundry::domains::mods::update::merge::{self, Conflict, Entry, Reach, Session, Shown, Side};
use foundry::Vault;

use crate::app::theme;
use crate::common::dialog;
use crate::common::feedback::{Slot, FAILURE_LABEL};
use crate::common::glyphs;
use crate::common::row_window::{self, RowWindow};
use crate::widget::{popup, smooth_scroll};

use super::super::{POPUP_PADDING, RULE_PADDING, RULE_THICKNESS};
use super::{plural, Verdict};

const VIEWER: popup::Spec = popup::Spec::new(popup::Kind::ModMerge, Size::new(720.0, 480.0));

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
const TINT_IDLE: f32 = 0.06;
const TINT_PICKED: f32 = 0.30;
const CLASH_BORDER: f32 = 1.0;

const ACTION_GAP: f32 = 8.0;
const CHOICE_WIDTH: f32 = 66.0;
const VERDICT_WIDTH: f32 = theme::POPUP_ACTION_BUTTON_WIDTH;
const NOTE_SIZE: f32 = 13.0;

const KILOBYTE: f64 = 1024.0;

const END_LABEL: &str = "End";
const END_CONFIRM_LABEL: &str = "Continue?";
const WHOLE_NOTE: &str = "This file isnt a table\nIt can only be kept or taken whole";

#[derive(Debug, Clone)]
pub enum Message {
    Viewer(popup::Message),
    Picked(Option<PathBuf>),
    Opened(u64, Result<Arc<Session>, String>),
    Compared(u64, Result<Option<Box<Conflict>>, String>),
    Applied(u64, Result<bool, String>),
    Reached(Reach),
    Pick { row: usize, column: usize, side: Side },
    Flip(usize),
    Take(Side),
    Settle,
    End,
    EndExpired,
    Scrolled(f32),
    RefusalExpired,
}

impl Message {
    pub(super) fn writes(&self) -> bool {
        matches!(self, Message::Settle)
    }
}

enum Body {
    Gap(String),
    Same(String),
    Only { row: usize, side: Side, text: String, kept: bool },
    Pair { row: usize, side: Side, pieces: Vec<merge::Piece> },
}

struct Line {
    gutter: String,
    body: Body,
}

pub struct State {
    viewer: popup::State,
    target: Option<String>,
    epoch: u64,
    session: Option<Arc<Session>>,
    cursor: usize,
    changed: usize,
    conflict: Option<Conflict>,
    taken: Side,
    reach: Reach,
    lines: Vec<Line>,
    title: String,
    settling: bool,
    ending: Slot<()>,
    refusal: Slot<()>,
    offset: f32,
    widest: f32,
    gutter: f32,
    list: widget::Id,
}

impl Default for State {
    fn default() -> Self {
        Self {
            viewer: popup::State::default(),
            target: None,
            epoch: 0,
            session: None,
            cursor: 0,
            changed: 0,
            conflict: None,
            taken: Side::Mine,
            reach: Reach::Cell,
            lines: Vec::new(),
            title: String::new(),
            settling: false,
            ending: Slot::default(),
            refusal: Slot::default(),
            offset: 0.0,
            widest: 0.0,
            gutter: 0.0,
            list: widget::Id::unique(),
        }
    }
}

fn size(bytes: u64) -> String {
    format!("{:.1} KB", bytes as f64 / KILOBYTE)
}

impl State {
    pub(super) fn reset(&mut self, target: Option<&str>) {
        self.epoch += 1;
        self.target = target.map(str::to_owned);
        self.leave();
    }

    pub(super) fn viewing(&self) -> bool {
        self.conflict.is_some()
    }

    pub(super) fn active(&self) -> bool {
        self.session.is_some()
    }

    pub(super) fn touched(&self) -> bool {
        self.changed > 0 || self.session.as_ref().is_some_and(|session| session.added > 0)
    }

    fn leave(&mut self) {
        self.session = None;
        self.cursor = 0;
        self.changed = 0;
        self.conflict = None;
        self.lines.clear();
        self.settling = false;
        self.ending.clear();
        self.refusal.clear();
    }

    fn close(&mut self, headline: &str) -> Verdict {
        let (total, added, failed) = self.session.as_ref().map_or((0, 0, 0), |session| (session.entries.len(), session.added, session.failed));
        let touched = self.changed > 0 || added > 0;

        let mut lines = vec![headline.to_string()];

        if added > 0 {
            lines.push(format!("Added {}", plural(added, "new file")));
        }

        if total > 0 {
            lines.push(format!("Changed {} of {total} shared", plural(self.changed, "file")));
        }

        if failed > 0 {
            lines.push(format!("{} couldn't be read or written, check the log", plural(failed, "file")));
        }

        self.epoch += 1;
        self.leave();

        Verdict { note: lines.join("\n"), passed: failed == 0, changed: touched, flash: true }
    }

    pub(super) fn begin() -> Task<Message> {
        Task::perform(dialog::file("Mod", &["bcm", "zip"]), Message::Picked)
    }

    pub(super) fn update(&mut self, message: Message, vault: &Arc<Vault>, enforce: bool) -> (Task<Message>, Option<Verdict>) {
        match message {
            Message::Viewer(msg) => {
                if self.viewer.update(msg, VIEWER) && self.viewing() {
                    return (Task::none(), Some(self.close("Merge stopped")));
                }

                (Task::none(), None)
            }
            Message::Picked(None) => (Task::none(), Some(Verdict::quiet())),
            Message::Picked(Some(path)) => {
                let Some(name) = self.target.clone() else {
                    return (Task::none(), Some(Verdict::quiet()));
                };

                let epoch = self.epoch;
                let vault = Arc::clone(vault);

                let task = Task::perform(
                    smol::unblock(move || merge::open(&vault.vfs, &name, &path, enforce).map(Arc::new)),
                    move |result| Message::Opened(epoch, result),
                );

                (task, None)
            }
            Message::Opened(epoch, result) => {
                if epoch != self.epoch {
                    return (Task::none(), None);
                }

                match result {
                    Ok(session) => {
                        self.session = Some(session);
                        self.cursor = 0;
                        self.changed = 0;

                        self.compare()
                    }
                    Err(reason) => (Task::none(), Some(Verdict { note: reason, passed: false, changed: false, flash: true })),
                }
            }
            Message::Compared(epoch, result) => {
                if epoch != self.epoch {
                    return (Task::none(), None);
                }

                match result {
                    Ok(Some(conflict)) => {
                        self.present(*conflict);
                        (Task::none(), None)
                    }
                    _ => self.advance(),
                }
            }
            Message::Applied(epoch, result) => {
                if epoch != self.epoch {
                    return (Task::none(), None);
                }

                match result {
                    Ok(wrote) => {
                        self.changed += usize::from(wrote);
                        self.advance()
                    }
                    Err(_) => {
                        let flash = self.refusal.set((), Message::RefusalExpired);
                        let (task, verdict) = self.compare();

                        (Task::batch([flash, task]), verdict)
                    }
                }
            }
            Message::Reached(reach) => {
                self.reach = reach;
                (Task::none(), None)
            }
            Message::Pick { row, column, side } => {
                if !self.settling && let Some(Conflict::Table(held)) = self.conflict.as_mut() {
                    held.pick(row, column, side, self.reach);
                    self.retrace();
                }

                (Task::none(), None)
            }
            Message::Flip(row) => {
                if !self.settling && let Some(Conflict::Table(held)) = self.conflict.as_mut() {
                    held.flip(row);
                    self.retrace();
                }

                (Task::none(), None)
            }
            Message::Take(side) => {
                if self.settling {
                    return (Task::none(), None);
                }

                match self.conflict.as_mut() {
                    Some(Conflict::Table(held)) => {
                        held.take(side);
                        self.retrace();
                    }
                    Some(Conflict::Whole(_)) => self.taken = side,
                    None => {}
                }

                (Task::none(), None)
            }
            Message::Settle => self.settle(),
            Message::End => {
                if self.settling || !self.viewing() {
                    return (Task::none(), None);
                }

                if !self.ending.is_set() {
                    return (self.ending.set((), Message::EndExpired), None);
                }

                (Task::none(), Some(self.close("Merge ended")))
            }
            Message::EndExpired => {
                self.ending.expire();
                (Task::none(), None)
            }
            Message::Scrolled(offset) => {
                self.offset = offset;
                (Task::none(), None)
            }
            Message::RefusalExpired => {
                self.refusal.expire();
                (Task::none(), None)
            }
        }
    }

    fn compare(&mut self) -> (Task<Message>, Option<Verdict>) {
        let entry: Option<Entry> = self.session.as_ref().and_then(|session| session.entries.get(self.cursor).cloned());

        let Some(entry) = entry else {
            return (Task::none(), Some(self.close("Merge done")));
        };

        let epoch = self.epoch;

        self.settling = true;

        let task = Task::perform(
            smol::unblock(move || merge::compare(&entry).map(|found| found.map(Box::new))),
            move |result| Message::Compared(epoch, result),
        );

        (task, None)
    }

    fn advance(&mut self) -> (Task<Message>, Option<Verdict>) {
        self.cursor += 1;

        self.compare()
    }

    fn pending(&self) -> bool {
        match self.conflict.as_ref() {
            Some(Conflict::Table(held)) => !held.whole(Side::Mine),
            Some(Conflict::Whole(_)) => self.taken == Side::Theirs,
            None => false,
        }
    }

    fn settle(&mut self) -> (Task<Message>, Option<Verdict>) {
        if self.settling {
            return (Task::none(), None);
        }

        if !self.pending() {
            return self.advance();
        }

        let Some(conflict) = self.conflict.clone() else {
            return (Task::none(), None);
        };

        let epoch = self.epoch;

        self.settling = true;

        let task = Task::perform(
            smol::unblock(move || match conflict {
                Conflict::Table(held) => held.apply(),
                Conflict::Whole(held) => held.take().map(|()| true),
            }),
            move |result| Message::Applied(epoch, result),
        );

        (task, None)
    }

    fn present(&mut self, conflict: Conflict) {
        let total = self.session.as_ref().map_or(0, |session| session.entries.len());
        let clashes = match &conflict {
            Conflict::Table(held) => held.clashes,
            Conflict::Whole(_) => 0,
        };

        self.title = [
            "Merge".to_string(),
            conflict.name().to_string(),
            format!("{} of {}", self.cursor + 1, total),
        ]
        .into_iter()
        .chain((clashes > 0).then(|| plural(clashes, "clash")))
        .collect::<Vec<String>>()
        .join(theme::HEADER_SEPARATOR);

        self.conflict = Some(conflict);
        self.taken = Side::Mine;
        self.ending.clear();
        self.settling = false;
        self.offset = 0.0;
        self.list = widget::Id::unique();
        self.retrace();

        popup::raise(VIEWER.kind());
    }

    fn retrace(&mut self) {
        let Some(Conflict::Table(held)) = self.conflict.as_ref() else {
            self.lines.clear();
            return;
        };

        let shown = held.shown(CONTEXT);
        let numbered = |number: Option<usize>| number.map_or_else(String::new, |number| number.to_string());

        self.lines = shown
            .into_iter()
            .map(|line| match line {
                Shown::Gap { hidden } => Line { gutter: String::new(), body: Body::Gap(format!("  ... {}", plural(hidden, "line"))) },
                Shown::Same { number, text } => Line { gutter: number.to_string(), body: Body::Same(format!("  {text}")) },
                Shown::Only { row, number, side, text, kept } => Line { gutter: numbered(number), body: Body::Only { row, side, text, kept } },
                Shown::Pair { row, number, side, pieces } => Line { gutter: numbered(number), body: Body::Pair { row, side, pieces } },
            })
            .collect();

        let digits = self.lines.iter().map(|line| line.gutter.len()).max().unwrap_or(1).max(1);

        self.gutter = CHAR_WIDTH * digits as f32;
        self.widest = self
            .lines
            .iter()
            .map(|line| {
                let columns = match &line.body {
                    Body::Gap(text) | Body::Same(text) => glyphs::columns(text),
                    Body::Only { text, .. } => glyphs::columns(text) + 2.0,
                    Body::Pair { pieces, .. } => pieces.iter().map(|piece| glyphs::columns(&piece.text)).sum::<f32>() + 2.0,
                };

                LINE_PADDING * 2.0 + self.gutter + GUTTER_GAP + CHAR_WIDTH * columns
            })
            .fold(0.0, f32::max);
    }

    pub(super) fn view(&self, window: Size) -> Option<Element<'_, Message>> {
        let conflict = self.conflict.as_ref()?;

        Some(self.viewer.view(&self.title, VIEWER, window, Message::Viewer, move || {
            let body: Element<'_, Message> = match conflict {
                Conflict::Table(_) => responsive(move |size: Size| self.view_lines(size)).into(),
                Conflict::Whole(held) => container(
                    column![
                        text(WHOLE_NOTE).size(NOTE_SIZE).align_x(Horizontal::Center),
                        text(format!("Mine {}\nTheirs {}", size(held.mine), size(held.theirs)))
                            .size(NOTE_SIZE)
                            .align_x(Horizontal::Center)
                            .style(text::secondary),
                    ]
                        .spacing(RULE_PADDING)
                        .align_x(Horizontal::Center),
                )
                    .center(Length::Fill)
                    .into(),
            };

            let framed = container(container(body).padding(theme::CONSOLE_BORDER_WIDTH))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::mock_console_container);

            column![
                framed,
                space().height(RULE_PADDING),
                rule::horizontal(RULE_THICKNESS),
                space().height(RULE_PADDING),
                self.view_footer(conflict),
            ]
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(POPUP_PADDING)
                .into()
        }, None))
    }

    fn view_footer<'a>(&'a self, conflict: &'a Conflict) -> Element<'a, Message> {
        let free = !self.settling;
        let tabled = matches!(conflict, Conflict::Table(_));

        let (mine, theirs) = match conflict {
            Conflict::Table(held) => (held.whole(Side::Mine), held.whole(Side::Theirs)),
            Conflict::Whole(_) => (self.taken == Side::Mine, self.taken == Side::Theirs),
        };

        let reach = |label: &'static str, reach: Reach| choice(label, self.reach == reach && tabled, (free && tabled).then_some(Message::Reached(reach)));

        let verdict = match (self.refusal.is_set(), self.pending()) {
            (true, _) => theme::sized_button(FAILURE_LABEL, VERDICT_WIDTH, theme::danger_status),
            (false, true) => theme::sized_button("Apply", VERDICT_WIDTH, theme::success_button).on_press_maybe(free.then_some(Message::Settle)),
            (false, false) => theme::sized_button("Skip", VERDICT_WIDTH, theme::danger_button).on_press_maybe(free.then_some(Message::Settle)),
        };

        row![
            reach("Cell", Reach::Cell),
            reach("Row", Reach::Row),
            reach("Column", Reach::Column),
            space().width(ACTION_GAP),
            choice("Mine", mine, free.then_some(Message::Take(Side::Mine))),
            choice("Theirs", theirs, free.then_some(Message::Take(Side::Theirs))),
            space().width(Length::Fill),
            verdict,
            theme::sized_button(if self.ending.is_set() { END_CONFIRM_LABEL } else { END_LABEL }, VERDICT_WIDTH, theme::danger_button)
                .on_press_maybe(free.then_some(Message::End)),
        ]
            .spacing(ACTION_GAP)
            .align_y(Vertical::Center)
            .into()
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
        let gutter = text(line.gutter.as_str())
            .font(font)
            .size(LINE_SIZE)
            .width(Length::Fixed(self.gutter))
            .align_x(Horizontal::Right)
            .wrapping(text::Wrapping::None)
            .style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) });

        let cell = |held: &'a str, tone: Tone| {
            text(held)
                .font(font)
                .size(LINE_SIZE)
                .shaping(glyphs::shaping(held))
                .wrapping(text::Wrapping::None)
                .style(move |theme: &Theme| text::Style { color: Some(ink(theme, tone)) })
        };

        let (body, washed): (Element<'a, Message>, Option<(Side, bool)>) = match &line.body {
            Body::Gap(held) | Body::Same(held) => (cell(held, Tone::Weak).into(), None),
            Body::Only { row, side, text: held, kept } => {
                let tone = if *kept { Tone::Side(*side) } else { Tone::Weak };
                let marked = row![cell(mark(*side), tone), cell(held, tone)];

                (mouse_area(marked).on_press(Message::Flip(*row)).into(), Some((*side, *kept)))
            }
            Body::Pair { row, side, pieces } => {
                let mut cells = Row::with_capacity(pieces.len() + 1).push(cell(mark(*side), Tone::Side(*side)));

                for piece in pieces {
                    let Some(column) = piece.column else {
                        cells = cells.push(cell(&piece.text, Tone::Weak));
                        continue;
                    };

                    let (side, picked, clash) = (*side, piece.picked, piece.clash);
                    let tone = if picked { Tone::Side(side) } else { Tone::Weak };
                    let chip = container(cell(&piece.text, tone))
                        .height(Length::Fixed(LINE_HEIGHT))
                        .align_y(Vertical::Center)
                        .style(move |theme: &Theme| chip(theme, side, picked, clash));

                    cells = cells.push(mouse_area(chip).on_press(Message::Pick { row: *row, column, side }));
                }

                (cells.align_y(Vertical::Center).into(), None)
            }
        };

        container(row![gutter, body].spacing(GUTTER_GAP).align_y(Vertical::Center))
            .width(Length::Fixed(width))
            .height(Length::Fixed(LINE_HEIGHT))
            .align_y(Vertical::Center)
            .padding(Padding::default().left(LINE_PADDING).right(LINE_PADDING))
            .style(move |theme: &Theme| wash(theme, washed))
            .into()
    }
}

#[derive(Clone, Copy)]
enum Tone {
    Weak,
    Side(Side),
}

fn mark(side: Side) -> &'static str {
    match side {
        Side::Mine => "< ",
        Side::Theirs => "> ",
    }
}

fn hue(theme: &Theme, side: Side) -> Color {
    match side {
        Side::Mine => theme.palette().primary,
        Side::Theirs => theme.palette().success,
    }
}

fn ink(theme: &Theme, tone: Tone) -> Color {
    match tone {
        Tone::Weak => theme::weak_text_color(theme),
        Tone::Side(side) => hue(theme, side),
    }
}

fn chip(theme: &Theme, side: Side, picked: bool, clash: bool) -> container::Style {
    let alpha = if picked { TINT_PICKED } else { TINT_IDLE };

    container::Style {
        background: Some(Background::Color(Color { a: alpha, ..hue(theme, side) })),
        border: Border {
            color: theme.palette().danger,
            width: if clash { CLASH_BORDER } else { 0.0 },
            ..Border::default()
        },
        ..container::Style::default()
    }
}

fn wash(theme: &Theme, held: Option<(Side, bool)>) -> container::Style {
    container::Style {
        background: held.map(|(side, kept)| Background::Color(Color { a: if kept { TINT_PICKED } else { TINT_IDLE }, ..hue(theme, side) })),
        ..container::Style::default()
    }
}

fn choice<'a>(label: &'a str, active: bool, press: Option<Message>) -> Element<'a, Message> {
    let live = press.is_some();

    theme::sized_button(label, CHOICE_WIDTH, move |theme: &Theme, status| match live {
        true => theme::toggle_button(theme, status, active),
        false => theme::inert_button(theme, status),
    })
        .on_press_maybe(press)
        .into()
}
