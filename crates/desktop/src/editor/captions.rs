use iced::alignment::Vertical;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Column};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::captions::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, FAILURE_LABEL};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(460.0, 520.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Captions, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const CARD_GAP: f32 = 6.0;
const CARD_PADDING: f32 = 8.0;
const LABEL_SIZE: f32 = 12.0;
const HEADING_SIZE: f32 = 14.0;
const NOTE_SIZE: f32 = 11.0;
const INPUT_SIZE: f32 = 13.0;
const INPUT_PADDING: f32 = 4.0;
const RAW_WIDTH: f32 = 280.0;
const LABEL_WIDTH: f32 = 120.0;
const BUTTON_SIZE: f32 = 13.0;
const BUTTON_PADDING: f32 = 8.0;
const SCROLL_GAP: f32 = 12.0;
const FRAME_GAP: f32 = 3.0;
const FRAME_INSET: f32 = theme::CARD_BORDER_WIDTH + FRAME_GAP;

const SYNC_LABEL: &str = "Sync With \"game\"";

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Typed(usize, String),
    Sync,
    ConfirmExpired,
    FailureExpired,
}

#[derive(Default)]
pub(super) struct State {
    draft: Option<Draft>,
    frame: popup::State,
    typed: Option<(usize, String)>,
    confirm: Slot<()>,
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

        let moved = current.plan.held(vfs).is_some() != (current.read_from != current.plan.game);

        if current.plan != plan || drifted(current) || moved {
            self.typed = None;
            self.draft = Draft::load(plan, vfs);
        }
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
            Message::Typed(at, typed) => {
                let Some(draft) = self.draft.as_mut() else {
                    return Task::none();
                };

                let changed = draft.write(at, &typed);

                self.typed = Some((at, typed));

                if changed && !draft.persist(vfs) {
                    return self.failed.set((), Message::FailureExpired);
                }

                Task::none()
            }
            Message::Sync => {
                if !self.confirm.take(&()) {
                    return self.confirm.set((), Message::ConfirmExpired);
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

    fn typed_or(&self, at: usize, current: &str) -> String {
        match &self.typed {
            Some((held, typed)) if *held == at => typed.clone(),
            _ => current.to_owned(),
        }
    }

    pub(super) fn view(&self, window: Size) -> Option<Element<'_, Message>> {
        let draft = self.draft.as_ref()?;

        Some(self.frame.view(&draft.plan.label, POPUP, window, Message::Popup, move || self.body(draft), None))
    }

    fn body<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let listing: Element<'_, Message> = match (draft.row.is_some(), draft.plan.values) {
            (false, _) => container(theme::centered_text(MISSING_LABEL).size(LABEL_SIZE).style(text::danger))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            (true, EditorMode::Raw) => self.raw(draft),
            (true, EditorMode::Resolved) => self.resolved(draft),
        };

        let framed = container(
            smooth_scroll(scrollable(container(listing).padding(Padding::default().right(SCROLL_GAP))).width(Length::Fill).height(Length::Fill)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(FRAME_INSET)
        .style(theme::card_container_outlined);

        let label = match (self.failed.is_set() || draft.failed, self.confirm.is_set()) {
            (true, _) => FAILURE_LABEL,
            (false, true) => CONFIRM_LABEL,
            (false, false) => SYNC_LABEL,
        };

        let sync = button(theme::button_label(label).size(BUTTON_SIZE))
            .width(Length::Fill)
            .padding(BUTTON_PADDING)
            .style(theme::danger_button)
            .on_press(Message::Sync);

        column![framed, sync]
            .spacing(GAP)
            .padding(BODY_PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn input<'a>(&'a self, at: usize, current: &str, width: Length) -> Element<'a, Message> {
        text_input("", &self.typed_or(at, current))
            .on_input(move |typed| Message::Typed(at, typed))
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(width)
            .style(theme::rounded_input)
            .into()
    }

    fn raw<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let mut rows = Column::new().spacing(CARD_GAP).width(Length::Fill);

        for at in 0..draft.plan.layout.width().max(draft.line.cells.len()) {
            let current = draft.line.cell(at);
            let label = text(format!("{CELL_LABEL} {}", at + 1)).size(LABEL_SIZE).width(Length::Fill);

            let control: Element<'_, Message> = match draft.plan.layout.keyed() && at == KEY_CELL {
                true => text(current.to_owned()).size(INPUT_SIZE).width(Length::Fixed(RAW_WIDTH)).into(),
                false => self.input(at, current, Length::Fixed(RAW_WIDTH)),
            };

            rows = rows.push(row![label, control].spacing(GAP).align_y(Vertical::Center));
        }

        rows.into()
    }

    fn resolved<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let layout = draft.plan.layout;
        let mut cards = Column::new().spacing(CARD_GAP).width(Length::Fill);

        if let Some((first, count)) = layout.span() {
            let mut rows = column![text(layout.title()).size(HEADING_SIZE)].spacing(CARD_GAP);

            for at in first..first + count {
                rows = rows.push(
                    row![
                        text(format!("{SPAN_LABEL} {}", at - first + 1)).size(LABEL_SIZE).width(Length::Fixed(LABEL_WIDTH)),
                        self.input(at, draft.line.cell(at), Length::Fill)
                    ]
                    .spacing(GAP)
                    .align_y(Vertical::Center),
                );
            }

            cards = cards.push(container(rows).width(Length::Fill).padding(CARD_PADDING).style(theme::card_container_outlined));
        }

        for group in layout.groups() {
            let mut rows = column![text(group.heading).size(HEADING_SIZE)].spacing(CARD_GAP);

            for (at, label) in group.cells {
                rows = rows.push(
                    row![text(*label).size(LABEL_SIZE).width(Length::Fixed(LABEL_WIDTH)), self.input(*at, draft.line.cell(*at), Length::Fill)]
                        .spacing(GAP)
                        .align_y(Vertical::Center),
                );
            }

            cards = cards.push(container(rows).width(Length::Fill).padding(CARD_PADDING).style(theme::card_container_outlined));
        }

        cards.push(text(layout.note()).size(NOTE_SIZE).style(text::secondary)).into()
    }
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
