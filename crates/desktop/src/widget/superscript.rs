use iced::alignment::Vertical;
use iced::{Color, Element, Length, Theme};
use iced::font::{Font, Weight};
use iced::widget::{column, container, row, text, Row, Space};

use foundry::common::layout;
use foundry::common::text::superscript::{self, Segment};
use foundry::common::text::table::{self, Stops};

use crate::common::glyphs::Ruler;

const SUPERSCRIPT_SHRINK: f32 = layout::RAISED_SHRINK;
const SUPERSCRIPT_ALPHA: f32 = layout::RAISED_ALPHA;
const SUPERSCRIPT_SPACING: f32 = layout::RAISED_GAP;

const BOLD: Font = Font { weight: Weight::Bold, ..Font::DEFAULT };

pub fn text_with_superscript<'a, Message: 'a>(raw_text: &str, text_size: f32) -> Element<'a, Message> {
    superscript_lines(raw_text, text_size, None, false)
}

pub(crate) fn tinted_superscript<'a, Message: 'a>(
    raw_text: &str,
    text_size: f32,
    tint: Option<Color>,
) -> Element<'a, Message> {
    superscript_lines(raw_text, text_size, tint, false)
}

pub(crate) fn strong_superscript<'a, Message: 'a>(
    raw_text: &str,
    text_size: f32,
    tint: Option<Color>,
) -> Element<'a, Message> {
    superscript_lines(raw_text, text_size, tint, true)
}

pub(crate) struct Measure {
    base: Ruler,
    raised: Ruler,
}

impl Measure {
    pub(crate) fn new(text_size: f32) -> Self {
        Self { base: Ruler::new(Font::DEFAULT, text_size), raised: Ruler::new(Font::DEFAULT, (text_size - SUPERSCRIPT_SHRINK).max(1.0)) }
    }

    pub(crate) fn width(&mut self, cell: &str) -> f32 {
        let mut total = 0.0;

        for (at, segment) in superscript::segments(cell).into_iter().enumerate() {
            total += match segment {
                Segment::Plain(body) => self.base.width(body),
                Segment::Raised(body) => self.raised.width(body) + if at > 0 { SUPERSCRIPT_SPACING } else { 0.0 },
            };
        }

        total
    }
}

pub(crate) fn tabled_superscript<'a, Message: 'a>(raw_text: &str, text_size: f32, stops: &Stops) -> Element<'a, Message> {
    let mut lines_col = column![];

    for line in raw_text.split('\n') {
        lines_col = match table::cells(line) {
            Some(held) => {
                let last = held.len().saturating_sub(1);
                let mut cells_row = row![].align_y(Vertical::Top);

                for (at, cell) in held.into_iter().enumerate() {
                    let shown = superscript_line(cell, text_size, None, false);

                    cells_row = if at < last { cells_row.push(container(shown).width(Length::Fixed(stops.room(at).ceil()))) } else { cells_row.push(shown) };
                }

                lines_col.push(cells_row)
            }
            None => lines_col.push(superscript_line(line, text_size, None, false)),
        };
    }

    lines_col.into()
}

fn superscript_lines<'a, Message: 'a>(raw_text: &str, text_size: f32, tint: Option<Color>, bold: bool) -> Element<'a, Message> {
    let mut lines_col = column![];

    for line in raw_text.split('\n') {
        lines_col = lines_col.push(superscript_line(line, text_size, tint, bold));
    }

    lines_col.into()
}

fn superscript_line<'a, Message: 'a>(line: &str, text_size: f32, tint: Option<Color>, bold: bool) -> Element<'a, Message> {
    let plain = |body: &str| {
        let node = text(body.to_string()).size(text_size);
        let node = if bold { node.font(BOLD) } else { node };

        match tint {
            Some(color) => node.color(color),
            None => node,
        }
    };

    let mut result_row = row![].align_y(Vertical::Top);
    let mut has_content = false;

    for segment in superscript::segments(line) {
        result_row = match segment {
            Segment::Plain(body) => result_row.push(plain(body)),
            Segment::Raised(body) => push_superscript(result_row, has_content, body, text_size, tint),
        };
        has_content = true;
    }

    result_row.into()
}

fn push_superscript<'a, Message: 'a>(
    result_row: Row<'a, Message>,
    has_content: bool,
    super_str: &str,
    text_size: f32,
    tint: Option<Color>,
) -> Row<'a, Message> {
    let result_row = if has_content {
        result_row.push(Space::new().width(Length::Fixed(SUPERSCRIPT_SPACING)))
    } else {
        result_row
    };

    result_row.push(weak_superscript_text(super_str, text_size, tint))
}

fn weak_superscript_text<'a, Message: 'a>(super_str: &str, text_size: f32, tint: Option<Color>) -> Element<'a, Message> {
    let node = text(super_str.to_string()).size((text_size - SUPERSCRIPT_SHRINK).max(1.0));

    if let Some(color) = tint {
        return node.color(Color { a: SUPERSCRIPT_ALPHA, ..color }).into();
    }

    node
        .style(|theme: &Theme| text::Style {
            color: Some(Color { a: SUPERSCRIPT_ALPHA, ..theme.palette().text }),
        })
        .into()
}
