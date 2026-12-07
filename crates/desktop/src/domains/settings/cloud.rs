use std::fs;
use std::path::{Path, PathBuf};

use iced::widget::{column, container, row, text_editor, text_input};
use iced::{Alignment, Background, Color, Element, Length, Size, Task, Theme};

use foundry::domains::settings::CloudIdentity;

use crate::app::theme;
use crate::common::dialog;
use crate::common::feedback::Slot;
use crate::common::glyphs;
use crate::widget::popup;

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Cloud, Size::new(650.0, 430.0));
const LABEL_WIDTH: f32 = 100.0;
const FILE: &str = "cloud.json";
const VALID: Color = Color::from_rgb8(30, 80, 40);
const INVALID: Color = Color::from_rgb8(120, 30, 30);
const KEY_PAIR: usize = 0;
const PRIVATE_KEY: usize = 1;
const SERVER: usize = 2;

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
    Export,
    ExportExpired,
    Validate,
    DeleteRequested,
    ConfirmExpired,
}

pub struct State {
    pub is_open: bool,
    popup: popup::State,
    identity: CloudIdentity,
    key: text_editor::Content,
    validation_status: Option<[bool; 3]>,
    import_feedback: Slot<bool>,
    export_feedback: Slot<bool>,
    confirm_delete: Slot<()>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            is_open: false,
            popup: popup::State::default(),
            identity: CloudIdentity::default(),
            key: text_editor::Content::new(),
            validation_status: None,
            import_feedback: Slot::default(),
            export_feedback: Slot::default(),
            confirm_delete: Slot::default(),
        }
    }
}

impl State {
    fn adopt(&mut self, identity: CloudIdentity) {
        self.key = text_editor::Content::with_text(&identity.private_key);
        self.identity = identity;
        self.validation_status = None;
    }

    fn tint(&self, field: usize) -> Option<Background> {
        self.validation_status.map(|valid| if valid[field] { VALID.into() } else { INVALID.into() })
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Open => {
                self.adopt(CloudIdentity::load());
                self.is_open = true;
                popup::raise(POPUP.kind());
                Task::none()
            }
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                    self.validation_status = None;
                    self.confirm_delete.clear();
                }
                Task::none()
            }
            Message::KeyPairChanged(value) => {
                self.identity.key_pair_id = value;
                self.validation_status = None;
                self.identity.save();
                Task::none()
            }
            Message::ServerChanged(value) => {
                self.identity.server_url = value;
                self.validation_status = None;
                self.identity.save();
                Task::none()
            }
            Message::KeyAction(action) => {
                let is_edit = action.is_edit();
                self.key.perform(action);

                if is_edit {
                    self.identity.private_key = self.key.text();
                    self.validation_status = None;
                    self.identity.save();
                }
                Task::none()
            }
            Message::Import => Task::perform(dialog::file("JSON", &["json"]), Message::ImportPicked),
            Message::ImportPicked(None) => Task::none(),
            Message::ImportPicked(Some(path)) => {
                let loaded = fs::read_to_string(&path)
                    .ok()
                    .and_then(|data| serde_json::from_str::<CloudIdentity>(&data).ok())
                    .filter(|parsed| *parsed != CloudIdentity::default());
                let success = loaded.is_some();

                if let Some(parsed) = loaded {
                    self.adopt(parsed);
                    self.identity.save();
                }

                self.import_feedback.set(success, Message::ImportExpired)
            }
            Message::ImportExpired => {
                self.import_feedback.expire();
                Task::none()
            }
            Message::Export => {
                let export_dir = Path::new("exports");
                let _ = fs::create_dir_all(export_dir);
                let success = serde_json::to_string_pretty(&self.identity).ok().is_some_and(|json| fs::write(export_dir.join(FILE), json).is_ok());
                self.export_feedback.set(success, Message::ExportExpired)
            }
            Message::ExportExpired => {
                self.export_feedback.expire();
                Task::none()
            }
            Message::Validate => {
                self.validation_status = Some(self.identity.validate());
                Task::none()
            }
            Message::DeleteRequested => {
                if !self.confirm_delete.is_set() {
                    return self.confirm_delete.set((), Message::ConfirmExpired);
                }

                self.adopt(CloudIdentity::default());
                self.identity.save();
                self.confirm_delete.clear();
                Task::none()
            }
            Message::ConfirmExpired => {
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
            None => "Load Cloud",
        };

        let export_label = match self.export_feedback.get().copied() {
            Some(true) => "Exported!",
            Some(false) => "Failed!",
            None => "Export Cloud",
        };

        let delete_label = self.confirm_delete.confirm_label("Delete Cloud");

        let actions = row![
            theme::sized_button(import_label, theme::POPUP_ACTION_BUTTON_WIDTH, theme::feedback_button_style(self.import_feedback.get().copied())).on_press(Message::Import),
            theme::sized_button(export_label, theme::POPUP_ACTION_BUTTON_WIDTH, theme::feedback_button_style(self.export_feedback.get().copied())).on_press(Message::Export),
            theme::sized_button("Validate Cloud", theme::POPUP_ACTION_BUTTON_WIDTH, theme::primary_button).on_press(Message::Validate),
            theme::sized_button(delete_label, theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button).on_press(Message::DeleteRequested),
        ]
        .spacing(10);

        let field = |label: &'a str, value: &'a str, on_input: fn(String) -> Message, index: usize, tint: Option<Background>| {
            let input = text_input(label, value).on_input(on_input).size(12).width(Length::Fill).style(move |theme: &Theme, status| {
                let mut style = theme::rounded_input(theme, status);

                if let Some(tint) = tint {
                    style.background = tint;
                }

                style
            });

            container(row![theme::table_cell_text(label, Length::Fixed(LABEL_WIDTH)), input].spacing(15).align_y(Alignment::Center))
                .style(move |theme: &Theme| theme::zebra_table_row(theme, index))
                .padding([6, 10])
                .width(Length::Fill)
        };

        let key_tint = self.tint(PRIVATE_KEY);
        let key = text_editor(&self.key)
            .placeholder("Private Key")
            .on_action(Message::KeyAction)
            .font(glyphs::mono())
            .size(12)
            .padding(8)
            .height(Length::Fill)
            .style(move |theme: &Theme, status| {
                let mut style = theme::rounded_editor(theme, status);

                if let Some(tint) = key_tint {
                    style.background = tint;
                }

                style
            });

        column![
            actions,
            column![
                field("Key Pair ID", &self.identity.key_pair_id, Message::KeyPairChanged, 0, self.tint(KEY_PAIR)),
                field("Server URL", &self.identity.server_url, Message::ServerChanged, 1, self.tint(SERVER)),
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
