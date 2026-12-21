use std::collections::{BTreeMap, HashMap};

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{button, column, container, image as iced_image, operation, responsive, row, rule, scrollable, stack, text, text_input, Column, Id, Row, Space};
use iced::{Alignment, Border, Color, Element, Length, Padding, Size, Task, Theme};

use crate::app::theme;
use crate::widget::{hover_hint, smooth_scroll};

use super::{grid, id_label, matches, own_button, Claim, Owning, Place, Unit, OWNED_FILL, OWNED_TINT};

const SECTIONS: [&str; 4] = ["[RARE]", "[SUPER RARE]", "[UBER RARE]", "[LEGEND RARE]"];
const ICON_WIDTH: f32 = 96.0;
const ICON_HEIGHT: f32 = 74.0;
const PAD: f32 = 4.0;
const TILE_WIDTH: f32 = ICON_WIDTH + PAD * 2.0;
const TILE_HEIGHT: f32 = ICON_HEIGHT + PAD * 2.0;
const GAP: f32 = 8.0;
const HEADING_HEIGHT: f32 = 30.0;
const HEADING_SIZE: f32 = 12.0;
const MARK: f32 = 22.0;
const MARK_INSET: f32 = 3.0;
const MARK_SCALE: f32 = 0.8;
const COUNT_SIZE: f32 = 12.0;
const COUNT_FILL: f32 = 0.66;
const FALLBACK_SIZE: f32 = 12.0;
const SEARCH_WIDTH: f32 = 480.0;
const SCROLL_ROOM: f32 = 16.0;
const SPACING: f32 = 10.0;
const CARD_RADIUS: f32 = 6.0;
pub(super) const FIRST_TIER: usize = 1;
const EMPTY_NOTE: &str = "No units here";

#[derive(Debug, Clone)]
pub enum Message {
    Query(String),
    Scrolled(f32),
    Claim(Claim),
    Ask(u32, bool),
}

#[derive(Clone, Copy)]
pub(super) enum Decor<'a> {
    Owning(Owning<'a>),
    Asking(&'a BTreeMap<u32, u32>),
}

#[derive(Default)]
pub(super) struct State {
    query: String,
    shown: [Vec<u32>; 4],
    offset: f32,
}

enum Band {
    Heading(usize),
    Tiles(usize, usize),
}

fn card(fill: Option<Color>, edge: Option<Color>) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| container::Style {
        background: Some(fill.unwrap_or(theme.extended_palette().background.weak.color).into()),
        border: Border { color: edge.unwrap_or(Color::TRANSPARENT), width: 2.0, radius: CARD_RADIUS.into() },
        ..container::Style::default()
    }
}

fn mark<'a>(glyph: &'a str, style: fn(&Theme, button::Status) -> button::Style, press: Option<Message>) -> Element<'a, Message> {
    button(theme::bold_text(glyph).size(MARK * MARK_SCALE).center().width(Length::Fill).height(Length::Fill))
        .width(Length::Fixed(MARK))
        .height(Length::Fixed(MARK))
        .padding(0)
        .style(style)
        .on_press_maybe(press)
        .into()
}

fn placed<'a>(x: f32, y: f32, content: Element<'a, Message>) -> Element<'a, Message> {
    container(content).padding(Padding::default().left(x).top(y)).width(Length::Fixed(TILE_WIDTH)).height(Length::Fixed(TILE_HEIGHT)).into()
}

impl State {
    pub(super) fn filter(&mut self, rarities: &[Vec<u32>; 4], units: &HashMap<u32, Unit>) {
        let query = self.query.trim().to_lowercase();

        for (shown, ids) in self.shown.iter_mut().zip(rarities) {
            shown.clear();
            shown.extend(ids.iter().copied().filter(|id| matches(units, *id, &query)));
        }
    }

