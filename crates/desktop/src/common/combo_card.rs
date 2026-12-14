use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use iced::alignment::Vertical;
use iced::widget::image::Handle;
use iced::widget::{button, container, image as iced_image, row, stack, text, tooltip, Space};
use iced::{Element, Length, Padding, Theme};

use foundry::domains::cat::combo::{CatCombo, ComboMember};
use foundry::Source;

use crate::app::theme;
use crate::common::item_icon;
use crate::widget::fit_column;

pub(crate) const CARD_GAP: f32 = 8.0;
pub(crate) const MIN_WIDTH: f32 = SLOTS_WIDTH + BODY_GAP + TEXT_ROOM + CARD_PADDING.left + CARD_PADDING.right;

const UNI_SIZE: f32 = 68.0;
const NAME_SIZE: f32 = 18.0;
const DESCRIPTION_SIZE: f32 = 14.0;
const CHARAGROUP_SIZE: f32 = 11.0;
const BLOCK_GAP: f32 = 4.0;
const CARD_PADDING: Padding = Padding { top: 4.0, right: 12.0, bottom: 4.0, left: 12.0 };
const BODY_GAP: f32 = 16.0;
const SLOT_SPACING: f32 = 4.0;
const SLOT_LABEL_SIZE: f32 = 10.0;
const TEXT_FLOOR: f32 = 8.0;
const SLOTS: f32 = 5.0;
const SLOTS_WIDTH: f32 = UNI_SIZE * SLOTS + SLOT_SPACING * (SLOTS - 1.0);
const TEXT_ROOM: f32 = 164.0;

#[derive(Default)]
pub(crate) struct Cache {
    held: RefCell<HashMap<PathBuf, Option<Handle>>>,
}

impl Cache {
    pub(crate) fn clear(&self) {
        self.held.borrow_mut().clear();
    }

    fn icon(&self, source: &Source) -> Option<Handle> {
        if let Some(cached) = self.held.borrow().get(&source.path) {
            return cached.clone();
        }

        let handle = item_icon::load_boxed(source, UNI_SIZE as u32);
        self.held.borrow_mut().insert(source.path.clone(), handle.clone());
        handle
    }
}

pub(crate) fn card<'a, Message: Clone + 'a>(
    combo: &CatCombo,
    cache: &Cache,
    jump: impl Fn(u32, usize) -> Option<Message>,
) -> Element<'a, Message> {
    let mut lines = vec![(combo.name.clone(), NAME_SIZE)];

    if !combo.effect.trim().is_empty() {
        lines.push((combo.effect.clone(), DESCRIPTION_SIZE));
    }

    if let Some(restriction) = &combo.restriction {
        lines.push((restriction.clone(), CHARAGROUP_SIZE));
    }

    let block = fit_column(lines, BLOCK_GAP, TEXT_FLOOR);

    let mut slots = row![].spacing(SLOT_SPACING);

    for member in &combo.members {
        slots = slots.push(slot(member, cache, &jump));
    }

    container(
        row![
            container(block).width(Length::Fill).center_x(Length::Fill),
            slots,
        ]
            .spacing(BODY_GAP)
            .align_y(Vertical::Center),
    )
        .padding(CARD_PADDING)
        .width(Length::Fill)
        .style(theme::card_container_outlined)
        .into()
}

fn slot<'a, Message: Clone + 'a>(
    member: &ComboMember,
    cache: &Cache,
    jump: &impl Fn(u32, usize) -> Option<Message>,
) -> Element<'a, Message> {
    let icon: Element<'a, Message> = member
        .icon
        .as_ref()
        .and_then(|source| cache.icon(source))
        .map_or_else(
            || container(Space::new())
                .width(Length::Fixed(UNI_SIZE))
                .height(Length::Fixed(UNI_SIZE))
                .style(theme::placeholder_box)
                .into(),
            |handle| iced_image(handle)
                .width(Length::Fixed(UNI_SIZE))
                .height(Length::Fixed(UNI_SIZE))
                .into(),
        );

    let label = member.label();

    let face: Element<'a, Message> = match &label {
        Some(text_id) => stack![
            icon,
            container(
                container(text(text_id.clone()).size(SLOT_LABEL_SIZE))
                    .padding(Padding { top: 1.0, right: 3.0, bottom: 1.0, left: 3.0 })
                    .style(theme::dark_badge)
            )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        ]
            .width(Length::Fixed(UNI_SIZE))
            .height(Length::Fixed(UNI_SIZE))
            .into(),
        None => icon,
    };

    let face: Element<'a, Message> = match member.id.and_then(|id| jump(id, member.form)) {
        Some(message) => button(face).padding(0).style(bare_button).on_press(message).into(),
        None => face,
    };

    let Some(hint) = member.name.clone().or(label) else {
        return face;
    };

    tooltip(
        face,
        container(text(hint)).padding(6).style(container::bordered_box),
        tooltip::Position::Top,
    )
        .into()
}

fn bare_button(_theme: &Theme, _status: button::Status) -> button::Style {
    button::Style::default()
}
