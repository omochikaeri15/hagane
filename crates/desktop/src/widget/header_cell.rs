use std::iter::successors;

use iced::alignment::{Horizontal, Vertical};
use iced::border::Radius;
use iced::font::Weight;
use iced::widget::text_input::TextInput;
use iced::widget::{column, container, row, text, text_input, Space};
use iced::{Background, Border, Color, Element, Font, Length, Theme};

use foundry::common::layout;

use crate::app::theme;

use super::fit_text::span;
use super::hint::hover_hint;

const TITLE_LIFT: f32 = 4.0;
const INPUT_PADDING: [u16; 2] = [4, 6];
const INPUT_TEXT_SIZE: f32 = 12.0;
const ID_DROP: f32 = 6.0;
const ID_REST: f32 = 2.2;
const ROW_HEIGHT: f32 = layout::BADGE_HEIGHT;
const ROW_GAP: f32 = 6.0;
const BADGE_TEXT_SIZE: f32 = layout::BADGE_TEXT_SIZE;
const BADGE_PAD: [f32; 2] = [0.0, layout::BADGE_PAD];
const BADGE_EDGE: f32 = layout::BADGE_EDGE;
const BADGE_SHADE: f32 = layout::BADGE_SHADE;
const BADGE_FLOOR: f32 = 8.0;
const BADGE_STEP: f32 = 0.5;
const BADGE_INSET: f32 = 4.0;
const BADGE_CUT: &str = "...";
const BOLD: Font = Font { weight: Weight::Bold, ..Font::DEFAULT };
const FORM_RUN: f32 = 4.0;

pub(crate) const TAB_WIDTH: f32 = 65.0;
pub(crate) const TAB_GAP: f32 = 4.0;
pub(crate) const IDENTITY_LEAD: f32 = TAB_WIDTH * FORM_RUN + TAB_GAP * (FORM_RUN - 1.0) - (layout::ICON_WIDTH + layout::NAME_GAP + layout::NAME_WIDTH) - layout::HEADER_GAP;

pub(crate) struct Tag {
    shown: String,
    size: f32,
    whole: Option<String>,
}

impl Tag {
    pub(crate) fn fitted(label: &str, value: String) -> Self {
        let room = Self::room(label);
        let fits = |shown: &str, size: f32| span(shown, size, BOLD) <= room;
        let sized = successors(Some(BADGE_TEXT_SIZE), |size| Some(size - BADGE_STEP)).take_while(|size| *size >= BADGE_FLOOR).find(|size| fits(&value, *size));

        if let Some(size) = sized {
            return Self { shown: value, size, whole: None };
        }

        let cut = |kept: usize| value.chars().take(kept).chain(BADGE_CUT.chars()).collect::<String>();
        let shown = (1..value.chars().count()).rev().map(cut).find(|shown| fits(shown, BADGE_FLOOR)).unwrap_or_else(|| BADGE_CUT.to_owned());

        Self { shown, size: BADGE_FLOOR, whole: Some(value) }
    }

    fn room(label: &str) -> f32 {
        layout::ORB_ROOM - BADGE_EDGE * 2.0 - span(label, BADGE_TEXT_SIZE, BOLD) - BADGE_PAD[1] * 2.0 - BADGE_INSET * 2.0
    }
}

pub(crate) fn header_cell<'a, M: 'a>(title: &'a str, body: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let block = column![theme::bold_text(title).size(layout::ORB_TITLE_SIZE), body.into()].spacing(layout::ORB_GAP).align_x(Horizontal::Center);
    let cell = column![block, Space::new().height(Length::Fixed(TITLE_LIFT))].align_x(Horizontal::Center);

    container(cell).width(Length::Fixed(layout::ORB_ROOM)).align_x(Horizontal::Center).into()
}

pub(crate) fn cell_body<'a, M: 'a>(upper: impl Into<Element<'a, M>>, lower: Option<Element<'a, M>>) -> Element<'a, M> {
    let seat = |held: Element<'a, M>| container(held).height(Length::Fixed(ROW_HEIGHT)).align_y(Vertical::Center);
    let (rows, rest) = match lower {
        Some(lower) => (column![seat(upper.into()), seat(lower)].spacing(ROW_GAP), Vertical::Bottom),
        None => (column![seat(upper.into())], Vertical::Center),
    };

    container(rows).width(Length::Fixed(layout::ORB_ROOM)).height(Length::Fixed(layout::ORB_TILE)).align_y(rest).into()
}

