use iced::alignment::Vertical;
use iced::widget::{button, column, container, pick_list, row, scrollable, text, text_input, Column};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::gift::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, CONFIRM_SHORT_LABEL, FAILURE_LABEL};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(420.0, 460.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Gift, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const CARD_GAP: f32 = 6.0;
const CARD_PADDING: f32 = 8.0;
const LABEL_SIZE: f32 = 12.0;
const NOTE_SIZE: f32 = 11.0;
const INPUT_SIZE: f32 = 13.0;
const INPUT_PADDING: f32 = 4.0;
const QUANTITY_WIDTH: f32 = 70.0;
const BUTTON_SIZE: f32 = 13.0;
const BUTTON_PADDING: f32 = 8.0;
const SMALL_PADDING: [f32; 2] = [3.0, 8.0];
const SCROLL_GAP: f32 = 12.0;
const FRAME_GAP: f32 = 3.0;
const FRAME_INSET: f32 = theme::CARD_BORDER_WIDTH + FRAME_GAP;

const SYNC_LABEL: &str = "Sync With \"game\"";
const REMOVE_LABEL: &str = "Remove";

#[derive(Clone, PartialEq, Eq, Debug)]
struct Choice {
    raw: i64,
    label: String,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Intent {
    Remove(usize),
    Sync,
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Raw(String),
    Item(usize, i64),
    Quantity(usize, String),
    Add,
    Remove(usize),
    Sync,
    ConfirmExpired,
    FailureExpired,
}

#[derive(Default)]
pub(super) struct State {
    draft: Option<Draft>,
    frame: popup::State,
    typed: Option<(Option<usize>, String)>,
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

        let moved = current.plan.held(vfs).is_some() != (current.read_from != current.plan.game);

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
            Message::Raw(typed) => {
                let changed = self.draft.as_mut().is_some_and(|draft| draft.set_raw(&typed));

                self.typed = Some((None, typed));

                self.settle(changed, vfs)
            }
            Message::Item(at, item) => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| {
                    let mut held = draft.rewards();

                    if let Some(reward) = held.get_mut(at) {
                        reward.0 = item;
                    }

                    draft.set_rewards(&held)
                });

                self.settle(changed, vfs)
            }
            Message::Quantity(at, typed) => {
                if !typed.chars().all(|glyph| glyph.is_ascii_digit()) {
                    return Task::none();
                }

                let parsed = typed.parse::<i64>().ok();
                self.typed = Some((Some(at), typed));

                let Some(quantity) = parsed.filter(|quantity| *quantity >= 1) else {
                    return Task::none();
                };

                let changed = self.draft.as_mut().is_some_and(|draft| {
                    let mut held = draft.rewards();

                    if let Some(reward) = held.get_mut(at) {
                        reward.1 = quantity;
                    }

                    draft.set_rewards(&held)
                });

                self.settle(changed, vfs)
            }
            Message::Add => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| {
                    let mut held = draft.rewards();

                    if held.len() >= MAX_REWARDS {
                        return false;
                    }

                    held.push((NEW_ITEM, NEW_QUANTITY));

                    draft.set_rewards(&held)
                });

                self.settle(changed, vfs)
            }
            Message::Remove(at) => {
                if !self.confirm.take(&Intent::Remove(at)) {
                    return self.confirm.set(Intent::Remove(at), Message::ConfirmExpired);
                }

                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| {
                    let mut held = draft.rewards();

                    if at < held.len() {
                        held.remove(at);
                    }

                    draft.set_rewards(&held)
                });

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

    fn typed_or(&self, slot: Option<usize>, current: String) -> String {
        match &self.typed {
            Some((held, typed)) if *held == slot => typed.clone(),
            _ => current,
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

        let label = match (self.failed.is_set() || draft.failed, self.confirm.armed_for(&Intent::Sync)) {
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

    fn raw<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let current: Vec<&str> = draft.line().split(DELIMITER).map(str::trim).collect();

        let field = text_input("", &self.typed_or(None, current.join(LIST_JOINT)))
            .on_input(Message::Raw)
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(Length::Fill)
            .style(theme::rounded_input);

        column![text(RAW_LABEL).size(LABEL_SIZE), field, text(RAW_NOTE).size(NOTE_SIZE).style(text::secondary)].spacing(4).into()
    }

    fn resolved<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let held = draft.rewards();
        let mut rows = Column::new().spacing(CARD_GAP).width(Length::Fill);

        for (at, (item, quantity)) in held.iter().enumerate() {
            let mut options: Vec<Choice> = draft.plan.items.iter().map(|(raw, label)| Choice { raw: *raw, label: label.clone() }).collect();

            if !options.iter().any(|choice| choice.raw == *item) {
                options.push(Choice { raw: *item, label: item.to_string() });
            }

            let chosen = options.iter().find(|choice| choice.raw == *item).cloned();

            let pick = pick_list(options, chosen, move |picked: Choice| Message::Item(at, picked.raw))
                .text_size(INPUT_SIZE)
                .width(Length::Fill)
                .style(theme::combo_box);

            let amount = text_input("", &self.typed_or(Some(at), quantity.to_string()))
                .on_input(move |typed| Message::Quantity(at, typed))
                .padding(INPUT_PADDING)
                .size(INPUT_SIZE)
                .width(Length::Fixed(QUANTITY_WIDTH))
                .style(theme::rounded_input);

            let armed = self.confirm.armed_for(&Intent::Remove(at));

            let remove = button(theme::centered_text(if armed { CONFIRM_SHORT_LABEL } else { REMOVE_LABEL }).size(LABEL_SIZE))
                .padding(SMALL_PADDING)
                .style(theme::danger_button)
                .on_press(Message::Remove(at));

            rows = rows.push(row![pick, text(QUANTITY_LABEL).size(LABEL_SIZE), amount, remove].spacing(GAP).align_y(Vertical::Center));
        }

        if held.is_empty() {
            rows = rows.push(text(EMPTY_LABEL).size(NOTE_SIZE).style(text::secondary));
        }

        let add = button(theme::centered_text(ADD_LABEL).size(LABEL_SIZE))
            .padding(SMALL_PADDING)
            .width(Length::Fill)
            .style(theme::primary_button)
            .on_press_maybe((held.len() < MAX_REWARDS).then_some(Message::Add));

        let mut body = column![rows, add].spacing(CARD_GAP);

        if held.len() >= MAX_REWARDS {
            body = body.push(text(FULL_NOTE).size(NOTE_SIZE).style(text::secondary));
        }

        container(body).width(Length::Fill).padding(CARD_PADDING).style(theme::card_container_outlined).into()
    }
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
