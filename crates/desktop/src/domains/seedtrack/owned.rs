use std::collections::HashMap;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, image as iced_image, operation, responsive, row, rule, scrollable, stack, text, text_input, Column, Id, Row, Space};
use iced::{Alignment, Border, Color, Element, Length, Padding, Size, Task, Theme};

use crate::app::theme;
use crate::widget::{hover_hint, smooth_scroll};

use super::{matches, own_button, Claim, Owning, Place, Unit, OWNED_FILL, OWNED_TINT};

const SCROLL_ID: &str = "seedtrack-owned";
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
const FALLBACK_SIZE: f32 = 12.0;
const SEARCH_WIDTH: f32 = 480.0;
const SCROLL_ROOM: f32 = 16.0;
const SPACING: f32 = 10.0;
const CARD_RADIUS: f32 = 6.0;
const EMPTY_NOTE: &str = "No units here";

#[derive(Debug, Clone)]
pub enum Message {
    Query(String),
    Scrolled(f32),
    Claim(Claim),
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

fn card(owned: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let (background, edge) = if owned {
            (Color { a: OWNED_FILL, ..OWNED_TINT }, OWNED_TINT)
        } else {
            (theme.extended_palette().background.weak.color, Color::TRANSPARENT)
        };

        container::Style { background: Some(background.into()), border: Border { color: edge, width: 2.0, radius: CARD_RADIUS.into() }, ..container::Style::default() }
    }
}

impl State {
    pub(super) fn filter(&mut self, rarities: &[Vec<u32>; 4], units: &HashMap<u32, Unit>) {
        let query = self.query.trim().to_lowercase();

        for (shown, ids) in self.shown.iter_mut().zip(rarities) {
            shown.clear();
            shown.extend(ids.iter().copied().filter(|id| matches(units.get(id), *id, &query)));
        }
    }

    pub(super) fn update(&mut self, message: Message, rarities: &[Vec<u32>; 4], units: &HashMap<u32, Unit>) -> (Task<Message>, Option<Claim>) {
        match message {
            Message::Query(query) => {
                self.query = query;
                self.offset = 0.0;
                self.filter(rarities, units);

                return (operation::scroll_to(Id::new(SCROLL_ID), scrollable::AbsoluteOffset { x: 0.0, y: 0.0 }), None);
            }
            Message::Scrolled(offset) => self.offset = offset,
            Message::Claim(claim) => return (Task::none(), Some(claim)),
        }

        (Task::none(), None)
    }

    pub(super) fn view<'a>(&'a self, units: &'a HashMap<u32, Unit>, owning: Owning<'a>) -> Element<'a, Message> {
        let search = text_input("Search Unit...", &self.query).on_input(Message::Query).style(theme::rounded_input).width(Length::Fill);

        column![container(container(search).max_width(SEARCH_WIDTH)).width(Length::Fill).align_x(Horizontal::Center), responsive(move |size| self.body(size, units, owning))]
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

    fn body<'a>(&'a self, size: Size, units: &'a HashMap<u32, Unit>, owning: Owning<'a>) -> Element<'a, Message> {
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

                list = list.push(container(self.band(&band, columns, units, owning)).height(Length::Fixed(height)).align_y(Vertical::Top));
            }

            y += height;
        }

        if after > 0.0 {
            list = list.push(Space::new().height(Length::Fixed(after)));
        }

        smooth_scroll(
            scrollable(container(list).width(Length::Fill).align_x(Horizontal::Center))
                .id(Id::new(SCROLL_ID))
                .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
                .height(Length::Fill)
                .width(Length::Fill),
        )
        .into()
    }

    fn band<'a>(&'a self, band: &Band, columns: usize, units: &'a HashMap<u32, Unit>, owning: Owning<'a>) -> Element<'a, Message> {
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
                    tiles = tiles.push(tile(*id, units.get(id), owning));
                }

                tiles.into()
            }
        }
    }
}

fn tile<'a>(id: u32, unit: Option<&'a Unit>, owning: Owning<'a>) -> Element<'a, Message> {
    let (width, height) = (Length::Fixed(ICON_WIDTH), Length::Fixed(ICON_HEIGHT));

    let face: Element<'a, Message> = match unit.and_then(|unit| unit.icon.clone()) {
        Some(handle) => iced_image(handle).width(width).height(height).into(),
        None => container(text(unit.map_or_else(|| format!("{id:03}"), |unit| unit.label.clone())).size(FALLBACK_SIZE).center()).center_x(width).center_y(height).into(),
    };

    let framed = container(face).padding(PAD).width(Length::Fixed(TILE_WIDTH)).height(Length::Fixed(TILE_HEIGHT)).style(card(owning.has(id)));
    let named: Element<'a, Message> = match unit {
        Some(unit) => hover_hint(framed, unit.label.as_str()),
        None => framed.into(),
    };

    let mark = container(own_button(owning, id, Place::Listed, MARK, false, Message::Claim))
        .padding(Padding::default().left(PAD + ICON_WIDTH - MARK - MARK_INSET).top(PAD + ICON_HEIGHT - MARK - MARK_INSET))
        .width(Length::Fixed(TILE_WIDTH))
        .height(Length::Fixed(TILE_HEIGHT));

    stack![named, mark].width(Length::Fixed(TILE_WIDTH)).height(Length::Fixed(TILE_HEIGHT)).into()
}
