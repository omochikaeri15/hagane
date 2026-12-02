use std::fs;
use std::path::PathBuf;

use iced::widget::{column, container, row, text, text_editor, text_input};
use iced::{Alignment, Element, Length, Size, Task, Theme};

use foundry::domains::settings::CloudIdentity;

use crate::app::theme;
use crate::common::dialog;
use crate::common::feedback::Slot;
use crate::common::glyphs;
use crate::widget::popup;

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Cloud, Size::new(650.0, 470.0));
const LABEL_WIDTH: f32 = 100.0;
const NOTE: &str = "Only needed to export a patch that bundles the game's downloads\nKept on this computer, never shared";

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Open,
    KeyPairChanged(String),
    ServerChanged(String),
    KeyAction(text_editor::Action),
    Import,
    ImportPicked(Option<PathBuf>),
    ImportExpired,
    DeleteRequested,
    DeleteExpired,
}

pub struct State {
    pub is_open: bool,
    popup: popup::State,
    identity: CloudIdentity,
    key: text_editor::Content,
    import_feedback: Slot<bool>,
    confirm_delete: Slot<()>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            is_open: false,
            popup: popup::State::default(),
            identity: CloudIdentity::default(),
            key: text_editor::Content::new(),
            import_feedback: Slot::default(),
            confirm_delete: Slot::default(),
        }
    }
}

impl State {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Open => {
                self.identity = CloudIdentity::load();
                self.key = text_editor::Content::with_text(&self.identity.private_key);
                self.is_open = true;
                Task::none()
            }
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                    self.confirm_delete.clear();
                }
                Task::none()
            }
            Message::KeyPairChanged(value) => {
                self.identity.key_pair_id = value;
                self.identity.save();
                Task::none()
            }
            Message::ServerChanged(value) => {
                self.identity.server_url = value;
                self.identity.save();
                Task::none()
            }
            Message::KeyAction(action) => {
                let is_edit = action.is_edit();
                self.key.perform(action);

                if is_edit {
                    self.identity.private_key = self.key.text();
                    self.identity.save();
                }
                Task::none()
            }
            Message::Import => Task::perform(dialog::file("PEM", &["pem", "key", "txt"]), Message::ImportPicked),
            Message::ImportPicked(None) => Task::none(),
            Message::ImportPicked(Some(path)) => {
                let loaded = fs::read_to_string(&path).ok().filter(|content| content.contains("PRIVATE KEY"));
                let success = loaded.is_some();

                if let Some(content) = loaded {
                    self.key = text_editor::Content::with_text(content.trim());
                    self.identity.private_key = self.key.text();
                    self.identity.save();
                }

                self.import_feedback.set(success, Message::ImportExpired)
            }
            Message::ImportExpired => {
                self.import_feedback.expire();
                Task::none()
            }
            Message::DeleteRequested => {
                if !self.confirm_delete.is_set() {
                    return self.confirm_delete.set((), Message::DeleteExpired);
                }

                self.identity = CloudIdentity::default();
                self.key = text_editor::Content::new();
                self.identity.save();
                self.confirm_delete.clear();
                Task::none()
            }
            Message::DeleteExpired => {
                self.confirm_delete.expire();
                Task::none()
            }
        }
    }

    pub fn view<'a>(&'a self, window: Size) -> Element<'a, Message> {
        self.popup.view("Manage Cloud", POPUP, window, Message::Popup, move || self.content_view(), None)
    }

    fn content_view<'a>(&'a self) -> Element<'a, Message> {
        let import_label = match self.import_feedback.get().copied() {
            Some(true) => "Loaded!",
            Some(false) => "Failed!",
            None => "Load Key",
        };

        let actions = row![
            theme::sized_button(import_label, theme::POPUP_ACTION_BUTTON_WIDTH, theme::feedback_button_style(self.import_feedback.get().copied())).on_press(Message::Import),
            theme::sized_button(self.confirm_delete.confirm_label("Delete"), theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button).on_press(Message::DeleteRequested),
        ]
        .spacing(10);

        let field = |label: &'a str, value: &'a str, on_input: fn(String) -> Message, index: usize| {
            container(
                row![
                    theme::table_cell_text(label, Length::Fixed(LABEL_WIDTH)),
                    text_input(label, value).on_input(on_input).size(12).width(Length::Fill).style(theme::rounded_input),
                ]
                .spacing(15)
                .align_y(Alignment::Center),
            )
            .style(move |theme: &Theme| theme::zebra_table_row(theme, index))
            .padding([6, 10])
            .width(Length::Fill)
        };

        let key = text_editor(&self.key)
            .placeholder("-----BEGIN PRIVATE KEY-----")
            .on_action(Message::KeyAction)
            .font(glyphs::mono())
            .size(12)
            .padding(8)
            .height(Length::Fill)
            .style(theme::rounded_editor);

        column![
            actions,
            text(NOTE).size(12),
            column![
                field("Key Pair ID", &self.identity.key_pair_id, Message::KeyPairChanged, 0),
                field("Server URL", &self.identity.server_url, Message::ServerChanged, 1),
            ]
            .width(Length::Fill),
            key,
        ]
        .spacing(15)
        .padding(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .into()
    }
}
