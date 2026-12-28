use iced::alignment::Vertical;
use iced::widget::{button, column, container, pick_list, row, scrollable, text, text_input, toggler, Column};
use iced::{Element, Length, Padding, Size, Task};

use codex::chapter::treasure::TreasureEffect;
use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::treasure::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, FAILURE_LABEL};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(420.0, 500.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Treasure, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const CARD_GAP: f32 = 6.0;
const CARD_PADDING: f32 = 8.0;
const LABEL_SIZE: f32 = 12.0;
const NOTE_SIZE: f32 = 11.0;
const INPUT_SIZE: f32 = 13.0;
const INPUT_PADDING: f32 = 4.0;
const INPUT_WIDTH: f32 = 170.0;
const BUTTON_SIZE: f32 = 13.0;
const BUTTON_PADDING: f32 = 8.0;
const SCROLL_GAP: f32 = 12.0;
const FRAME_GAP: f32 = 3.0;
const FRAME_INSET: f32 = theme::CARD_BORDER_WIDTH + FRAME_GAP;

const SYNC_LABEL: &str = "Sync With \"game\"";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Count,
    Stages,
    Image,
    Value,
    Raw(usize),
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Typed(Field, String),
    Effect(i32),
    Chapter(bool),
    Sync,
    ConfirmExpired,
    FailureExpired,
}

#[derive(Default)]
pub(super) struct State {
    draft: Option<Draft>,
    frame: popup::State,
    typed: Option<(Field, String)>,
    confirm: Slot<()>,
    failed: Slot<()>,
}

pub(super) fn kind() -> popup::Kind {
    POPUP.kind()
}

fn digits(typed: &str) -> bool {
    let body = typed.strip_prefix('-').unwrap_or(typed);

    body.chars().all(|glyph| glyph.is_ascii_digit())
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

                let number = |typed: &str| (!typed.is_empty() && digits(typed)).then(|| typed.parse::<i64>().ok()).flatten();

                let changed = match field {
                    Field::Count => number(&typed).is_some_and(|value| draft.write(COUNT_BLOCK, 0, value.max(0).to_string())),
                    Field::Image => number(&typed).is_some_and(|value| draft.write(IMAGE_BLOCK, 0, value.to_string())),
                    Field::Value => number(&typed).is_some_and(|value| draft.write(EFFECT_BLOCK, VALUE_CELL, value.to_string())),
                    Field::Stages => {
                        let parsed: Option<Vec<i64>> = typed
                            .split(DELIMITER)
                            .map(str::trim)
                            .filter(|cell| !cell.is_empty())
                            .map(|cell| cell.parse::<i64>().ok().filter(|stage| *stage >= 0))
                            .collect();

                        parsed.is_some_and(|stages| draft.write_stages(&stages))
                    }
                    Field::Raw(block) => draft.write_raw(block, &typed),
                };

                self.typed = Some((field, typed));

                self.settle(changed, vfs)
            }
            Message::Effect(raw) => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.write(EFFECT_BLOCK, EFFECT_CELL, raw.to_string()));

                self.settle(changed, vfs)
            }
            Message::Chapter(only) => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.write(EFFECT_BLOCK, CHAPTER_CELL, i32::from(only).to_string()));

                self.settle(changed, vfs)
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

    fn typed_or(&self, field: Field, current: String) -> String {
        match &self.typed {
            Some((held, typed)) if *held == field => typed.clone(),
            _ => current,
        }
    }

    pub(super) fn view(&self, window: Size) -> Option<Element<'_, Message>> {
        let draft = self.draft.as_ref()?;

        Some(self.frame.view(&draft.plan.label, POPUP, window, Message::Popup, move || self.body(draft), None))
    }

    fn body<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let listing: Element<'_, Message> = match (draft.present, draft.plan.values) {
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

    fn input<'a>(&'a self, field: Field, current: String, width: Length) -> Element<'a, Message> {
        text_input("", &self.typed_or(field, current))
            .on_input(move |typed| Message::Typed(field, typed))
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(width)
            .style(theme::rounded_input)
            .into()
    }

    fn line<'a>(&'a self, label: &'a str, control: Element<'a, Message>) -> Element<'a, Message> {
        row![text(label).size(LABEL_SIZE).width(Length::Fill), control].spacing(GAP).align_y(Vertical::Center).into()
    }

    fn raw<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let mut rows = Column::new().spacing(CARD_GAP).width(Length::Fill);

        for (block, label) in RAW_LABELS.iter().enumerate() {
            let current = draft.rows[block].cells.iter().map(|cell| cell.trim()).collect::<Vec<_>>().join(LIST_JOINT);

            rows = rows.push(self.line(label, self.input(Field::Raw(block), current, Length::Fixed(INPUT_WIDTH))));
        }

        rows.into()
    }

    fn resolved<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let plan = &draft.plan;
        let stages = draft.stages();
        let listed: Vec<String> = stages.iter().map(i64::to_string).collect();
        let named: Vec<&str> = stages.iter().filter_map(|stage| plan.item(*stage)).collect();

        let options: Vec<Choice> = EFFECTS.iter().map(|(raw, label)| Choice { raw: *raw, label }).collect();
        let current = i32::try_from(draft.rows[EFFECT_BLOCK].number(EFFECT_CELL)).unwrap_or(i32::MIN);
        let chosen = options.iter().find(|choice| choice.raw == current).cloned();
        let placeholder = effect_name(TreasureEffect::from(current)).map_or_else(|| current.to_string(), str::to_owned);

        let effect = pick_list(options, chosen, |picked: Choice| Message::Effect(picked.raw))
            .placeholder(placeholder)
            .text_size(INPUT_SIZE)
            .width(Length::Fixed(INPUT_WIDTH))
            .style(theme::combo_box);

        let only = draft.rows[EFFECT_BLOCK].number(CHAPTER_CELL) != 0;

        let chapter = toggler(only).label(CHAPTER_LABEL).text_size(LABEL_SIZE).on_toggle(Message::Chapter).style(theme::ios_toggle);

        let note = draft.rows[EFFECT_BLOCK].note();

        let set = card(
            column![
                self.line(COUNT_LABEL, self.input(Field::Count, draft.rows[COUNT_BLOCK].number(0).to_string(), Length::Fixed(INPUT_WIDTH))),
                column![
                    text(STAGES_LABEL).size(LABEL_SIZE),
                    self.input(Field::Stages, listed.join(LIST_JOINT), Length::Fill),
                    text(named.join(LIST_JOINT)).size(NOTE_SIZE).style(text::secondary),
                ]
                .spacing(2),
                self.line(IMAGE_LABEL, self.input(Field::Image, draft.rows[IMAGE_BLOCK].number(0).to_string(), Length::Fixed(INPUT_WIDTH))),
            ]
            .spacing(CARD_GAP)
            .into(),
        );

        let bonus = card(
            column![
                self.line(EFFECT_LABEL, effect.into()),
                self.line(VALUE_LABEL, self.input(Field::Value, draft.rows[EFFECT_BLOCK].number(VALUE_CELL).to_string(), Length::Fixed(INPUT_WIDTH))),
                chapter,
                text(if note.is_empty() { NOTE_LABEL.to_owned() } else { format!("{NOTE_LABEL}: {note}") }).size(NOTE_SIZE).style(text::secondary),
            ]
            .spacing(CARD_GAP)
            .into(),
        );

        column![set, bonus].spacing(CARD_GAP).width(Length::Fill).into()
    }
}

fn card(body: Element<'_, Message>) -> Element<'_, Message> {
    container(body).width(Length::Fill).padding(CARD_PADDING).style(theme::card_container_outlined).into()
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
