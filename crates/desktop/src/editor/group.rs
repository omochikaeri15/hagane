use iced::alignment::Vertical;
use iced::widget::{button, column, container, pick_list, row, scrollable, text, text_input, Column};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::group::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, CONFIRM_SHORT_LABEL, FAILURE_LABEL};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(420.0, 480.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Group, SIZE);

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
const RAW_WIDTH: f32 = 200.0;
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
    label: &'static str,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.label)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Intent {
    Remove(usize),
    Sync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Text,
    Kind,
    Units,
    Adding,
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Typed(Field, String),
    Kind(i64),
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

                let changed = match field {
                    Field::Text => draft.write(TEXT, &typed),
                    Field::Kind => {
                        let body = typed.strip_prefix('-').unwrap_or(&typed);

                        match !body.is_empty() && body.chars().all(|glyph| glyph.is_ascii_digit()) {
                            true => draft.write(KIND, &typed),
                            false => false,
                        }
                    }
                    Field::Units => draft.set_listed(&typed),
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
            Message::Kind(raw) => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.write(KIND, &raw.to_string()));

                self.settle(changed, vfs)
            }
            Message::Add => {
                let Some(id) = self.adding() else {
                    return Task::none();
                };

                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| {
                    let mut units = draft.units();

                    units.push(id);

                    draft.set_units(&units)
                });

                self.settle(changed, vfs)
            }
            Message::Remove(at) => {
                if !self.confirm.take(&Intent::Remove(at)) {
                    return self.confirm.set(Intent::Remove(at), Message::ConfirmExpired);
                }

                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| {
                    let mut units = draft.units();

                    if at < units.len() {
                        units.remove(at);
                    }

                    draft.set_units(&units)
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

        (!draft.units().contains(&id) && draft.plan.known(id).is_some()).then_some(id)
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

    fn heading(draft: &Draft, column: usize) -> String {
        draft.header.get(column).filter(|name| !name.is_empty()).cloned().unwrap_or_else(|| format!("{COLUMN_LABEL} {}", column + 1))
    }

    fn raw<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let input = |field: Field, current: String| {
            text_input("", &self.typed_or(field, current))
                .on_input(move |typed| Message::Typed(field, typed))
                .padding(INPUT_PADDING)
                .size(INPUT_SIZE)
                .width(Length::Fixed(RAW_WIDTH))
                .style(theme::rounded_input)
        };

        let line = |label: String, control: Element<'a, Message>| -> Element<'a, Message> {
            row![text(label).size(LABEL_SIZE).width(Length::Fill), control].spacing(GAP).align_y(Vertical::Center).into()
        };

        let listed: Vec<String> = draft.units().iter().map(u32::to_string).collect();

        column![
            line(Self::heading(draft, KEY), text(draft.cell(KEY).to_owned()).size(INPUT_SIZE).width(Length::Fixed(RAW_WIDTH)).into()),
            line(Self::heading(draft, TEXT), input(Field::Text, draft.cell(TEXT).to_owned()).into()),
            line(Self::heading(draft, KIND), input(Field::Kind, draft.cell(KIND).to_owned()).into()),
            line(Self::heading(draft, UNITS), input(Field::Units, listed.join(LIST_JOINT)).into()),
        ]
        .spacing(CARD_GAP)
        .into()
    }

    fn resolved<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let plan = &draft.plan;
        let options: Vec<Choice> = KINDS.iter().map(|(raw, label)| Choice { raw: *raw, label }).collect();
        let current = draft.kind();
        let chosen = options.iter().find(|choice| Some(choice.raw) == current).cloned();

        let kind = pick_list(options, chosen, |picked: Choice| Message::Kind(picked.raw))
            .placeholder(UNKNOWN_KIND)
            .text_size(INPUT_SIZE)
            .width(Length::Fill)
            .style(theme::combo_box);

        let key = draft.cell(TEXT).to_owned();

        let key_input = text_input("", &self.typed_or(Field::Text, key.clone()))
            .on_input(|typed| Message::Typed(Field::Text, typed))
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(Length::Fill)
            .style(theme::rounded_input);

        let described = plan.described.as_ref().filter(|(held, _)| *held == key).map_or_else(String::new, |(_, words)| words.clone());

        let settings = card(
            column![
                column![text(KIND_LABEL).size(LABEL_SIZE), kind].spacing(2),
                column![text(TEXT_LABEL).size(LABEL_SIZE), key_input, text(described).size(NOTE_SIZE).style(text::secondary)].spacing(2),
            ]
            .spacing(CARD_GAP)
            .into(),
        );

        let mut units = Column::new().spacing(UNIT_GAP).width(Length::Fill);
        let held = draft.units();

        for (at, id) in held.iter().enumerate() {
            let armed = self.confirm.armed_for(&Intent::Remove(at));

            let remove = button(theme::centered_text(if armed { CONFIRM_SHORT_LABEL } else { REMOVE_LABEL }).size(LABEL_SIZE))
                .padding(SMALL_PADDING)
                .style(theme::danger_button)
                .on_press(Message::Remove(at));

            units = units.push(row![text(plan.name(*id)).size(LABEL_SIZE).width(Length::Fill), remove].spacing(GAP).align_y(Vertical::Center));
        }

        if held.is_empty() {
            units = units.push(text(EMPTY_UNITS).size(NOTE_SIZE).style(text::secondary));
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

        let members = card(
            column![
                text(UNITS_HEADING).size(HEADING_SIZE),
                units,
                row![field, add].spacing(GAP).align_y(Vertical::Center),
                text(preview).size(NOTE_SIZE).style(text::secondary),
            ]
            .spacing(CARD_GAP)
            .into(),
        );

        column![settings, members].spacing(CARD_GAP).width(Length::Fill).into()
    }
}

fn card(body: Element<'_, Message>) -> Element<'_, Message> {
    container(body).width(Length::Fill).padding(CARD_PADDING).style(theme::card_container_outlined).into()
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
