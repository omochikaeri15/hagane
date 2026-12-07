use std::collections::HashMap;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{button, column, container, image as iced_image, row, scrollable, stack, text, text_input, Column, Space};
use iced::{Border, Element, Length, Size, Theme};

use codex::gacha::{Spot, Track};
use foundry::domains::seedtrack::Promise;

use crate::app::theme;
use crate::widget::{popup, smooth_scroll};

use super::grid::{self, Peek};
use super::{matches, row_style, Unit, ROW_PADDING};

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::SeedtrackPeek, Size::new(320.0, 560.0));
const ICON_WIDTH: f32 = 64.0;
const ICON_HEIGHT: f32 = 49.0;
const INNER: f32 = 2.0;
const OUTER: f32 = 3.0;
const SPOT_SIZE: f32 = 16.0;
const FALLBACK_SIZE: f32 = 10.0;
const KIND_SIZE: f32 = 12.0;
const FILTER_WIDTH: f32 = 130.0;
const SEARCH_WIDTH: f32 = 268.0;
const EMPTY_NOTE: &str = "No matching slots on the track";
const SCROLLBAR_SPACING: f32 = 6.0;
const KINDS: [Promise; 4] = [Promise::Uber, Promise::FestUber, Promise::Legend, Promise::DoubleLegend];

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Jump(Spot),
    Toggle(usize),
    Query(String),
}

#[derive(Default)]
pub(super) struct State {
    pub(super) is_open: bool,
    popup: popup::State,
    hidden: [bool; KINDS.len()],
    query: String,
    lowered: String,
}

const fn kind(promise: Promise) -> &'static str {
    match promise {
        Promise::Uber => "Uber",
        Promise::FestUber => "9% Uber",
        Promise::Legend => "Legend",
        Promise::DoubleLegend => "2\u{00d7} Legend",
        Promise::Rare | Promise::FestSuper | Promise::Super => "",
    }
}

fn position(spot: Spot) -> String {
    match spot.track() {
        Track::A => format!("{}A", spot.row() + 1),
        Track::B => format!("B{}", spot.row() + 1),
    }
}

impl State {
    pub(super) fn open(&mut self) {
        self.is_open = true;
        popup::raise(POPUP.kind());
    }

    pub(super) fn update(&mut self, message: Message) -> Option<Message> {
        match message {
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                }
            }
            Message::Toggle(index) => {
                if let Some(hidden) = self.hidden.get_mut(index) {
                    *hidden = !*hidden;
                }
            }
            Message::Query(query) => {
                self.lowered = query.trim().to_lowercase();
                self.query = query;
            }
            Message::Jump(_) => return Some(message),
        }

        None
    }

    pub(super) fn view<'a>(&'a self, window: Size, peeks: &'a [Peek], units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        self.popup.view("Peek", POPUP, window, Message::Popup, move || self.content(peeks, units), None)
    }

    fn filters(&self) -> Element<'_, Message> {
        let toggle = |index: usize| {
            let shown = !self.hidden[index];

            theme::sized_button(kind(KINDS[index]), FILTER_WIDTH, if shown { theme::primary_button } else { theme::neutral_button }).on_press(Message::Toggle(index))
        };

        column![row![toggle(0), toggle(1)].spacing(8), row![toggle(2), toggle(3)].spacing(8)].spacing(8).align_x(Horizontal::Center).into()
    }

    fn content<'a>(&'a self, peeks: &'a [Peek], units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let shown = |peek: &&Peek| {
            KINDS.iter().position(|held| *held == peek.promise).is_some_and(|index| !self.hidden[index]) && (self.lowered.is_empty() || matches(units.get(&peek.unit), peek.unit, &self.lowered))
        };
        let mut list = Column::new().spacing(4).padding(12).width(Length::Fill);

        for peek in peeks.iter().filter(shown) {
            list = list.push(Self::entry(peek, units));
        }

        let rail = scrollable::Direction::Vertical(scrollable::Scrollbar::new().spacing(SCROLLBAR_SPACING));
        let body: Element<'a, Message> = if peeks.iter().any(|peek| shown(&peek)) {
            smooth_scroll(scrollable(list).direction(rail).height(Length::Fill).width(Length::Fill)).into()
        } else {
            container(text(EMPTY_NOTE).size(13)).center_x(Length::Fill).padding(20).into()
        };

        let search = text_input("Search Unit...", &self.query).on_input(Message::Query).style(theme::rounded_input).width(Length::Fixed(SEARCH_WIDTH));

        column![
            container(column![self.filters(), search].spacing(10).align_x(Horizontal::Center)).width(Length::Fill).align_x(Horizontal::Center).padding([12, 12]),
            body,
        ]
        .into()
    }

    fn entry<'a>(peek: &'a Peek, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let (width, height) = (Length::Fixed(ICON_WIDTH), Length::Fixed(ICON_HEIGHT));
        let unit = units.get(&peek.unit);

        let face: Element<'a, Message> = match unit.and_then(|unit| unit.icon.clone()) {
            Some(handle) => iced_image(handle).width(width).height(height).into(),
            None => container(text(unit.map_or_else(|| format!("{:03}", peek.unit), |unit| unit.label.clone())).size(FALLBACK_SIZE).center()).center_x(width).center_y(height).into(),
        };

        let tier = grid::tier_color(peek.tier);
        let slot = grid::promise_color(peek.promise);
        let inner = container(Space::new()).width(width).height(height).style(move |_: &Theme| container::Style {
            border: Border { color: tier, width: INNER, radius: 4.0.into() },
            ..container::Style::default()
        });

        let framed = container(stack![face, inner].width(width).height(height)).padding(OUTER).style(move |_: &Theme| container::Style {
            border: Border { color: slot, width: OUTER, radius: 6.0.into() },
            ..container::Style::default()
        });

        let label = column![
            theme::bold_text(kind(peek.promise)).size(KIND_SIZE).color(slot),
            theme::bold_text(position(peek.spot)).size(SPOT_SIZE),
        ]
        .spacing(2);

        button(row![framed, label].spacing(14).align_y(Vertical::Center)).width(Length::Fill).padding(ROW_PADDING).style(row_style(false)).on_press(Message::Jump(peek.spot)).into()
    }
}
