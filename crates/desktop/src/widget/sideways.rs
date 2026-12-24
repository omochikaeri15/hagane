use iced::widget::scrollable;
use iced::{Element, Length};

use super::smooth_scroll;

const RAIL_WIDTH: f32 = 6.0;
const RAIL_GAP: f32 = 2.0;

pub(crate) fn sideways<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let rail = scrollable::Scrollbar::new().width(RAIL_WIDTH).spacing(RAIL_GAP);

    smooth_scroll(scrollable(content).direction(scrollable::Direction::Horizontal(rail)).width(Length::Fill)).into()
}
