use iced::alignment::Vertical;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Column, Row};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::dungeon::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, CONFIRM_SHORT_LABEL, FAILURE_LABEL};
use crate::widget::{popup, smooth_scroll};

const SIZE: Size = Size::new(460.0, 560.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Dungeon, SIZE);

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
const PIECE_WIDTH: f32 = 40.0;
const BUTTON_SIZE: f32 = 13.0;
const BUTTON_PADDING: f32 = 8.0;
const SMALL_PADDING: [f32; 2] = [3.0, 8.0];
const SCROLL_GAP: f32 = 12.0;
const FRAME_GAP: f32 = 3.0;
const FRAME_INSET: f32 = theme::CARD_BORDER_WIDTH + FRAME_GAP;

const SYNC_LABEL: &str = "Sync With \"game\"";

#[derive(Clone, PartialEq, Eq)]
enum Intent {
    Remove(usize),
    Sync,
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Typed(usize, usize, String),
    Add(usize),
    Remove(usize),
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
            Message::Typed(line, at, typed) => {
                let changed = numeric(&typed) && self.draft.as_mut().is_some_and(|draft| draft.fits(line, at, &typed) && draft.write(line, at, &typed));

                self.typed = Some((line, at, typed));

                self.settle(changed, vfs)
            }
            Message::Add(line) => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.add(line));

                self.settle(changed, vfs)
            }
            Message::Remove(line) => {
                if !self.confirm.take(&Intent::Remove(line)) {
                    return self.confirm.set(Intent::Remove(line), Message::ConfirmExpired);
                }

                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.remove(line));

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
            .on_press(Message::Sync);

        column![framed, sync]
            .spacing(GAP)
            .padding(BODY_PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn number<'a>(&'a self, draft: &'a Draft, line: usize, at: usize, width: f32) -> Element<'a, Message> {
        text_input("", &self.typed_or(line, at, cell(draft.line(line), at)))
            .on_input(move |typed| Message::Typed(line, at, typed))
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(Length::Fixed(width))
            .style(theme::rounded_input)
            .into()
    }

    fn resize<'a>(&'a self, draft: &'a Draft, line: usize, add: &'a str) -> Element<'a, Message> {
        let armed = self.confirm.armed_for(&Intent::Remove(line));

        let grow = button(theme::centered_text(add).size(LABEL_SIZE))
            .padding(SMALL_PADDING)
            .style(theme::primary_button)
            .on_press(Message::Add(line));

        let shrink = button(theme::centered_text(if armed { CONFIRM_SHORT_LABEL } else { REMOVE_LABEL }).size(LABEL_SIZE))
            .padding(SMALL_PADDING)
            .style(theme::danger_button)
            .on_press_maybe(draft.removable(line).then_some(Message::Remove(line)));

        row![grow, shrink].spacing(GAP).align_y(Vertical::Center).into()
    }

    fn strip<'a>(&'a self, draft: &'a Draft, line: usize) -> Element<'a, Message> {
        let mut cells = Row::new().spacing(UNIT_GAP);

        for at in 0..width(draft.line(line)) {
            cells = cells.push(self.number(draft, line, at, PIECE_WIDTH));
        }

        cells.wrap().vertical_spacing(UNIT_GAP).into()
    }

    fn listing<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let raw = draft.plan.values == EditorMode::Raw;
        let mut cards = Column::new().spacing(CARD_GAP).width(Length::Fill);

        let (kinds_heading, template_heading, add_kind, add_piece) = match raw {
            true => (RAW_FIRST_HEADING, RAW_SECOND_HEADING, RAW_ADD_LABEL, RAW_ADD_LABEL),
            false => (KINDS_HEADING, TEMPLATE_HEADING, ADD_KIND_LABEL, ADD_PIECE_LABEL),
        };

        let kinds: Element<'_, Message> = match raw {
            true => self.strip(draft, KINDS_LINE),
            false => {
                let mut rows = Column::new().spacing(UNIT_GAP).width(Length::Fill);

                for at in 0..draft.kinds() {
                    rows = rows.push(
                        row![text(format!("{KIND_LABEL} {at}")).size(LABEL_SIZE).width(Length::Fill), self.number(draft, KINDS_LINE, at, NUMBER_WIDTH)]
                            .spacing(GAP)
                            .align_y(Vertical::Center),
                    );
                }

                rows.push(text(KINDS_NOTE).size(NOTE_SIZE).style(text::secondary)).into()
            }
        };

        cards = cards.push(card(column![text(kinds_heading).size(HEADING_SIZE), kinds, self.resize(draft, KINDS_LINE, add_kind)].spacing(CARD_GAP).into()));

        if draft.lines.len() > TEMPLATE_LINE {
            let mut template = column![text(template_heading).size(HEADING_SIZE), self.strip(draft, TEMPLATE_LINE), self.resize(draft, TEMPLATE_LINE, add_piece)].spacing(CARD_GAP);

            if !raw {
                template = template.push(text(TEMPLATE_NOTE).size(NOTE_SIZE).style(text::secondary));
            }

            cards = cards.push(card(template.into()));
        }

        for map in &draft.maps {
            let (heading, id_label) = match raw {
                true => (RAW_ID_LABEL.to_owned(), RAW_ID_LABEL),
                false => (format!("{MAP_HEADING} {}", cell(draft.line(map.head), 0)), ID_LABEL),
            };

            let mut body = column![
                text(heading).size(HEADING_SIZE),
                row![text(id_label).size(LABEL_SIZE).width(Length::Fill), self.number(draft, map.head, 0, NUMBER_WIDTH)].spacing(GAP).align_y(Vertical::Center)
            ]
            .spacing(CARD_GAP);

            for (index, stack) in map.stacks.iter().enumerate() {
                let title = match raw {
                    true => format!("{RAW_ENTRY_LABEL} {}", index + 1),
                    false => format!("{SECTION_LABEL} {}: {} {STAGES_LABEL}", letter(index), draft.stages(stack)),
                };

                let mut values = Column::new().spacing(UNIT_GAP).width(Length::Fill);

                for (at, label) in SCATTER_LABELS.iter().enumerate() {
                    let label = match raw {
                        true => format!("{RAW_VALUE_LABEL} {}", at + 1),
                        false => (*label).to_owned(),
                    };

                    values = values.push(
                        row![text(label).size(LABEL_SIZE).width(Length::Fill), self.number(draft, stack.scatter, at, NUMBER_WIDTH)]
                            .spacing(GAP)
                            .align_y(Vertical::Center),
                    );
                }

                body = body.push(card(
                    column![text(title).size(LABEL_SIZE), self.strip(draft, stack.pieces), self.resize(draft, stack.pieces, add_piece), values]
                        .spacing(CARD_GAP)
                        .into(),
                ));
            }

            cards = cards.push(card(body.into()));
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
