use iced::alignment::Vertical;
use iced::widget::{button, column, container, row, scrollable, text, text_input, toggler, Column};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::catfruit::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, CONFIRM_SHORT_LABEL, FAILURE_LABEL};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(440.0, 520.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Catfruit, SIZE);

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
const RAW_WIDTH: f32 = 220.0;
const NUMBER_WIDTH: f32 = 90.0;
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
    Remove(usize),
    Sync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Cell(usize),
    Weight(usize),
    Adding,
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Typed(Field, String),
    Seed(bool),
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
    typed: Option<(Field, String)>,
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
            Message::Typed(field, typed) => {
                let Some(draft) = self.draft.as_mut() else {
                    return Task::none();
                };

                let raw = draft.plan.values == EditorMode::Raw;

                let changed = match field {
                    Field::Cell(at) if raw || matches!(at, GUIDE | GROWTH_TEXT) => draft.write(at, &typed),
                    Field::Cell(at) => numeric(&typed) && draft.write(at, &typed),
                    Field::Weight(at) => {
                        let mut growth = draft.growth();

                        match (typed.parse::<u32>(), growth.get_mut(at)) {
                            (Ok(weight), Some(pair)) => {
                                pair.0 = weight;

                                draft.set_growth(&growth)
                            }
                            _ => false,
                        }
                    }
                    Field::Adding => {
                        if !typed.chars().all(|glyph| glyph.is_ascii_digit()) {
                            return Task::none();
                        }

                        false
                    }
                };

                self.typed = Some((field, typed));

                self.settle(changed, vfs)
            }
            Message::Seed(on) => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.write(SEED, if on { "1" } else { "0" }));

                self.settle(changed, vfs)
            }
            Message::Add => {
                let Some(item) = self.adding() else {
                    return Task::none();
                };

                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| {
                    let mut growth = draft.growth();

                    growth.push((DEFAULT_WEIGHT, item));

                    draft.set_growth(&growth)
                });

                self.settle(changed, vfs)
            }
            Message::Remove(at) => {
                if !self.confirm.take(&Intent::Remove(at)) {
                    return self.confirm.set(Intent::Remove(at), Message::ConfirmExpired);
                }

                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| {
                    let mut growth = draft.growth();

                    if at < growth.len() {
                        growth.remove(at);
                    }

                    draft.set_growth(&growth)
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

    fn adding(&self) -> Option<u32> {
        let draft = self.draft.as_ref()?;

        let id = match &self.typed {
            Some((Field::Adding, typed)) => typed.parse::<u32>().ok()?,
            _ => return None,
        };

        (draft.plan.known(id).is_some() && !draft.growth().iter().any(|(_, item)| *item == id)).then_some(id)
    }

    fn typed_or(&self, field: Field, current: &str) -> String {
        match &self.typed {
            Some((held, typed)) if *held == field => typed.clone(),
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

    fn input<'a>(&'a self, field: Field, current: &str, width: Length) -> Element<'a, Message> {
        text_input("", &self.typed_or(field, current))
            .on_input(move |typed| Message::Typed(field, typed))
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(width)
            .style(theme::rounded_input)
            .into()
    }

    fn line<'a>(label: impl Into<String>, control: Element<'a, Message>) -> Element<'a, Message> {
        row![text(label.into()).size(LABEL_SIZE).width(Length::Fill), control].spacing(GAP).align_y(Vertical::Center).into()
    }

    fn raw<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let mut rows = Column::new().spacing(CARD_GAP).width(Length::Fill);

        for at in 0..draft.cells.len().max(GROWTH) {
            let label = draft.header.get(at).filter(|name| !name.is_empty()).cloned().unwrap_or_else(|| format!("{COLUMN_LABEL} {}", at + 1));

            let control: Element<'_, Message> = match at {
                KEY => text(draft.cell(KEY).to_owned()).size(INPUT_SIZE).width(Length::Fixed(RAW_WIDTH)).into(),
                _ => self.input(Field::Cell(at), draft.cell(at), Length::Fixed(RAW_WIDTH)),
            };

            rows = rows.push(Self::line(label, control));
        }

        rows.into()
    }

    fn resolved<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let plan = &draft.plan;
        let seeded = draft.cell(SEED).trim() != "0" && !draft.cell(SEED).trim().is_empty();
        let number = |at: usize| self.input(Field::Cell(at), draft.cell(at), Length::Fixed(NUMBER_WIDTH));

        let seed = toggler(seeded).on_toggle(Message::Seed).style(theme::ios_toggle);

        let item = card(
            column![
                text(plan.name(plan.key)).size(HEADING_SIZE),
                Self::line(SEED_LABEL, seed.into()),
                Self::line(GROUP_LABEL, number(GROUP)),
                Self::line(SORT_LABEL, number(SORT)),
                Self::line(REQUIRE_LABEL, number(REQUIRE)),
            ]
            .spacing(CARD_GAP)
            .into(),
        );

        let texts = card(
            column![
                text(TEXT_HEADING).size(HEADING_SIZE),
                Self::line(GUIDE_LABEL, self.input(Field::Cell(GUIDE), draft.cell(GUIDE), Length::Fixed(RAW_WIDTH))),
                Self::line(GROWTH_LABEL, self.input(Field::Cell(GROWTH_TEXT), draft.cell(GROWTH_TEXT), Length::Fixed(RAW_WIDTH))),
            ]
            .spacing(CARD_GAP)
            .into(),
        );

        let mut outcomes = Column::new().spacing(UNIT_GAP).width(Length::Fill);
        let growth = draft.growth();

        for (at, (weight, target)) in growth.iter().enumerate() {
            let armed = self.confirm.armed_for(&Intent::Remove(at));

            let remove = button(theme::centered_text(if armed { CONFIRM_SHORT_LABEL } else { REMOVE_LABEL }).size(LABEL_SIZE))
                .padding(SMALL_PADDING)
                .style(theme::danger_button)
                .on_press(Message::Remove(at));

            outcomes = outcomes.push(
                row![
                    text(plan.name(*target)).size(LABEL_SIZE).width(Length::Fill),
                    text(WEIGHT_LABEL).size(NOTE_SIZE),
                    self.input(Field::Weight(at), &weight.to_string(), Length::Fixed(NUMBER_WIDTH)),
                    remove
                ]
                .spacing(GAP)
                .align_y(Vertical::Center),
            );
        }

        if growth.is_empty() {
            outcomes = outcomes.push(text(EMPTY_GROWTH).size(NOTE_SIZE).style(text::secondary));
        }

        let typed = match &self.typed {
            Some((Field::Adding, typed)) => typed.as_str(),
            _ => "",
        };

        let field = text_input(ADD_HINT, typed)
            .on_input(|typed| Message::Typed(Field::Adding, typed))
            .on_submit(Message::Add)
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(Length::Fill)
            .style(theme::rounded_input);

        let add = button(theme::centered_text(ADD_LABEL).size(LABEL_SIZE))
            .padding(SMALL_PADDING)
            .style(theme::primary_button)
            .on_press_maybe(self.adding().map(|_| Message::Add));

        let preview = self.adding().map_or_else(String::new, |id| plan.name(id));

        let grows = card(
            column![
                text(GROWTH_HEADING).size(HEADING_SIZE),
                outcomes,
                row![field, add].spacing(GAP).align_y(Vertical::Center),
                text(preview).size(NOTE_SIZE).style(text::secondary),
                text(GROWTH_NOTE).size(NOTE_SIZE).style(text::secondary),
            ]
            .spacing(CARD_GAP)
            .into(),
        );

        column![item, texts, grows].spacing(CARD_GAP).width(Length::Fill).into()
    }
}

fn card(body: Element<'_, Message>) -> Element<'_, Message> {
    container(body).width(Length::Fill).padding(CARD_PADDING).style(theme::card_container_outlined).into()
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