pub(crate) fn split_badge<'a, M: 'a>(label: &'a str, value: String) -> Element<'a, M> {
    badge(label, value, BADGE_TEXT_SIZE)
}

pub(crate) fn fitted_badge<'a, M: 'a>(label: &'a str, tag: &'a Tag) -> Element<'a, M> {
    hover_hint(badge(label, tag.shown.clone(), tag.size), tag.whole.as_deref().unwrap_or_default())
}

fn badge<'a, M: 'a>(label: &'a str, value: String, size: f32) -> Element<'a, M> {
    let inner = layout::RADIUS_SM - BADGE_EDGE;
    let name = container(theme::bold_text(label).size(BADGE_TEXT_SIZE))
        .padding(BADGE_PAD)
        .center_y(Length::Fill)
        .style(move |theme: &Theme| {
            let base = theme.extended_palette().background.base.color;

            container::Style {
                background: Some(Background::Color(Color { r: base.r * BADGE_SHADE, g: base.g * BADGE_SHADE, b: base.b * BADGE_SHADE, a: 1.0 })),
                border: Border { radius: Radius { top_left: inner, bottom_left: inner, top_right: 0.0, bottom_right: 0.0 }, ..Border::default() },
                ..container::Style::default()
            }
        });
    let worth = container(theme::bold_text(value).size(size)).center(Length::Fill).style(move |theme: &Theme| container::Style {
        background: Some(Background::Color(theme.extended_palette().background.strong.color)),
        border: Border { radius: Radius { top_left: 0.0, bottom_left: 0.0, top_right: inner, bottom_right: inner }, ..Border::default() },
        ..container::Style::default()
    });

    container(row![name, worth])
        .width(Length::Fixed(layout::ORB_ROOM))
        .height(Length::Fixed(ROW_HEIGHT))
        .padding(BADGE_EDGE)
        .style(|theme: &Theme| container::Style {
            border: Border { color: theme.extended_palette().background.strong.color, width: BADGE_EDGE, radius: Radius::from(layout::RADIUS_SM) },
            ..container::Style::default()
        })
        .into()
}

pub(crate) fn cell_input<'a, M: Clone + 'a>(hint: &str, held: &str, typed: impl Fn(String) -> M + 'a) -> TextInput<'a, M> {
    text_input(hint, held).on_input(typed).size(INPUT_TEXT_SIZE).padding(INPUT_PADDING).align_x(Horizontal::Center).style(theme::rounded_input)
}

pub(crate) fn unit_id<'a, M: 'a>(id: String) -> Element<'a, M> {
    column![Space::new().height(Length::Fixed(ID_DROP)), text(id).size(layout::ID_SIZE), Space::new().height(Length::Fixed(ID_REST))].into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_value_is_shown_whole_at_full_size() {
        let tag = Tag::fitted("Max", "300%".to_owned());

        assert_eq!((tag.shown.as_str(), tag.size, tag.whole), ("300%", BADGE_TEXT_SIZE, None));
    }

    #[test]
    fn a_value_too_long_for_the_badge_is_cut_and_kept_for_the_hover() {
        let long = "123456789012345678901234567890%";
        let tag = Tag::fitted("Max", long.to_owned());

        assert!(tag.shown.ends_with(BADGE_CUT) && tag.shown.len() < long.len());
        assert!(span(&tag.shown, tag.size, BOLD) <= Tag::room("Max"), "the cut value still runs out of the badge");
        assert_eq!((tag.size, tag.whole.as_deref()), (BADGE_FLOOR, Some(long)));
    }

    #[test]
    fn a_value_shrinks_before_it_is_cut() {
        let room = Tag::room("Max");
        let grown = (4..40).map(|digits| "8".repeat(digits)).find(|value| span(value, BADGE_TEXT_SIZE, BOLD) > room && span(value, BADGE_FLOOR, BOLD) <= room);

        // a font so narrow that nothing lands between the two sizes has nothing to shrink
        if let Some(value) = grown {
            let tag = Tag::fitted("Max", value.clone());

            assert_eq!((tag.shown, tag.whole), (value, None));
            assert!(tag.size < BADGE_TEXT_SIZE);
        }
    }
}
