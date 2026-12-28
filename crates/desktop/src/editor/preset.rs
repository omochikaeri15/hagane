use iced::alignment::Vertical;
use iced::widget::{button, column, container, pick_list, responsive, row, scrollable, space, text, text_input, toggler, Column, Id};
use iced::{Element, Length, Padding, Size, Task};

use foundry::common::files::formats::json::Value;
use foundry::common::files::preview;
use foundry::domains::settings::EditorMode;
use foundry::Vfs;

pub(crate) use foundry::systems::editor::preset::*;

use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_LABEL, CONFIRM_SHORT_LABEL, FAILURE_LABEL};
use crate::common::row_window::{self, RowWindow};
use crate::widget::{popup, smooth_scroll};

use super::UPGRADE_NAMES;

const SIZE: Size = Size::new(460.0, 560.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Preset, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const CARD_GAP: f32 = 6.0;
const CARD_PADDING: f32 = 8.0;
const UNIT_GAP: f32 = 10.0;
const HEADING_SIZE: f32 = 14.0;
const LABEL_SIZE: f32 = 12.0;
const NOTE_SIZE: f32 = 11.0;
const INPUT_SIZE: f32 = 13.0;
const INPUT_PADDING: f32 = 4.0;
const NUMBER_WIDTH: f32 = 56.0;
const PICK_WIDTH: f32 = 130.0;
const RAW_WIDTH: f32 = 150.0;
const BUTTON_SIZE: f32 = 13.0;
const BUTTON_PADDING: f32 = 8.0;
const SMALL_PADDING: [f32; 2] = [3.0, 8.0];
const SCROLL_GAP: f32 = 12.0;
const FRAME_GAP: f32 = 3.0;
const FRAME_INSET: f32 = theme::CARD_BORDER_WIDTH + FRAME_GAP;
const LINE_ROW: f32 = 30.0;

const SYNC_LABEL: &str = "Sync With \"game\"";
const SEARCH_HINT: &str = "Search Field...";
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
    Remove(u32),
    Sync,
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Searched(String),
    Scrolled(f32),
    Line(usize, String),
    Typed(Spot, String),
    Form(u32, i64),
    Cannon(i64),
    Graded(&'static str, usize),
    Wiped(bool),
    Add,
    Remove(u32),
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
    typed: Option<(Spot, String)>,
    confirm: Slot<Intent>,
    failed: Slot<()>,
}

pub(super) fn kind() -> popup::Kind {
    POPUP.kind()
}

fn list_id() -> Id {
    Id::new("preset-list")
}

impl State {
    pub(super) fn begin(&mut self, plan: Plan, nudge: usize, vfs: &Vfs) {
        self.frame = popup::cascaded(nudge);
        self.query.clear();
        self.offset = 0.0;
        self.typed = None;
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
                        || draft.inputs.get(*index).is_some_and(|input| input.to_lowercase().contains(&needle))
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
            self.typed = None;
            self.draft = Draft::load(plan, vfs);
            self.refilter();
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
            Message::Searched(query) => {
                self.query = query;
                self.offset = 0.0;
                self.refilter();

                iced::widget::operation::scroll_to(list_id(), scrollable::AbsoluteOffset { x: 0.0, y: 0.0 })
            }
            Message::Scrolled(offset) => {
                self.offset = offset;

                Task::none()
            }
            Message::Line(index, typed) => {
                let changed = self.draft.as_mut().is_some_and(|draft| draft.edit(index, &typed));

                self.settle(changed, vfs)
            }
            Message::Typed(spot, typed) => {
                if !digits(&typed) {
                    return Task::none();
                }

                let parsed = typed.parse::<i64>().ok();
                self.typed = Some((spot.clone(), typed));

                if spot == Spot::Adding {
                    return Task::none();
                }

                let Some(draft) = self.draft.as_mut() else {
                    return Task::none();
                };

                let Some(value) = parsed else {
                    return Task::none();
                };

                let (least, most) = draft.bounds(&spot);

                if value < least {
                    return Task::none();
                }

                let value = match most {
                    Some(most) if value > most => {
                        self.typed = None;

                        most
                    }
                    _ => value,
                };

                let changed = draft.set(&spot, value);

                self.settle(changed, vfs)
            }
            Message::Form(id, form) => {
                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.put_unit(id, EVOLUTION, form));

                self.settle(changed, vfs)
            }
            Message::Cannon(cannon) => {
                let changed = self.draft.as_mut().is_some_and(|draft| draft.set_cannon(cannon));

                self.settle(changed, vfs)
            }
            Message::Graded(chapter, grade) => {
                let changed = self.draft.as_mut().is_some_and(|draft| draft.grade(chapter, grade));

                self.settle(changed, vfs)
            }
            Message::Wiped(on) => {
                let changed = self.draft.as_mut().is_some_and(|draft| draft.wipe(on));

                self.settle(changed, vfs)
            }
            Message::Add => {
                let Some(id) = self.adding() else {
                    return Task::none();
                };

                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.add(id));

                self.settle(changed, vfs)
            }
            Message::Remove(id) => {
                if !self.confirm.take(&Intent::Remove(id)) {
                    return self.confirm.set(Intent::Remove(id), Message::ConfirmExpired);
                }

                self.typed = None;

                let changed = self.draft.as_mut().is_some_and(|draft| draft.drop_unit(id));

                self.settle(changed, vfs)
            }
            Message::Sync => {
                if !self.confirm.take(&Intent::Sync) {
                    return self.confirm.set(Intent::Sync, Message::ConfirmExpired);
                }

                self.typed = None;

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

    fn adding(&self) -> Option<u32> {
        let draft = self.draft.as_ref()?;

        let id = match &self.typed {
            Some((Spot::Adding, typed)) => typed.parse::<u32>().ok()?,
            _ => return None,
        };

        let lineup = draft.lineup();

        (lineup.len() < LINEUP_SLOTS && !lineup.contains(&id) && draft.plan.member(id).is_some()).then_some(id)
    }

    fn typed_or(&self, spot: &Spot, current: Option<i64>) -> String {
        match &self.typed {
            Some((held, typed)) if held == spot => typed.clone(),
            _ => current.map_or_else(String::new, |value| value.to_string()),
        }
    }

    pub(super) fn view(&self, window: Size) -> Option<Element<'_, Message>> {
        let draft = self.draft.as_ref()?;

        Some(self.frame.view(&draft.plan.label, POPUP, window, Message::Popup, move || self.body(draft), None))
    }

    fn body<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let content: Element<'_, Message> = match (draft.records.is_empty(), draft.plan.values) {
            (true, _) => framed(notice(UNREADABLE_LABEL)),
            (false, EditorMode::Raw) => self.raw(draft),
            (false, EditorMode::Resolved) => framed(self.resolved(draft)),
        };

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

        column![content, sync]
            .spacing(GAP)
            .padding(BODY_PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn raw<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let search = text_input(SEARCH_HINT, &self.query)
            .on_input(Message::Searched)
            .padding(INPUT_PADDING + 2.0)
            .size(INPUT_SIZE)
            .width(Length::Fill)
            .style(theme::rounded_input);

        let listing: Element<'_, Message> = match self.shown.is_empty() {
            true => notice(EMPTY_LABEL),
            false => responsive(move |size: Size| self.rows(draft, size)).into(),
        };

        column![search, framed(listing)].spacing(GAP).width(Length::Fill).height(Length::Fill).into()
    }

    fn rows<'a>(&'a self, draft: &'a Draft, size: Size) -> Element<'a, Message> {
        let RowWindow { range, pad_before, pad_after } =
            row_window::compute_with(self.shown.len(), size.height, self.offset, LINE_ROW, 0.0);

        let mut list = Column::with_capacity(range.len() + 2).width(Length::Fill);

        if pad_before > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_before)));
        }

        for at in range {
            let Some(&index) = self.shown.get(at) else {
                continue;
            };

            list = list.push(line(draft, index));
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

    fn resolved<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let cards = column![self.lineup(draft), self.upgrades(draft), self.cannons(draft), self.treasures(draft)]
            .spacing(CARD_GAP)
            .width(Length::Fill);

        smooth_scroll(scrollable(container(cards).padding(Padding::default().right(SCROLL_GAP))).width(Length::Fill).height(Length::Fill))
            .into()
    }

    fn numeric<'a>(&'a self, draft: &'a Draft, spot: Spot) -> Element<'a, Message> {
        let shown = self.typed_or(&spot, draft.current(&spot));

        text_input("", &shown)
            .on_input(move |typed| Message::Typed(spot.clone(), typed))
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(Length::Fixed(NUMBER_WIDTH))
            .style(theme::rounded_input)
            .into()
    }

    fn lineup<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let plan = &draft.plan;

        let cannons: Vec<Choice> = (0..)
            .zip(plan.cannons.iter())
            .map(|(raw, label)| Choice { raw, label: label.clone() })
            .collect();

        let current = draft.slot_cannon();
        let chosen = cannons.iter().find(|choice| Some(choice.raw) == current).cloned();

        let cannon = pick_list(cannons, chosen, |picked: Choice| Message::Cannon(picked.raw))
            .text_size(INPUT_SIZE)
            .width(Length::Fixed(PICK_WIDTH))
            .style(theme::combo_box);

        let heading = row![text(LINEUP_HEADING).size(HEADING_SIZE).width(Length::Fill), cannon].align_y(Vertical::Center);

        let mut units = Column::new().spacing(UNIT_GAP).width(Length::Fill);
        let lineup = draft.lineup();

        for id in &lineup {
            units = units.push(self.member(draft, *id));
        }

        let typed = match &self.typed {
            Some((Spot::Adding, typed)) => typed.as_str(),
            _ => "",
        };

        let field = text_input(ADD_HINT, typed)
            .on_input(|typed| Message::Typed(Spot::Adding, typed))
            .on_submit(Message::Add)
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(Length::Fill)
            .style(theme::rounded_input);

        let preview = self.adding().map_or_else(String::new, |id| plan.name(id));

        let add = button(theme::centered_text(ADD_LABEL).size(LABEL_SIZE))
            .padding(SMALL_PADDING)
            .style(theme::primary_button)
            .on_press_maybe(self.adding().map(|_| Message::Add));

        let adder = column![
            row![field, add].spacing(GAP).align_y(Vertical::Center),
            text(preview).size(NOTE_SIZE).style(text::secondary),
        ]
        .spacing(2);

        let mut body = column![heading, units].spacing(CARD_GAP);

        if lineup.len() < LINEUP_SLOTS {
            body = body.push(adder);
        }

        card(body.into())
    }

    fn member<'a>(&'a self, draft: &'a Draft, id: u32) -> Element<'a, Message> {
        let plan = &draft.plan;
        let armed = self.confirm.armed_for(&Intent::Remove(id));

        let remove = button(theme::centered_text(if armed { CONFIRM_SHORT_LABEL } else { REMOVE_LABEL }).size(LABEL_SIZE))
            .padding(SMALL_PADDING)
            .style(theme::danger_button)
            .on_press(Message::Remove(id));

        let named = row![text(plan.name(id)).size(LABEL_SIZE).width(Length::Fill), remove].align_y(Vertical::Center);

        let forms: Vec<Choice> = match plan.member(id) {
            Some(member) => (1..).zip(member.forms.iter()).map(|(raw, label)| Choice { raw, label: label.clone() }).collect(),
            None => (1..).zip(FORMS).map(|(raw, label)| Choice { raw, label: label.to_owned() }).collect(),
        };

        let unit = draft.unit(id);
        let form = unit.and_then(|record| record.field(EVOLUTION)).and_then(|field| number(&field.value));
        let chosen = forms.iter().find(|choice| Some(choice.raw) == form).cloned();

        let pick = pick_list(forms, chosen, move |picked: Choice| Message::Form(id, picked.raw))
            .text_size(INPUT_SIZE)
            .width(Length::Fill)
            .style(theme::combo_box);

        let levels = row![
            pick,
            text(LEVEL_MARK).size(LABEL_SIZE),
            self.numeric(draft, Spot::Level(id)),
            text(PLUS_MARK).size(LABEL_SIZE),
            self.numeric(draft, Spot::Plus(id)),
        ]
        .spacing(GAP)
        .align_y(Vertical::Center);

        let mut held = column![named, levels].spacing(4);

        if unit.is_none() {
            held = held.push(text(MISSING_LABEL).size(NOTE_SIZE).style(text::danger));
        }

        held.into()
    }

    fn upgrades<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let mut rows = column![text(UPGRADES_HEADING).size(HEADING_SIZE)].spacing(CARD_GAP);

        for (kind, key) in draft.keyed(&ABILITY) {
            let label = usize::try_from(kind).ok().and_then(|at| UPGRADE_NAMES.get(at)).map_or_else(|| key.clone(), |name| (*name).to_owned());

            rows = rows.push(
                row![
                    text(label).size(LABEL_SIZE).width(Length::Fill),
                    text(LEVEL_MARK).size(LABEL_SIZE),
                    self.numeric(draft, Spot::Upgrade(key.clone())),
                    text(PLUS_MARK).size(LABEL_SIZE),
                    self.numeric(draft, Spot::Boost(key)),
                ]
                .spacing(GAP)
                .align_y(Vertical::Center),
            );
        }

        card(rows.into())
    }

    fn cannons<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let mut rows = column![text(CANNONS_HEADING).size(HEADING_SIZE)].spacing(CARD_GAP);

        for (part, key) in draft.keyed(&CANNON) {
            rows = rows.push(
                row![
                    text(draft.plan.cannon(part)).size(LABEL_SIZE).width(Length::Fill),
                    text(LEVEL_MARK).size(LABEL_SIZE),
                    self.numeric(draft, Spot::Cannon(key)),
                ]
                .spacing(GAP)
                .align_y(Vertical::Center),
            );
        }

        card(rows.into())
    }

    fn treasures<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let wiped = draft.wiped();

        let wipe = toggler(wiped).label(WIPE_LABEL).text_size(LABEL_SIZE).on_toggle(Message::Wiped).style(theme::ios_toggle);

        let mut rows = column![text(TREASURES_HEADING).size(HEADING_SIZE), wipe].spacing(CARD_GAP);

        for (chapter, label) in CHAPTERS {
            let grades: Vec<Choice> = (0..).zip(GRADES).map(|(raw, label)| Choice { raw, label: label.to_owned() }).collect();
            let current = draft.grade_of(chapter);
            let chosen = current.and_then(|grade| grades.get(grade)).cloned();
            let hint = if wiped { GRADES[0] } else { SAVED_LABEL };

            let pick = pick_list(grades, chosen, move |picked: Choice| Message::Graded(chapter, usize::try_from(picked.raw).unwrap_or(0)))
                .placeholder(hint)
                .text_size(INPUT_SIZE)
                .width(Length::Fixed(PICK_WIDTH))
                .style(theme::combo_box);

            rows = rows.push(row![text(label).size(LABEL_SIZE).width(Length::Fill), pick].spacing(GAP).align_y(Vertical::Center));
        }

        card(rows.into())
    }
}

