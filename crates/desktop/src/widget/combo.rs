use std::borrow::Borrow;
use std::fmt::Display;

use iced::alignment::Vertical;
use iced::widget::{container, pick_list, row, text, Container, Text};
use iced::{Element, Length, Padding, Theme};

use crate::app::theme;

use super::entry::LABEL_WIDTH;
use super::hover_hint;

const LABEL_SPACING: f32 = 10.0;
const PICK_PADDING: Padding = Padding { top: 5.0, right: 10.0, bottom: 5.0, left: 10.0 };

pub(crate) fn idle_pick<'a, Message: 'a>(shown: Text<'a>) -> Container<'a, Message> {
    container(shown.style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) })).padding(PICK_PADDING).style(theme::combo_box_idle)
}

pub fn combo_row<'a, T, L, V, Message>(
    label: &'a str,
    hint: &'a str,
    options: L,
    selected: Option<V>,
    on_select: Option<impl Fn(T) -> Message + 'a>,
) -> Element<'a, Message>
where
    T: ToString + PartialEq + Clone + 'a,
    L: Borrow<[T]> + 'a,
    V: Borrow<T> + Display + 'a,
    Message: Clone + 'a,
{
    let Some(on_select) = on_select else {
        let idle = idle_pick(text(selected.map_or_else(String::new, |value| value.to_string())));

        return hover_hint(aligned(row![text(label), idle]), hint);
    };

    let control = pick_list(options, selected, on_select)
        .style(theme::combo_box)
        .menu_style(theme::combo_box_menu);

    aligned(row![hover_hint(text(label), hint), control])
}

pub fn entry_combo_row<'a, T, L, V, Message>(
    label: &'a str,
    hint: &'a str,
    options: L,
    selected: Option<V>,
    on_select: Option<impl Fn(T) -> Message + 'a>,
) -> Element<'a, Message>
where
    T: ToString + PartialEq + Clone + 'a,
    L: Borrow<[T]> + 'a,
    V: Borrow<T> + Display + 'a,
    Message: Clone + 'a,
{
    let titled = text(label).width(Length::Fixed(LABEL_WIDTH));

    let Some(on_select) = on_select else {
        let idle = idle_pick(text(selected.map_or_else(String::new, |value| value.to_string())));

        return hover_hint(aligned(row![titled, idle]), hint);
    };

    let control = pick_list(options, selected, on_select)
        .style(theme::combo_box)
        .menu_style(theme::combo_box_menu);

    aligned(row![hover_hint(titled, hint), control])
}

fn aligned<'a, Message: 'a>(content: iced::widget::Row<'a, Message>) -> Element<'a, Message> {
    content.spacing(LABEL_SPACING).align_y(Vertical::Center).width(Length::Shrink).into()
}

