use iced::widget::{column, text};
use iced::{Element, Length, Size};

use crate::widget::{entry_row, hover_hint, popup, toggle_row};

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::SeedtrackOptions, Size::new(420.0, 220.0));
const FUTURE_HINT: &str = "0";
const NATIVE_NOTE: &str = "This banner already has a 100% Uber Rare";

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Length(String),
    Force(bool),
    Future(String),
}

pub(super) struct Force {
    pub(super) on: bool,
    pub(super) native: bool,
    pub(super) available: bool,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) is_open: bool,
    popup: popup::State,
}

impl State {
    pub(super) fn open(&mut self) {
        self.is_open = true;
        popup::raise(POPUP.kind());
    }

    pub(super) fn update(&mut self, message: Message) -> Option<Message> {
        let Message::Popup(msg) = message else {
            return Some(message);
        };

        if self.popup.update(msg, POPUP) {
            self.is_open = false;
        }

        None
    }

    pub(super) fn view<'a>(&'a self, window: Size, length: &'a str, hint: &'a str, future: &'a str, force: Force) -> Element<'a, Message> {
        self.popup.view("Seedtrack Options", POPUP, window, Message::Popup, move || Self::content(length, hint, future, &force), None)
    }

    fn content<'a>(length: &'a str, hint: &'a str, future: &'a str, force: &Force) -> Element<'a, Message> {
        let editable = force.available && !force.native;
        let forced = toggle_row(force.on || force.native, text("Force 100% Uber Rare"), editable.then_some(Message::Force));
        let forced = if force.native { hover_hint(forced, NATIVE_NOTE) } else { forced };

        column![entry_row("Track Length", hint, length, Message::Length), entry_row("Add Future Ubers", FUTURE_HINT, future, Message::Future), forced]
            .spacing(14)
            .padding(16)
            .width(Length::Fill)
            .into()
    }
}
