use iced::alignment::Vertical;
use iced::widget::{button, column, container, pick_list, row, scrollable, text, text_input, Column};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::formats::json::Value;
use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::records::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, FAILURE_LABEL};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(420.0, 460.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Records, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const ROW_GAP: f32 = 6.0;
const LABEL_SIZE: f32 = 12.0;
const INPUT_SIZE: f32 = 13.0;
const INPUT_PADDING: f32 = 4.0;
const INPUT_WIDTH: f32 = 170.0;
const BUTTON_SIZE: f32 = 13.0;
const BUTTON_PADDING: f32 = 8.0;
const SCROLL_GAP: f32 = 12.0;
const FRAME_GAP: f32 = 3.0;
const FRAME_INSET: f32 = theme::CARD_BORDER_WIDTH + FRAME_GAP;

const SYNC_LABEL: &str = "Sync With \"game\"";
const HEADING_SIZE: f32 = 13.0;
const SECTION_GAP: f32 = 6.0;

#[derive(Clone, PartialEq, Eq, Debug)]
struct Choice {
    raw: i32,
    label: &'static str,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.label)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Pick {
    raw: i32,
    label: String,
}

impl std::fmt::Display for Pick {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Changed(usize, String),
    Sync,
    ConfirmExpired,
    FailureExpired,
}

#[derive(Default)]
pub(super) struct State {
    draft: Option<Draft>,
    frame: popup::State,
    confirm: Slot<()>,
    failed: Slot<()>,
}

pub(super) fn kind() -> popup::Kind {
    POPUP.kind()
}

impl State {
    pub(super) fn begin(&mut self, plan: Plan, nudge: usize, vfs: &Vfs) {
        self.frame = popup::cascaded(nudge);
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
            self.draft = Draft::load(plan, vfs);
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
            Message::Changed(index, typed) => {
                let Some(draft) = self.draft.as_mut() else {
                    return Task::none();
                };

                if draft.edit(index, &typed) && !draft.persist(vfs) {
                    return self.failed.set((), Message::FailureExpired);
                }

                Task::none()
            }
            Message::Sync => {
                if !self.confirm.take(&()) {
                    return self.confirm.set((), Message::ConfirmExpired);
                }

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

    pub(super) fn view(&self, window: Size) -> Option<Element<'_, Message>> {
        let draft = self.draft.as_ref()?;

        Some(self.frame.view(&draft.plan.label, POPUP, window, Message::Popup, move || self.body(draft), None))
    }

    fn body<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let listing: Element<'_, Message> = match draft.records.is_empty() {
            true => container(theme::centered_text(MISSING_LABEL).size(LABEL_SIZE).style(text::danger))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            false => {
                let mut rows = Column::new().spacing(ROW_GAP).width(Length::Fill);
                let mut index = 0;
                let depth = draft.plan.path.len();

                for record in &draft.records {
                    if let Some(suffix) = record.path.get(depth..).filter(|suffix| !suffix.is_empty()) {
                        let heading = match draft.plan.values {
                            EditorMode::Raw => suffix.join(PATH_JOINT),
                            EditorMode::Resolved => draft.plan.book.section(suffix),
                        };

                        rows = rows.push(container(text(heading).size(HEADING_SIZE)).padding(Padding::default().top(SECTION_GAP)));
                    }

                    for field in &record.fields {
                        rows = rows.push(field_row(draft, index, &field.key, &field.value));
                        index += 1;
                    }
                }

                smooth_scroll(
                    scrollable(container(rows).padding(Padding::default().right(SCROLL_GAP)))
                        .width(Length::Fill)
                        .height(Length::Fill),
                )
                .into()
            }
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

        column![framed, sync]
            .spacing(GAP)
            .padding(BODY_PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

fn field_row<'a>(draft: &'a Draft, index: usize, key: &'a str, value: &'a Value) -> Element<'a, Message> {
    let label = match draft.plan.values {
        EditorMode::Raw => key.to_owned(),
        EditorMode::Resolved => draft.plan.book.label(key),
    };

    let input = draft.inputs.get(index).map_or("", String::as_str);

    let named = match draft.plan.values {
        EditorMode::Raw => None,
        EditorMode::Resolved => draft.plan.named.iter().find(|(held, _)| *held == key).map(|(_, options)| options),
    };

    let control: Element<'_, Message> = match (draft.rule(key), value) {
        (_, Value::Number(number)) if named.is_some() => {
            let options: Vec<Pick> = named.map_or_else(Vec::new, |options| options.iter().map(|(raw, label)| Pick { raw: *raw, label: label.clone() }).collect());
            let current = number.parse::<i32>().ok();
            let chosen = options.iter().find(|option| Some(option.raw) == current).cloned();

            match chosen {
                Some(chosen) => pick_list(options, Some(chosen), move |picked: Pick| Message::Changed(index, picked.raw.to_string()))
                    .text_size(INPUT_SIZE)
                    .width(Length::Fixed(INPUT_WIDTH))
                    .style(theme::combo_box)
                    .into(),
                None => numeric(index, input),
            }
        }
        (Rule::Choice(choices), Value::Number(number)) => {
            let options: Vec<Choice> = choices.iter().map(|(raw, label)| Choice { raw: *raw, label }).collect();
            let current = number.parse::<i32>().ok();
            let chosen = options.iter().find(|option| Some(option.raw) == current).cloned();

            match chosen {
                Some(chosen) => pick_list(options, Some(chosen), move |picked: Choice| Message::Changed(index, picked.raw.to_string()))
                    .text_size(INPUT_SIZE)
                    .width(Length::Fixed(INPUT_WIDTH))
                    .style(theme::combo_box)
                    .into(),
                None => numeric(index, input),
            }
        }
        (_, Value::Other) => text(input).size(INPUT_SIZE).width(Length::Fixed(INPUT_WIDTH)).into(),
        _ => numeric(index, input),
    };

    row![text(label).size(LABEL_SIZE).width(Length::Fill), control].spacing(GAP).align_y(Vertical::Center).into()
}

fn numeric(index: usize, input: &str) -> Element<'_, Message> {
    text_input("", input)
        .on_input(move |typed| Message::Changed(index, typed))
        .padding(INPUT_PADDING)
        .size(INPUT_SIZE)
        .width(Length::Fixed(INPUT_WIDTH))
        .style(theme::rounded_input)
        .into()
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