fn line(draft: &Draft, index: usize) -> Element<'_, Message> {
    let label = draft.labels.get(index).map_or("", String::as_str);
    let input = draft.inputs.get(index).map_or("", String::as_str);

    let editable = draft
        .lines
        .get(index)
        .and_then(|(at, slot)| draft.records.get(*at)?.fields.get(*slot))
        .is_some_and(|field| !matches!(field.value, Value::Other));

    let control: Element<'_, Message> = match editable {
        true => text_input("", input)
            .on_input(move |typed| Message::Line(index, typed))
            .padding(INPUT_PADDING)
            .size(INPUT_SIZE)
            .width(Length::Fixed(RAW_WIDTH))
            .style(theme::rounded_input)
            .into(),
        false => text(input).size(INPUT_SIZE).width(Length::Fixed(RAW_WIDTH)).into(),
    };

    let body = row![text(label).size(LABEL_SIZE).width(Length::Fill), control].spacing(GAP).align_y(Vertical::Center);

    container(body).height(Length::Fixed(LINE_ROW)).align_y(Vertical::Center).into()
}

fn card(body: Element<'_, Message>) -> Element<'_, Message> {
    container(body).width(Length::Fill).padding(CARD_PADDING).style(theme::card_container_outlined).into()
}

fn framed(body: Element<'_, Message>) -> Element<'_, Message> {
    container(body).width(Length::Fill).height(Length::Fill).padding(FRAME_INSET).style(theme::card_container_outlined).into()
}

fn notice(label: &str) -> Element<'_, Message> {
    container(theme::centered_text(label).size(LABEL_SIZE).style(text::danger))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
}

fn drifted(draft: &Draft) -> bool {
    preview::stamp(&draft.read_from) != Some(draft.stamp)
}
