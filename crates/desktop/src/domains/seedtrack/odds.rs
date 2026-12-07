use iced::widget::{column, container, row, text, Column};
use iced::{Element, Length, Size, Theme};

use codex::gacha::RATE_SCALE;
use foundry::domains::seedtrack::Listing;

use crate::app::theme;
use crate::widget::popup;

use super::grid;

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::SeedtrackOdds, Size::new(340.0, 260.0));
const TIERS: [(&str, usize); 4] = [("Rare", 1), ("Super Rare", 2), ("Uber Rare", 3), ("Legend Rare", 4)];
const NAME_SIZE: f32 = 14.0;
const ROW_SIZE: f32 = 15.0;
const EMPTY_NOTE: &str = "Select a banner!";
const PERCENT: u32 = 100;

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
}

#[derive(Default)]
pub(super) struct State {
    pub(super) is_open: bool,
    popup: popup::State,
}

fn percent(rate: u32) -> String {
    let scale = RATE_SCALE / PERCENT;
    let (whole, rest) = (rate / scale, rate % scale);

    match rest {
        0 => format!("{whole}%"),
        rest if rest % 10 == 0 => format!("{whole}.{}%", rest / 10),
        rest => format!("{whole}.{rest:02}%"),
    }
}

impl State {
    pub(super) fn open(&mut self) {
        self.is_open = true;
        popup::raise(POPUP.kind());
    }

    pub(super) fn update(&mut self, message: Message) {
        let Message::Popup(msg) = message;

        if self.popup.update(msg, POPUP) {
            self.is_open = false;
        }
    }

    pub(super) fn view<'a>(&'a self, window: Size, listing: Option<&'a Listing>) -> Element<'a, Message> {
        self.popup.view("Odds", POPUP, window, Message::Popup, move || Self::content(listing), None)
    }

    fn content(listing: Option<&Listing>) -> Element<'_, Message> {
        let Some(listing) = listing else {
            return container(text(EMPTY_NOTE).size(13)).center_x(Length::Fill).padding(20).into();
        };

        let mut rows = Column::new().spacing(8);

        for (label, tier) in TIERS {
            let rate = listing.banner.rates.get(tier).copied().unwrap_or(0);
            let color = grid::tier_color(tier);

            rows = rows.push(row![theme::bold_text(label).size(ROW_SIZE).color(color).width(Length::Fill), theme::bold_text(percent(rate)).size(ROW_SIZE)]);
        }

        let name = text(listing.name()).size(NAME_SIZE).width(Length::Fill).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) });

        column![name, rows].spacing(14).padding(18).width(Length::Fill).into()
    }
}
