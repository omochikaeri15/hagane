use iced::alignment::{Horizontal, Vertical};
use iced::widget::text_input::TextInput;
use iced::widget::{column, container, text, text_input, Space};
use iced::{Element, Length};

use foundry::common::layout;

use crate::app::theme;

const TITLE_LIFT: f32 = 4.0;
const INPUT_PADDING: [u16; 2] = [4, 6];
const INPUT_TEXT_SIZE: f32 = 12.0;
const ID_DROP: f32 = 6.0;
const ID_REST: f32 = 2.2;

pub(crate) fn header_cell<'a, M: 'a>(title: &'a str, body: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let block = column![theme::bold_text(title).size(layout::ORB_TITLE_SIZE), body.into()].spacing(layout::ORB_GAP).align_x(Horizontal::Center);
    let cell = column![block, Space::new().height(Length::Fixed(TITLE_LIFT))].align_x(Horizontal::Center);

    container(cell).width(Length::Fixed(layout::ORB_ROOM)).align_x(Horizontal::Center).into()
}

pub(crate) fn cell_body<'a, M: 'a>(held: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(held).width(Length::Fixed(layout::ORB_ROOM)).height(Length::Fixed(layout::ORB_TILE)).align_y(Vertical::Center).into()
}

pub(crate) fn cell_input<'a, M: Clone + 'a>(hint: &str, held: &str, typed: impl Fn(String) -> M + 'a) -> TextInput<'a, M> {
    text_input(hint, held).on_input(typed).size(INPUT_TEXT_SIZE).padding(INPUT_PADDING).align_x(Horizontal::Center).style(theme::rounded_input)
}

pub(crate) fn unit_id<'a, M: 'a>(id: String) -> Element<'a, M> {
    column![Space::new().height(Length::Fixed(ID_DROP)), text(id).size(layout::ID_SIZE), Space::new().height(Length::Fixed(ID_REST))].into()
}
