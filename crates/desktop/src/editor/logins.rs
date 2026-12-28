use iced::alignment::Vertical;
use iced::widget::{button, column, container, row, scrollable, text, text_input, toggler, Column};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::logins::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, CONFIRM_SHORT_LABEL, FAILURE_LABEL};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(520.0, 560.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Logins, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const CARD_GAP: f32 = 6.0;
const CARD_PADDING: f32 = 8.0;
const ROW_GAP: f32 = 4.0;
const HEADING_SIZE: f32 = 14.0;
const LABEL_SIZE: f32 = 12.0;
const NOTE_SIZE: f32 = 11.0;
const INPUT_SIZE: f32 = 13.0;
const INPUT_PADDING: f32 = 4.0;
const LABEL_WIDTH: f32 = 130.0;
const NUMBER_WIDTH: f32 = 80.0;
const BUTTON_SIZE: f32 = 13.0;
const BUTTON_PADDING: f32 = 8.0;
const SMALL_PADDING: [f32; 2] = [3.0, 8.0];
const SCROLL_GAP: f32 = 12.0;
const FRAME_GAP: f32 = 3.0;
const FRAME_INSET: f32 = theme::CARD_BORDER_WIDTH + FRAME_GAP;

const SYNC_LABEL: &str = "Sync With \"game\"";
const REMOVE_DAY: &str = "Remove Stamp";
const REMOVE_LABEL: &str = "Remove";

#[derive(Clone, PartialEq, Eq)]
enum Intent {
    Day(usize),
    Reward(usize, usize),
    Sync,
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Typed(Spot, String),
    Repeats(bool),
    AddDay,
    AddReward(usize),
    RemoveDay(usize),
    RemoveReward(usize, usize),
    Sync,
    ConfirmExpired,
    FailureExpired,
}

#[derive(Default)]
pub(super) struct State {
    draft: Option<Draft>,
    frame: popup::State,
    typed: Option<(Spot, String)>,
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

    fn reshape(&mut self, vfs: &Vfs, change: impl FnOnce(&mut Event) -> bool) -> Task<Message> {
        self.typed = None;

        let changed = self.draft.as_mut().and_then(|draft| draft.event.as_mut()).is_some_and(change);

        self.settle(changed, vfs)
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
            Message::Typed(cell, typed) => {
                let changed = numeric(&typed) && self.draft.as_mut().is_some_and(|draft| draft.write(cell, &typed));

                self.typed = Some((cell, typed));

                self.settle(changed, vfs)
            }
            Message::Repeats(on) => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.write(Spot::Head(REPEATS), if on { "1" } else { "0" }));

                self.settle(changed, vfs)
            }
            Message::AddDay => self.reshape(vfs, |event| {
                let icon = event.days.last().map_or_else(|| FRESH_REWARD[1].to_owned(), |day| day.icon.clone());

                event.days.push(Day { icon, rewards: vec![FRESH_REWARD.map(str::to_owned)] });

                true
            }),
            Message::AddReward(day) => self.reshape(vfs, |event| {
                event.days.get_mut(day).is_some_and(|held| {
                    held.rewards.push(FRESH_REWARD.map(str::to_owned));

                    true
                })
            }),
            Message::RemoveDay(day) => {
                if !self.confirm.take(&Intent::Day(day)) {
                    return self.confirm.set(Intent::Day(day), Message::ConfirmExpired);
                }

                self.reshape(vfs, |event| {
                    if day >= event.days.len() {
                        return false;
                    }

                    event.days.remove(day);

                    true
                })
            }
            Message::RemoveReward(day, reward) => {
                if !self.confirm.take(&Intent::Reward(day, reward)) {
                    return self.confirm.set(Intent::Reward(day, reward), Message::ConfirmExpired);
                }

                self.reshape(vfs, |event| {
                    event.days.get_mut(day).filter(|held| reward < held.rewards.len()).is_some_and(|held| {
                        held.rewards.remove(reward);

                        true
                    })
                })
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

    pub(super) fn view(&self, window: Size) -> Option<Element<'_, Message>> {
        let draft = self.draft.as_ref()?;

        Some(self.frame.view(&draft.plan.label, POPUP, window, Message::Popup, move || self.body(draft), None))
    }

    fn number<'a>(&'a self, cell: Spot, current: &'a str) -> Element<'a, Message> {
        let value = match &self.typed {
            Some((held, typed)) if *held == cell => typed.as_str(),
            _ => current.trim(),
        };

        text_input("", value)
            .on_input(move |typed| Message::Typed(cell, typed))
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(Length::Fixed(NUMBER_WIDTH))
            .style(theme::rounded_input)
            .into()
    }

    fn listing<'a>(&'a self, draft: &'a Draft, event: &'a Event) -> Element<'a, Message> {
        let raw = draft.plan.values == EditorMode::Raw;
        let mut cards = Column::new().spacing(CARD_GAP).width(Length::Fill);
        let mut head = Column::new().spacing(ROW_GAP).push(text(EVENT_HEADING).size(HEADING_SIZE));

        for (at, (label, held)) in HEAD_LABELS.iter().zip(&event.head).enumerate() {
            let field: Element<'_, Message> = match (at, raw) {
                (EVENT_ID, _) => text(held.trim()).size(INPUT_SIZE).into(),
                (REPEATS, false) => toggler(held.trim() != "0").on_toggle(Message::Repeats).style(theme::ios_toggle).into(),
                _ => self.number(Spot::Head(at), held),
            };

            head = head.push(row![text(*label).size(LABEL_SIZE).width(Length::Fixed(LABEL_WIDTH)), field].spacing(GAP).align_y(Vertical::Center));
        }

        cards = cards.push(card(head.into()));

        for (day, held) in event.days.iter().enumerate() {
            let mut rows = Column::new().spacing(ROW_GAP).push(text(format!("{DAY_LABEL} {}", day + 1)).size(HEADING_SIZE)).push(
                row![text(ICON_LABEL).size(LABEL_SIZE).width(Length::Fixed(LABEL_WIDTH)), self.number(Spot::Icon(day), &held.icon)]
                    .spacing(GAP)
                    .align_y(Vertical::Center),
            );

            for (reward, cells) in held.rewards.iter().enumerate() {
                let mut line = row![].spacing(GAP).align_y(Vertical::Center);

                for (at, (label, value)) in REWARD_LABELS.iter().zip(cells).enumerate() {
                    line = line.push(text(*label).size(LABEL_SIZE)).push(self.number(Spot::Reward(day, reward, at), value));
                }

                let armed = self.confirm.armed_for(&Intent::Reward(day, reward));
                let remove = button(theme::centered_text(if armed { CONFIRM_SHORT_LABEL } else { REMOVE_LABEL }).size(LABEL_SIZE))
                    .padding(SMALL_PADDING)
                    .style(theme::danger_button)
                    .on_press(Message::RemoveReward(day, reward));

                rows = rows.push(line.push(remove));
            }

            let armed = self.confirm.armed_for(&Intent::Day(day));
            let tools = row![
                button(theme::centered_text(ADD_REWARD).size(LABEL_SIZE)).padding(SMALL_PADDING).style(theme::primary_button).on_press(Message::AddReward(day)),
                button(theme::centered_text(if armed { CONFIRM_SHORT_LABEL } else { REMOVE_DAY }).size(LABEL_SIZE))
                    .padding(SMALL_PADDING)
                    .style(theme::danger_button)
                    .on_press(Message::RemoveDay(day)),
            ]
            .spacing(GAP);

            cards = cards.push(card(rows.push(tools).into()));
        }

        let add = button(theme::centered_text(ADD_DAY).size(LABEL_SIZE)).padding(SMALL_PADDING).style(theme::primary_button).on_press(Message::AddDay);

        cards.push(add).push(text(NOTE).size(NOTE_SIZE).style(text::secondary)).into()
    }

    fn body<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let listing: Element<'_, Message> = match &draft.event {
            Some(event) => self.listing(draft, event),
            None => container(theme::centered_text(MISSING_LABEL).size(LABEL_SIZE).style(text::danger))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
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

        column![framed, sync].spacing(GAP).padding(BODY_PADDING).width(Length::Fill).height(Length::Fill).into()
    }
}

fn card(body: Element<'_, Message>) -> Element<'_, Message> {
    container(body).width(Length::Fill).padding(CARD_PADDING).style(theme::card_container_outlined).into()
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
