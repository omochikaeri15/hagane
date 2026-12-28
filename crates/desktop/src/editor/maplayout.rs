use iced::alignment::Vertical;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Column};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::maplayout::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, CONFIRM_SHORT_LABEL, FAILURE_LABEL};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(440.0, 540.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::MapLayout, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const CARD_GAP: f32 = 6.0;
const CARD_PADDING: f32 = 8.0;
const UNIT_GAP: f32 = 4.0;
const HEADING_SIZE: f32 = 14.0;
const LABEL_SIZE: f32 = 12.0;
const NOTE_SIZE: f32 = 11.0;
const INPUT_SIZE: f32 = 13.0;
const INPUT_PADDING: f32 = 4.0;
const NUMBER_WIDTH: f32 = 70.0;
const BUTTON_SIZE: f32 = 13.0;
const BUTTON_PADDING: f32 = 8.0;
const SMALL_PADDING: [f32; 2] = [3.0, 8.0];
const SCROLL_GAP: f32 = 12.0;
const FRAME_GAP: f32 = 3.0;
const FRAME_INSET: f32 = theme::CARD_BORDER_WIDTH + FRAME_GAP;

const SYNC_LABEL: &str = "Sync With \"game\"";
const REMOVE_LABEL: &str = "Remove";

#[derive(Clone, PartialEq, Eq)]
enum Intent {
    Remove(usize, usize),
    Sync,
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Typed(usize, usize, String),
    Add(usize),
    Remove(usize, usize),
    Sync,
    ConfirmExpired,
    FailureExpired,
}

#[derive(Default)]
pub(super) struct State {
    draft: Option<Draft>,
    frame: popup::State,
    typed: Option<(usize, usize, String)>,
    confirm: Slot<Intent>,
    failed: Slot<()>,
}

pub(super) fn kind() -> popup::Kind {
    POPUP.kind()
}

impl State {
    pub(super) fn begin(&mut self, plan: Plan, nudge: usize, vfs: &Vfs) {
        self.frame = popup::cascaded(nudge);
        self.typed = None;
        self.confirm.clear();
        self.failed.clear();
        self.draft = Draft::load(plan, vfs);
    }

    pub(super) fn drafting(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn raised(&self) -> u64 {
        self.frame.raised()
    }

    pub(super) fn drifted(&self) -> bool {
        self.draft.as_ref().is_some_and(drifted)
    }

    pub(super) fn sync(&mut self, plan: Option<Plan>, vfs: &Vfs) {
        let Some(current) = self.draft.as_ref() else {
            return;
        };

        let Some(plan) = plan else {
            self.draft = None;

            return;
        };

        let moved = current.plan.held(vfs).is_some() != !current.plan.shipped(&current.read_from);

        if current.plan != plan || drifted(current) || moved {
            self.typed = None;
            self.draft = Draft::load(plan, vfs);
        }
    }

    fn settle(&mut self, changed: bool, vfs: &Vfs) -> Task<Message> {
        let Some(draft) = self.draft.as_mut() else {
            return Task::none();
        };

        if changed && !draft.persist(vfs) {
            return self.failed.set((), Message::FailureExpired);
        }

        Task::none()
    }

    pub(super) fn update(&mut self, message: Message, vfs: &Vfs) -> Task<Message> {
        match message {
            Message::Popup(msg) => {
                if self.frame.update(msg, POPUP) {
                    self.draft = None;
                    self.typed = None;
                    self.confirm.clear();
                    self.failed.clear();
                }

                Task::none()
            }
            Message::Typed(line, at, typed) => {
                let changed = numeric(&typed) && self.draft.as_mut().is_some_and(|draft| draft.write(line, at, &typed));

                self.typed = Some((line, at, typed));

                self.settle(changed, vfs)
            }
            Message::Add(section) => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.add(section));

                self.settle(changed, vfs)
            }
            Message::Remove(section, point) => {
                if !self.confirm.take(&Intent::Remove(section, point)) {
                    return self.confirm.set(Intent::Remove(section, point), Message::ConfirmExpired);
                }

                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.remove(section, point));

                self.settle(changed, vfs)
            }
            Message::Sync => {
                if !self.confirm.take(&Intent::Sync) {
                    return self.confirm.set(Intent::Sync, Message::ConfirmExpired);
                }

                self.typed = None;

                let restored = self.draft.as_mut().is_some_and(|draft| draft.restore(vfs));

                match restored {
                    true => Task::none(),
                    false => self.failed.set((), Message::FailureExpired),
                }
            }
            Message::ConfirmExpired => {
                self.confirm.expire();

                Task::none()
            }
            Message::FailureExpired => {
                self.failed.expire();

                Task::none()
            }
        }
    }

    fn typed_or(&self, line: usize, at: usize, current: &str) -> String {
        match &self.typed {
            Some((held_line, held_at, typed)) if *held_line == line && *held_at == at => typed.clone(),
            _ => current.to_owned(),
        }
    }

    pub(super) fn view(&self, window: Size) -> Option<Element<'_, Message>> {
        let draft = self.draft.as_ref()?;

        Some(self.frame.view(&draft.plan.label, POPUP, window, Message::Popup, move || self.body(draft), None))
    }

    fn body<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let listing: Element<'_, Message> = match draft.lines.is_empty() {
            true => container(theme::centered_text(EMPTY_LABEL).size(LABEL_SIZE).style(text::danger))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            false => self.listing(draft),
        };

        let framed = container(
            smooth_scroll(scrollable(container(listing).padding(Padding::default().right(SCROLL_GAP))).width(Length::Fill).height(Length::Fill)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(FRAME_INSET)
        .style(theme::card_container_outlined);

        let label = match (self.failed.is_set() || draft.failed, self.confirm.armed_for(&Intent::Sync)) {
            (true, _) => FAILURE_LABEL,
            (false, true) => CONFIRM_LABEL,
            (false, false) => SYNC_LABEL,
        };

        let sync = button(theme::button_label(label).size(BUTTON_SIZE))
            .width(Length::Fill)
            .padding(BUTTON_PADDING)
            .style(theme::danger_button)
            .on_press_maybe(draft.plan.game.is_some().then_some(Message::Sync));

        column![framed, sync]
            .spacing(GAP)
            .padding(BODY_PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn number<'a>(&'a self, draft: &'a Draft, line: usize, at: usize) -> Element<'a, Message> {
        text_input("", &self.typed_or(line, at, cell(draft.line(line), at)))
            .on_input(move |typed| Message::Typed(line, at, typed))
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(Length::Fixed(NUMBER_WIDTH))
            .style(theme::rounded_input)
            .into()
    }

    fn listing<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let raw = draft.plan.values == EditorMode::Raw;
        let mut cards = Column::new().spacing(CARD_GAP).width(Length::Fill);

        let mut color = row![].spacing(GAP).align_y(Vertical::Center);

        for (at, label) in COLOR_LABELS.iter().enumerate().take(COLOR_CELLS) {
            color = color.push(text(*label).size(LABEL_SIZE)).push(self.number(draft, 0, at));
        }

        cards = cards.push(card(column![text(COLOR_HEADING).size(HEADING_SIZE), color].spacing(CARD_GAP).into()));

        for (index, section) in draft.sections.iter().enumerate() {
            let heading = format!("{SECTION_LABEL} {}: {} {STAGES_LABEL}", letter(index), section.points.len());
            let mut rows = Column::new().spacing(UNIT_GAP).width(Length::Fill);

            if raw {
                rows = rows.push(row![text(COUNT_LABEL).size(LABEL_SIZE).width(Length::Fill), self.number(draft, section.head, COUNT_CELL)].spacing(GAP).align_y(Vertical::Center));
            }

            for (position, line) in section.points.iter().enumerate() {
                let armed = self.confirm.armed_for(&Intent::Remove(index, position));

                let remove = button(theme::centered_text(if armed { CONFIRM_SHORT_LABEL } else { REMOVE_LABEL }).size(LABEL_SIZE))
                    .padding(SMALL_PADDING)
                    .style(theme::danger_button)
                    .on_press_maybe((section.points.len() > 1).then_some(Message::Remove(index, position)));

                rows = rows.push(
                    row![
                        text(format!("{STAGE_LABEL} {}", position + 1)).size(LABEL_SIZE).width(Length::Fill),
                        text(X_LABEL).size(NOTE_SIZE),
                        self.number(draft, *line, X_CELL),
                        text(Y_LABEL).size(NOTE_SIZE),
                        self.number(draft, *line, Y_CELL),
                        remove
                    ]
                    .spacing(GAP)
                    .align_y(Vertical::Center),
                );
            }

            let add = button(theme::centered_text(ADD_LABEL).size(LABEL_SIZE))
                .padding(SMALL_PADDING)
                .style(theme::primary_button)
                .on_press(Message::Add(index));

            cards = cards.push(card(column![text(heading).size(HEADING_SIZE), rows, add].spacing(CARD_GAP).into()));
        }

        let note = match raw {
            true => RAW_NOTE,
            false => NOTE,
        };

        cards.push(text(note).size(NOTE_SIZE).style(text::secondary)).into()
    }
}

fn card(body: Element<'_, Message>) -> Element<'_, Message> {
    container(body).width(Length::Fill).padding(CARD_PADDING).style(theme::card_container_outlined).into()
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
