use iced::widget::{container, stack, Space};
use iced::{Element, Length};

use crate::app::theme;
use crate::widget::ICON_SIZE;

pub(crate) fn ringed<'a, Message: 'a>(icon: Element<'a, Message>, tone: Option<[u8; 4]>) -> Element<'a, Message> {
    let ring = container(Space::new())
        .width(Length::Fixed(ICON_SIZE))
        .height(Length::Fixed(ICON_SIZE))
        .style(move |_| theme::rule_outline(tone));

    stack![icon, ring].into()
}
