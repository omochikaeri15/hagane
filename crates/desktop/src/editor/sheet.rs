use iced::alignment::Vertical;
use iced::widget::{button, column, container, responsive, row, scrollable, space, text, text_input, Column, Id};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::preview;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::sheet::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, FAILURE_LABEL};
use crate::common::row_window::{self, RowWindow};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(420.0, 520.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Sheet, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const LABEL_SIZE: f32 = 12.0;
const INPUT_SIZE: f32 = 13.0;
const INPUT_PADDING: f32 = 4.0;
const INPUT_WIDTH: f32 = 110.0;
const BUTTON_SIZE: f32 = 13.0;
const BUTTON_PADDING: f32 = 8.0;
const SCROLL_GAP: f32 = 12.0;
const FRAME_GAP: f32 = 3.0;
const FRAME_INSET: f32 = theme::CARD_BORDER_WIDTH + FRAME_GAP;

const SYNC_LABEL: &str = "Sync With \"game\"";
const SEARCH_HINT: &str = "Search Field...";

fn list_id() -> Id {
    Id::new("sheet-list")
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Searched(String),
    Changed(usize, String),
    Scrolled(f32),
    Sync,
    ConfirmExpired,
    FailureExpired,
}

#[derive(Default)]
pub(super) struct State {
    draft: Option<Draft>,
    frame: popup::State,
    query: String,
    shown: Vec<usize>,
    offset: f32,
    confirm: Slot<()>,
    failed: Slot<()>,
}

pub(super) fn kind() -> popup::Kind {
    POPUP.kind()
}

impl State {
    pub(super) fn begin(&mut self, plan: Plan, nudge: usize, vfs: &Vfs) {
        self.frame = popup::cascaded(nudge);
        self.query.clear();
        self.offset = 0.0;
        self.confirm.clear();
        self.failed.clear();
        self.draft = Draft::load(plan, vfs);
        self.refilter();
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

    fn refilter(&mut self) {
        let needle = self.query.trim().to_lowercase();

        self.shown = self.draft.as_ref().map_or_else(Vec::new, |draft| {
            (0..draft.labels.len())
                .filter(|index| {
                    needle.is_empty()
                        || draft.labels.get(*index).is_some_and(|label| label.to_lowercase().contains(&needle))
                        || (draft.plan.sheet.textual()
                            && draft.inputs.get(*index).is_some_and(|input| input.to_lowercase().contains(&needle)))
                })
                .collect()
        });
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
            self.draft = Draft::load(plan, vfs);
            self.refilter();
        }
    }

    pub(super) fn update(&mut self, message: Message, vfs: &Vfs) -> Task<Message> {
        match message {
            Message::Popup(msg) => {
                if self.frame.update(msg, POPUP) {
                    self.draft = None;
                    self.confirm.clear();
                    self.failed.clear();
                }

                Task::none()
            }
            Message::Searched(query) => {
                self.query = query;
                self.offset = 0.0;
                self.refilter();

                iced::widget::operation::scroll_to(list_id(), scrollable::AbsoluteOffset { x: 0.0, y: 0.0 })
            }
            Message::Changed(index, typed) => {
                let Some(draft) = self.draft.as_mut() else {
                    return Task::none();
                };

                if draft.edit(index, &typed) && !draft.persist(vfs) {
                    return self.failed.set((), Message::FailureExpired);
                }

                Task::none()
            }
            Message::Scrolled(offset) => {
                self.offset = offset;

                Task::none()
            }
            Message::Sync => {
                if !self.confirm.take(&()) {
                    return self.confirm.set((), Message::ConfirmExpired);
                }

                let restored = self.draft.as_mut().is_some_and(|draft| draft.restore(vfs));

                self.refilter();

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

    pub(super) fn view(&self, window: Size) -> Option<Element<'_, Message>> {
        let draft = self.draft.as_ref()?;

        Some(self.frame.view(&draft.plan.label, POPUP, window, Message::Popup, move || self.body(draft), None))
    }

    fn body<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let search = text_input(SEARCH_HINT, &self.query)
            .on_input(Message::Searched)
            .padding(INPUT_PADDING + 2.0)
            .size(INPUT_SIZE)
            .width(Length::Fill)
            .style(theme::rounded_input);

        let listing: Element<'_, Message> = match self.shown.is_empty() {
            true => container(theme::centered_text(EMPTY_LABEL).size(LABEL_SIZE).style(text::danger))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            false => responsive(move |size: Size| self.rows(draft, size)).into(),
        };

        let framed = container(listing)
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

        column![search, framed, sync]
            .spacing(GAP)
            .padding(BODY_PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn rows<'a>(&'a self, draft: &'a Draft, size: Size) -> Element<'a, Message> {
        let pitch = draft.plan.sheet.pitch();

        let RowWindow { range, pad_before, pad_after } =
            row_window::compute_with(self.shown.len(), size.height, self.offset, pitch, 0.0);

        let mut list = Column::with_capacity(range.len() + 2).width(Length::Fill);

        if pad_before > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_before)));
        }

        for at in range {
            let Some(&index) = self.shown.get(at) else {
                continue;
            };

            list = list.push(line(draft, index, pitch));
        }

        if pad_after > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_after)));
        }

        let area = scrollable(container(list).padding(Padding::default().right(SCROLL_GAP)))
            .id(list_id())
            .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
            .width(Length::Fill)
            .height(Length::Fill);

        smooth_scroll(area).into()
    }
}

fn line(draft: &Draft, index: usize, pitch: f32) -> Element<'_, Message> {
    let label = draft.labels.get(index).map_or("", String::as_str);
    let input = draft.inputs.get(index).map_or("", String::as_str);

    let field = text_input("", input)
        .on_input(move |typed| Message::Changed(index, typed))
        .padding(INPUT_PADDING)
        .size(INPUT_SIZE)
        .style(theme::rounded_input);

    let body: Element<'_, Message> = match draft.plan.sheet.textual() {
        true => column![text(label).size(LABEL_SIZE), field.width(Length::Fill)].spacing(2).into(),
        false => row![text(label).size(LABEL_SIZE).width(Length::Fill), field.width(Length::Fixed(INPUT_WIDTH))]
            .spacing(GAP)
            .align_y(Vertical::Center)
            .into(),
    };

    container(body).height(Length::Fixed(pitch)).align_y(Vertical::Center).into()
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