    pub(super) fn restore<M: Send + 'static>(&self, scroll: &'static str) -> Task<M> {
        operation::scroll_to(Id::new(scroll), scrollable::AbsoluteOffset { x: 0.0, y: self.offset })
    }

    pub(super) fn update(&mut self, message: Message, scroll: &'static str, rarities: &[Vec<u32>; 4], units: &HashMap<u32, Unit>) -> (Task<Message>, Option<Message>) {
        match message {
            Message::Query(query) => {
                self.query = query;
                self.offset = 0.0;
                self.filter(rarities, units);

                (operation::scroll_to(Id::new(scroll), scrollable::AbsoluteOffset { x: 0.0, y: 0.0 }), None)
            }
            Message::Scrolled(offset) => {
                self.offset = offset;
                (Task::none(), None)
            }
            Message::Claim(_) | Message::Ask(..) => (Task::none(), Some(message)),
        }
    }

    pub(super) fn view<'a>(&'a self, scroll: &'static str, units: &'a HashMap<u32, Unit>, decor: Decor<'a>) -> Element<'a, Message> {
        let search = text_input("Search Unit...", &self.query).on_input(Message::Query).style(theme::rounded_input).width(Length::Fill);

        column![container(container(search).max_width(SEARCH_WIDTH)).width(Length::Fill).align_x(Horizontal::Center), responsive(move |size| self.body(size, scroll, units, decor))]
            .spacing(SPACING)
            .padding(Padding::default().top(SPACING).left(SPACING).right(SPACING))
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn bands(&self, columns: usize) -> Vec<(Band, f32)> {
        let mut bands = Vec::new();

        for (section, shown) in self.shown.iter().enumerate().filter(|(_, shown)| !shown.is_empty()) {
            bands.push((Band::Heading(section), HEADING_HEIGHT + GAP));

            for start in (0..shown.len()).step_by(columns) {
                bands.push((Band::Tiles(section, start), TILE_HEIGHT + GAP));
            }
        }

        bands
    }

    fn body<'a>(&'a self, size: Size, scroll: &'static str, units: &'a HashMap<u32, Unit>, decor: Decor<'a>) -> Element<'a, Message> {
        if self.shown.iter().all(Vec::is_empty) {
            return container(text(EMPTY_NOTE).size(13)).center_x(Length::Fill).padding(20).into();
        }

        let usable = (size.width - SCROLL_ROOM).max(TILE_WIDTH);
        let columns = (((usable + GAP) / (TILE_WIDTH + GAP)).floor() as usize).max(1);
        let wide = columns as f32 * (TILE_WIDTH + GAP) - GAP;
        let (top, bottom) = (self.offset - size.height, self.offset + size.height * 2.0);

        let mut list = Column::new().width(Length::Fixed(wide));
        let (mut y, mut before, mut after) = (0.0, 0.0, 0.0);

        for (band, height) in self.bands(columns) {
            if y + height < top {
                before += height;
            } else if y > bottom {
                after += height;
            } else {
                if before > 0.0 {
                    list = list.push(Space::new().height(Length::Fixed(before)));
                    before = 0.0;
                }

                list = list.push(container(self.band(&band, columns, units, decor)).height(Length::Fixed(height)).align_y(Vertical::Top));
            }

            y += height;
        }

        if after > 0.0 {
            list = list.push(Space::new().height(Length::Fixed(after)));
        }

        smooth_scroll(
            scrollable(container(list).width(Length::Fill).align_x(Horizontal::Center))
                .id(Id::new(scroll))
                .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
                .height(Length::Fill)
                .width(Length::Fill),
        )
        .into()
    }

    fn band<'a>(&'a self, band: &Band, columns: usize, units: &'a HashMap<u32, Unit>, decor: Decor<'a>) -> Element<'a, Message> {
        match *band {
            Band::Heading(section) => row![
                text(SECTIONS[section]).size(HEADING_SIZE).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) }),
                rule::horizontal(1),
            ]
            .spacing(8)
            .height(Length::Fixed(HEADING_HEIGHT))
            .align_y(Alignment::Center)
            .into(),
            Band::Tiles(section, start) => {
                let mut tiles = Row::new().spacing(GAP);

                for id in self.shown[section].iter().skip(start).take(columns) {
                    tiles = tiles.push(tile(*id, section + FIRST_TIER, units, decor));
                }

                tiles.into()
            }
        }
    }
}

fn tile<'a>(id: u32, tier: usize, units: &'a HashMap<u32, Unit>, decor: Decor<'a>) -> Element<'a, Message> {
    let unit = units.get(&id);
    let (width, height) = (Length::Fixed(ICON_WIDTH), Length::Fixed(ICON_HEIGHT));

    let face: Element<'a, Message> = match unit.and_then(|unit| unit.icon.clone()) {
        Some(handle) => iced_image(handle).width(width).height(height).into(),
        None => container(text(unit.map_or_else(|| id_label(units, id), |unit| unit.label.clone())).size(FALLBACK_SIZE).center()).center_x(width).center_y(height).into(),
    };

    let count = match decor {
        Decor::Asking(targets) => targets.get(&id).copied().unwrap_or(0),
        Decor::Owning(_) => 0,
    };

    let style = match decor {
        Decor::Owning(owning) if owning.has(id) => card(Some(Color { a: OWNED_FILL, ..OWNED_TINT }), Some(OWNED_TINT)),
        Decor::Asking(_) if count > 0 => card(None, Some(grid::tier_color(tier))),
        Decor::Owning(_) | Decor::Asking(_) => card(None, None),
    };

    let framed = container(face).padding(PAD).width(Length::Fixed(TILE_WIDTH)).height(Length::Fixed(TILE_HEIGHT)).style(style);
    let named: Element<'a, Message> = match unit {
        Some(unit) => hover_hint(framed, unit.label.as_str()),
        None => framed.into(),
    };

    let right = PAD + ICON_WIDTH - MARK - MARK_INSET;
    let bottom = PAD + ICON_HEIGHT - MARK - MARK_INSET;
    let mut layers = stack![named].width(Length::Fixed(TILE_WIDTH)).height(Length::Fixed(TILE_HEIGHT));

    match decor {
        Decor::Owning(owning) => layers = layers.push(placed(right, bottom, own_button(owning, id, Place::Listed, MARK, false, Message::Claim))),
        Decor::Asking(_) => {
            let cap = unit.map_or(1, |unit| unit.cap);

            layers = layers.push(placed(right, bottom, mark("+", theme::primary_button, (count < cap).then_some(Message::Ask(id, true)))));

            if count > 0 {
                let badge = container(theme::bold_text(format!("\u{00d7}{count}")).size(COUNT_SIZE).color(Color::WHITE)).padding([1, 6]).style(|_: &Theme| container::Style {
                    background: Some(Color { a: COUNT_FILL, ..Color::BLACK }.into()),
                    border: Border::default().rounded(6.0),
                    ..container::Style::default()
                });

                layers = layers
                    .push(placed(PAD + MARK_INSET, bottom, mark("-", theme::neutral_button, Some(Message::Ask(id, false)))))
                    .push(container(badge).width(Length::Fixed(TILE_WIDTH)).height(Length::Fixed(TILE_HEIGHT)).align_x(Horizontal::Right).align_y(Vertical::Top).padding(PAD + MARK_INSET));
            }
        }
    }

    layers.into()
}
