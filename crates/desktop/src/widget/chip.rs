use iced::widget::container;
use iced::{Border, Color, Theme};

use crate::app::theme;

pub(crate) const CHIP_SIZE: f32 = 12.0;
pub(crate) const CHIP_FILL: f32 = 0.62;

const CHIP_PADDING: [u16; 2] = [1, 6];
const CHIP_RADIUS: f32 = 6.0;

pub(crate) fn chip<'a, M: 'a>(shown: String, size: f32) -> container::Container<'a, M> {
    container(theme::bold_text(shown).size(size).color(Color::WHITE)).padding(CHIP_PADDING).style(|_: &Theme| container::Style {
        background: Some(Color { a: CHIP_FILL, ..Color::BLACK }.into()),
        border: Border::default().rounded(CHIP_RADIUS),
        ..container::Style::default()
    })
}
