use std::fs;
use std::mem;
use std::path::{Path, PathBuf};

use iced::widget::{column, container, pick_list, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length, Size, Task, Theme};

use emulator::runtime::VERSION;
use foundry::common::region::Region;
use foundry::domains::seedtrack::{self, versions, Account};

use crate::app::theme;
use crate::common::dialog;
use crate::common::feedback::Slot;
use crate::domains::seedtrack::{refusal, Area, Refusal, AREAS, FOREIGN_NOTE};
use crate::widget::{hover_hint, popup, smooth_scroll};

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Account, Size::new(700.0, 340.0));
const LABEL_WIDTH: f32 = 110.0;
const VERSION_WIDTH: f32 = 90.0;
const SCARCE: &str = "Insufficient game data!";
const VERSION_HINT: &str = "X.Y.Z";
const AREA_WIDTH: f32 = 160.0;

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    CodeChanged(String),
    PasswordChanged(String),
    Import,
    ImportPicked(Option<PathBuf>),
    ImportExpired,
    Export,
    ExportExpired,
    Create,
    CreateExpired,
    Created(bool),
    Validate,
    Validated(Result<(), Option<Refusal>>),
    VersionTyped(String),
    VersionRetry,
    DeleteRequested,
    ConfirmExpired,
    Region(Area),
}

pub struct State {
    pub is_open: bool,
    popup: popup::State,
    account: Account,
    creatable: bool,
    checked: (Option<bool>, Option<bool>),
    working: bool,
    asked: Option<String>,
    foreign: bool,
    region: Region,
    import_feedback: Slot<bool>,
    export_feedback: Slot<bool>,
    confirm_create: Slot<()>,
    confirm_delete: Slot<()>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            is_open: false,
            popup: popup::State::default(),
            account: Account::default(),
            creatable: false,
            checked: (None, None),
            working: false,
            asked: None,
            foreign: false,
            region: Region::En,
            import_feedback: Slot::default(),
            export_feedback: Slot::default(),
            confirm_create: Slot::default(),
            confirm_delete: Slot::default(),
        }
    }
}

pub(crate) fn digits(typed: &str) -> String {
    typed.chars().filter(|glyph| glyph.is_ascii_digit() || *glyph == '.').collect()
}

impl State {
    pub fn open(&mut self, creatable: bool, region: Region) {
        self.creatable = creatable;
        self.pick(region);
        self.is_open = true;
    }

    fn pick(&mut self, region: Region) {
        self.region = region;
        self.account = Account::load(region);
        self.checked = (None, None);
        self.asked = None;
        self.foreign = false;
        self.confirm_create.clear();
        self.confirm_delete.clear();
    }

    fn edited(&mut self) {
        self.checked = (None, None);
        self.foreign = false;
        self.account.save(self.region);
    }

