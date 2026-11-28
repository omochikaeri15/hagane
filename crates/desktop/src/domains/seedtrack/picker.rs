use std::collections::{HashMap, HashSet};

use iced::alignment::Horizontal;
use iced::widget::{button, column, container, image as iced_image, row, scrollable, text, text_input, Space};
use iced::{Element, Length, Size, Theme};

use codex::gacha::Banner;

use crate::app::theme;
use crate::widget::{hover_hint, popup, smooth_scroll, uniform_grid};

use super::Unit;

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::SeedtrackUnit, Size::new(640.0, 520.0));
const TIERS: [(usize, &str); 4] = [(1, "Rare"), (2, "Super"), (3, "Uber"), (4, "Legend")];
const TAB_WIDTH: f32 = 110.0;
const TAB_HEIGHT: f32 = 34.0;
const TAB_SIZE: f32 = 14.0;
const ICON_WIDTH: f32 = 96.0;
const ICON_HEIGHT: f32 = 74.0;
const COLUMNS: usize = 5;
const SPACING: f32 = 8.0;
const EMPTY_NOTE: &str = "No units here";

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Tier(usize),
    Query(String),
    Chose(u32),
}

pub struct State {
    pub is_open: bool,
    popup: popup::State,
    tier: usize,
    query: String,
    shown: Vec<u32>,
}

impl Default for State {
    fn default() -> Self {
        Self { is_open: false, popup: popup::State::default(), tier: TIERS[0].0, query: String::new(), shown: Vec::new() }
    }
}

fn matches(unit: Option<&Unit>, id: u32, query: &str) -> bool {
    let Some(unit) = unit else {
        return format!("{id:03}").contains(query);
    };

    unit.id_text.contains(query) || unit.names.iter().any(|name| name.contains(query))
}

impl State {
    pub fn open(&mut self, banner: &Banner, units: &HashMap<u32, Unit>) {
        self.is_open = true;
        self.query.clear();
        self.tier = TIERS.iter().map(|(tier, _)| *tier).find(|tier| !banner.pools[*tier].is_empty()).unwrap_or(TIERS[0].0);
        self.filter(banner, units);
    }

    fn filter(&mut self, banner: &Banner, units: &HashMap<u32, Unit>) {
        let query = self.query.trim().to_lowercase();

        let mut seen = HashSet::new();

        self.shown = banner.pools[self.tier].iter().copied().filter(|id| seen.insert(*id) && matches(units.get(id), *id, &query)).collect();
    }

    pub fn update(&mut self, message: Message, banner: Option<&Banner>, units: &HashMap<u32, Unit>) -> Option<u32> {
        match message {
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                }
            }
            Message::Tier(tier) => {
                self.tier = tier;

                if let Some(banner) = banner {
                    self.filter(banner, units);
                }
            }
            Message::Query(query) => {
                self.query = query;

                if let Some(banner) = banner {
                    self.filter(banner, units);
                }
            }
            Message::Chose(id) => {
                self.is_open = false;
                return Some(id);
            }
        }

        None
    }

    pub fn view<'a>(&'a self, window: Size, banner: Option<&'a Banner>, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        self.popup.view("Select Unit", POPUP, window, Message::Popup, move || self.content(banner, units), None)
    }

    fn content<'a>(&'a self, banner: Option<&'a Banner>, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let mut tabs = row![].spacing(6);

        for (tier, label) in TIERS {
            let chosen = self.tier == tier;
            let available = banner.is_some_and(|banner| !banner.pools[tier].is_empty());

            tabs = tabs.push(
                button(theme::centered_text(label).size(TAB_SIZE))
                    .width(Length::Fixed(TAB_WIDTH))
                    .height(Length::Fixed(TAB_HEIGHT))
                    .on_press_maybe(available.then_some(Message::Tier(tier)))
                    .style(move |theme: &Theme, status| theme::header_toggle_button(theme, status, chosen, available)),
            );
        }

        let search = text_input("Search Unit...", &self.query).on_input(Message::Query).style(theme::rounded_input).width(Length::Fill);

        let items: Vec<Element<'a, Message>> = self
            .shown
            .iter()
            .map(|id| {
                let unit = units.get(id);
                let face: Element<'a, Message> = unit.and_then(|unit| unit.icon.clone()).map_or_else(
                    || container(text(format!("{id:03}")).size(12)).center_x(Length::Fixed(ICON_WIDTH)).center_y(Length::Fixed(ICON_HEIGHT)).into(),
                    |handle| iced_image(handle).width(Length::Fixed(ICON_WIDTH)).height(Length::Fixed(ICON_HEIGHT)).into(),
                );

                let tile = button(face).padding(2).style(theme::neutral_button).on_press(Message::Chose(*id));

                match unit {
                    Some(unit) => hover_hint(tile, unit.label.as_str()),
                    None => tile.into(),
                }
            })
            .collect();

        let body: Element<'a, Message> = if items.is_empty() {
            container(text(EMPTY_NOTE).size(13)).center_x(Length::Fill).padding(20).into()
        } else {
            uniform_grid(items, SPACING).columns(COLUMNS).into()
        };

        column![
            container(tabs).width(Length::Fill).align_x(Horizontal::Center),
            search,
            smooth_scroll(scrollable(column![body, Space::new().height(Length::Fixed(SPACING))]).height(Length::Fill).width(Length::Fill)),
        ]
        .spacing(12)
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}
