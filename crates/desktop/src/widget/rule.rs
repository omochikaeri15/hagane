use iced::alignment::Vertical;
use iced::widget::{container, row, stack, text, Space};
use iced::{Element, Length};

use foundry::systems::combat::criteria::RULES;

use crate::app::theme;
use crate::widget::ICON_SIZE;

const LEGEND_TEXT: f32 = 12.0;
const LEGEND_HINT: &str = "Click to cycle";

pub(crate) fn ringed<'a, Message: 'a>(icon: Element<'a, Message>, tone: Option<[u8; 4]>) -> Element<'a, Message> {
    let ring = container(Space::new())
        .width(Length::Fixed(ICON_SIZE))
        .height(Length::Fixed(ICON_SIZE))
        .style(move |_| theme::rule_outline(tone));

    stack![icon, ring].into()
}

pub(crate) fn rule_legend<'a, Message: 'a>() -> Element<'a, Message> {
    let mut legend = row![text(LEGEND_HINT).size(LEGEND_TEXT).style(text::secondary)].spacing(8).align_y(Vertical::Center);

    for rule in RULES {
        legend = legend.push(
            container(text(rule.label()).size(LEGEND_TEXT))
                .padding([2, 8])
                .style(move |_| theme::rule_outline(rule.tone())),
        );
    }

    legend.into()
}