    fn validate(&mut self) -> Task<Message> {
        let (code, password) = self.account.shape();

        if !(code && password) {
            self.checked = ((!code).then_some(false), (!password).then_some(false));
            return Task::none();
        }

        self.checked = (None, None);
        self.working = true;

        let account = self.account.clone();
        let region = self.region;

        Task::perform(
            smol::unblock(move || seedtrack::check(&account, region, VERSION).map(|_| ()).map_err(|failure| refusal(&failure))),
            Message::Validated,
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                    self.checked = (None, None);
                }
                Task::none()
            }
            Message::CodeChanged(value) => {
                self.account.code = value;
                self.account = mem::take(&mut self.account).cleaned();
                self.edited();
                Task::none()
            }
            Message::PasswordChanged(value) => {
                self.account.password = value;
                self.account = mem::take(&mut self.account).cleaned();
                self.edited();
                Task::none()
            }
            Message::Import => Task::perform(dialog::file("JSON", &["json"]), Message::ImportPicked),
            Message::ImportPicked(None) => Task::none(),
            Message::ImportPicked(Some(path)) => {
                let parsed = fs::read_to_string(&path).ok().and_then(|data| serde_json::from_str::<Account>(&data).ok());
                let success = parsed.is_some();

                if let Some(account) = parsed {
                    self.account = account.cleaned();
                    self.edited();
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
                let name = format!("account_{}.json", Area(self.region).to_string().to_lowercase());
                let success = serde_json::to_string_pretty(&self.account).ok().is_some_and(|json| fs::write(export_dir.join(name), json).is_ok());

                self.export_feedback.set(success, Message::ExportExpired)
            }
            Message::ExportExpired => {
                self.export_feedback.expire();
                Task::none()
            }
            Message::Create => {
                if !self.creatable || self.working {
                    return Task::none();
                }

                if !self.account.is_empty() && !self.confirm_create.is_set() {
                    return self.confirm_create.set((), Message::CreateExpired);
                }

                self.confirm_create.clear();
                self.working = true;

                let region = self.region;

                Task::perform(
                    smol::unblock(move || {
                        Account::create().map(|account| {
                            let created = !account.is_empty();
                            account.save(region);
                            created
                        })
                    }),
                    |made| Message::Created(made.unwrap_or(false)),
                )
            }
            Message::CreateExpired => {
                self.confirm_create.expire();
                Task::none()
            }
            Message::Created(made) => {
                self.working = false;

                if made {
                    self.account = Account::load(self.region);
                    self.checked = (None, None);
                }

                Task::none()
            }
            Message::Validate => {
                if self.working {
                    return Task::none();
                }

                self.validate()
            }
            Message::Validated(result) => {
                self.working = false;

                self.foreign = result == Err(Some(Refusal::Foreign));

                match result {
                    Ok(()) => {
                        self.checked = (Some(true), Some(true));
                        self.asked = None;
                    }
                    Err(Some(refused)) => {
                        self.checked = (Some(false), Some(false));

                        if refused == Refusal::Version {
                            self.asked.get_or_insert_with(String::new);
                        } else {
                            self.asked = None;
                        }
                    }
                    Err(None) => self.checked = (None, None),
                }

                Task::none()
            }
            Message::VersionTyped(typed) => {
                self.asked = Some(digits(&typed));
                Task::none()
            }
            Message::VersionRetry => {
                let typed = self.asked.clone().unwrap_or_default();

                if !versions::set(self.region, &typed) {
                    return Task::none();
                }

                self.validate()
            }
            Message::DeleteRequested => {
                if self.confirm_delete.is_set() {
                    self.account = Account::default();
                    self.edited();
                    self.asked = None;
                    self.confirm_delete.clear();
                    Task::none()
                } else {
                    self.confirm_delete.set((), Message::ConfirmExpired)
                }
            }
            Message::ConfirmExpired => {
                self.confirm_delete.expire();
                Task::none()
            }
            Message::Region(area) => {
                if !self.working {
                    self.pick(area.0);
                }

                Task::none()
            }
        }
    }

    pub fn view<'a>(&'a self, window: Size) -> Element<'a, Message> {
        self.popup.view("Manage Seedtrack Account", POPUP, window, Message::Popup, move || self.content_view(), None)
    }

    fn field<'a>(&'a self, valid: Option<bool>, input: text_input::TextInput<'a, Message>) -> text_input::TextInput<'a, Message> {
        input.size(12).width(Length::Fill).style(move |theme: &Theme, status| {
            let mut style = theme::rounded_input(theme, status);

            if let Some(valid) = valid {
                style.background = if valid { Color::from_rgb8(30, 80, 40).into() } else { Color::from_rgb8(120, 30, 30).into() };
            }

            style
        })
    }

    fn content_view<'a>(&'a self) -> Element<'a, Message> {
        let import_label = match self.import_feedback.get().copied() {
            Some(true) => "Loaded!",
            Some(false) => "Failed!",
            None => "Load\nAccount",
        };

        let export_label = match self.export_feedback.get().copied() {
            Some(true) => "Exported!",
            Some(false) => "Failed!",
            None => "Export Account",
        };

        let create = theme::sized_button(self.confirm_create.confirm_label("Create Account"), theme::POPUP_ACTION_BUTTON_WIDTH, theme::primary_button)
            .on_press_maybe((self.creatable && !self.working).then_some(Message::Create));

        let create: Element<'a, Message> = if self.creatable { create.into() } else { hover_hint(create, SCARCE) };

        let actions = row![
            theme::sized_button(import_label, theme::POPUP_ACTION_BUTTON_WIDTH, theme::feedback_button_style(self.import_feedback.get().copied())).on_press(Message::Import),
            theme::sized_button(export_label, theme::POPUP_ACTION_BUTTON_WIDTH, theme::feedback_button_style(self.export_feedback.get().copied())).on_press(Message::Export),
            create,
            theme::sized_button("Validate Account", theme::POPUP_ACTION_BUTTON_WIDTH, theme::primary_button).on_press_maybe((!self.working).then_some(Message::Validate)),
            theme::sized_button(self.confirm_delete.confirm_label("Delete Account"), theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button).on_press(Message::DeleteRequested),
        ]
        .spacing(10);

        let (code_valid, password_valid) = self.checked;

        let grid = column![
            container(
                row![
                    theme::table_cell_text("Account Code", Length::Fixed(LABEL_WIDTH)),
                    self.field(code_valid, text_input("Account Code", &self.account.code).on_input(Message::CodeChanged)),
                ]
                .spacing(15)
                .align_y(Alignment::Center),
            )
            .style(|theme: &Theme| theme::zebra_table_row(theme, 0))
            .padding([6, 10])
            .width(Length::Fill),
            container(
                row![
                    theme::table_cell_text("Password", Length::Fixed(LABEL_WIDTH)),
                    self.field(password_valid, text_input("Password", &self.account.password).secure(true).on_input(Message::PasswordChanged)),
                ]
                .spacing(15)
                .align_y(Alignment::Center),
            )
            .style(|theme: &Theme| theme::zebra_table_row(theme, 1))
            .padding([6, 10])
            .width(Length::Fill),
        ]
        .width(Length::Fill);

        let area = pick_list(AREAS, Some(Area(self.region)), Message::Region).width(Length::Fixed(AREA_WIDTH)).style(theme::combo_box).menu_style(theme::combo_box_menu);
        let mut content = column![area, actions, grid].spacing(15).padding(20).width(Length::Fill).align_x(Alignment::Center);

        if self.foreign {
            content = content.push(text(FOREIGN_NOTE).size(13).style(|theme: &Theme| text::Style { color: Some(theme.palette().danger) }));
        }

        if let Some(typed) = &self.asked {
            content = content.push(
                row![
                    text("Game Version").size(13),
                    text_input(VERSION_HINT, typed).on_input(Message::VersionTyped).on_submit(Message::VersionRetry).size(12).width(Length::Fixed(VERSION_WIDTH)).style(theme::rounded_input),
                    theme::sized_button("Retry", theme::POPUP_ACTION_BUTTON_WIDTH, theme::primary_button).on_press_maybe((!self.working).then_some(Message::VersionRetry)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }

        container(smooth_scroll(scrollable(content))).width(Length::Fill).height(Length::Fill).into()
    }
}
