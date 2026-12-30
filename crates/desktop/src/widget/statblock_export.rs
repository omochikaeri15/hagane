use std::borrow::Cow;

use arboard::{Clipboard, ImageData};
use image::RgbaImage;
use iced::alignment::Horizontal;
use iced::widget::{button, column, pick_list, row};
use iced::{Background, Border, Color, Element, Length, Padding, Task, Theme};
use tracing::{error, warn};

use foundry::common::files::formats::SpriteSheet as CoreSpriteSheet;
use foundry::domains::settings::Settings;
use foundry::systems::loadout::{self, Action, Export};
use foundry::systems::statblock::{self, DetailsData, GraphData, StatblockData, TalentsData};

use crate::app::theme;
use crate::common::feedback::Slot;
use crate::common::SpriteSheet;

const BUTTON_WIDTH: f32 = 100.0;
const BUTTON_HEIGHT: f32 = 24.0;
const BUTTON_SPACING: f32 = 6.0;
const BUTTON_TEXT_SIZE: f32 = 12.0;
const BUTTON_RADIUS: f32 = 4.0;
const CARD_PADDING: Padding = Padding { top: 4.0, right: 6.0, bottom: 4.0, left: 6.0 };
const GENERATE_LABEL: &str = "Generate";
const FAILED_LABEL: &str = "Failed!";

pub(crate) const ACTIONS_WIDTH: f32 = BUTTON_WIDTH;
pub(crate) const ACTIONS_HEIGHT: f32 = BUTTON_HEIGHT * 2.0 + BUTTON_SPACING;

#[derive(Clone)]
pub enum JobResult {
    Copy(Result<RgbaImage, String>),
    Save(Result<(), String>),
}

pub(crate) fn copy_to_clipboard(clipboard: &mut Clipboard, image: &RgbaImage) -> Result<(), String> {
    let (width, height) = image.dimensions();
    let data = ImageData {
        width: width as usize,
        height: height as usize,
        bytes: Cow::Borrowed(image.as_raw()),
    };

    clipboard.set_image(data).map_err(|err| err.to_string())
}

#[derive(Clone)]
pub enum Message {
    Clicked(Action),
    Finished(JobResult),
    CopyFeedbackExpired,
    SaveFeedbackExpired,
    Picked(Action),
    Formatted(Export),
    Generate,
    GeneratedExpired,
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Clicked(action) => write!(f, "Clicked({:?})", action),
            Self::Finished(_) => write!(f, "Finished"),
            Self::CopyFeedbackExpired => write!(f, "CopyFeedbackExpired"),
            Self::SaveFeedbackExpired => write!(f, "SaveFeedbackExpired"),
            Self::Picked(action) => write!(f, "Picked({:?})", action),
            Self::Formatted(format) => write!(f, "Formatted({:?})", format),
            Self::Generate => write!(f, "Generate"),
            Self::GeneratedExpired => write!(f, "GeneratedExpired"),
        }
    }
}

type Draw = Box<dyn FnOnce() -> Result<RgbaImage, String> + Send>;
type Save = Box<dyn FnOnce(&RgbaImage) -> Result<(), String> + Send>;

pub(crate) struct Work {
    pub(crate) draw: Draw,
    pub(crate) save: Save,
}

pub(crate) struct Request {
    ready: bool,
    work: Work,
}

pub(crate) struct Written {
    pub(crate) body: String,
    pub(crate) file: String,
}

pub(crate) enum Output {
    Image(Request),
    Text(Written),
}

fn layers(sheets: &[SpriteSheet]) -> Vec<CoreSpriteSheet> {
    sheets.iter().map(|sheet| sheet.core.clone()).collect()
}

fn settled(sheets: &[SpriteSheet]) -> bool {
    sheets.iter().all(SpriteSheet::is_settled)
}

impl Request {
    pub(crate) fn statblock(data: StatblockData, sheets: &[SpriteSheet], settings: &Settings) -> Self {
        let is_cat = data.is_cat;
        let id_str = data.id_str.clone();
        let top_value = data.top_value.clone();
        let layers = layers(sheets);
        let priority = settings.general.language_priority.clone();

        Self {
            ready: settled(sheets),
            work: Work {
                draw: Box::new(move || statblock::build_statblock_image(&priority, &layers, data, &statblock::Fonts::embedded())),
                save: Box::new(move |image| statblock::save_to_disk(image, is_cat, &id_str, &top_value).map(|_| ())),
            },
        }
    }

    pub(crate) fn talents(data: TalentsData, sheets: &[SpriteSheet], coins: &[SpriteSheet], settings: &Settings) -> Self {
        let name = data.file_name();
        let (layers, coin_layers) = (layers(sheets), layers(coins));
        let priority = settings.general.language_priority.clone();

        Self {
            ready: settled(sheets) && settled(coins),
            work: Work {
                draw: Box::new(move || statblock::build_talents_image(&priority, &layers, &coin_layers, &data, &statblock::PageFonts::embedded())),
                save: Box::new(move |image| statblock::save_page_to_disk(image, &name).map(|_| ())),
            },
        }
    }

    pub(crate) fn graph(data: GraphData, sheets: &[SpriteSheet], settings: &Settings) -> Self {
        let name = data.file_name();
        let layers = layers(sheets);
        let priority = settings.general.language_priority.clone();

        Self {
            ready: settled(sheets),
            work: Work {
                draw: Box::new(move || statblock::build_graph_image(&priority, &layers, &data, &statblock::PageFonts::embedded())),
                save: Box::new(move |image| statblock::save_page_to_disk(image, &name).map(|_| ())),
            },
        }
    }

    pub(crate) fn details(data: DetailsData, settings: &Settings) -> Self {
        let name = data.file_name();
        let priority = settings.general.language_priority.clone();

        Self {
            ready: true,
            work: Work {
                draw: Box::new(move || statblock::build_details_image(&priority, &data, &statblock::PageFonts::embedded())),
                save: Box::new(move |image| statblock::save_page_to_disk(image, &name).map(|_| ())),
            },
        }
    }
}

pub(crate) struct State {
    kind: &'static str,
    pending: Option<Action>,
    clipboard: Option<Clipboard>,
    copy_feedback: Slot<bool>,
    save_feedback: Slot<bool>,
    generating: bool,
    action: Action,
    format: Export,
    generated: Slot<(Action, bool)>,
}

impl State {
    pub(crate) fn new(kind: &'static str) -> Self {
        Self {
            kind,
            pending: None,
            clipboard: None,
            copy_feedback: Slot::default(),
            save_feedback: Slot::default(),
            generating: false,
            action: Action::default(),
            format: Export::default(),
            generated: Slot::default(),
        }
    }

    pub(crate) fn choice(&self) -> (Action, Export) {
        (self.action, self.format)
    }

    pub(crate) fn choose(&mut self, action: Action, format: Export) {
        self.action = action;
        self.format = format;
    }

    pub(crate) fn update_output(&mut self, message: Message, produce: impl FnOnce(Export) -> Option<Output>) -> Task<Message> {
        let format = self.format;

        self.handle(message, |held, action| match produce(format) {
            Some(Output::Image(request)) => held.start(action, request),
            Some(Output::Text(written)) => held.write(action, written),
            None => Task::none(),
        })
    }

    pub(crate) fn update_work(&mut self, message: Message, work: impl FnOnce() -> Option<Work>) -> Task<Message> {
        self.handle(message, |held, action| work().map_or_else(Task::none, |work| held.run(action, work)))
    }

    fn handle(&mut self, message: Message, clicked: impl FnOnce(&mut Self, Action) -> Task<Message>) -> Task<Message> {
        match message {
            Message::Clicked(action) => {
                self.generating = false;

                clicked(self, action)
            }
            Message::Generate => {
                let action = self.action;

                self.generating = true;

                clicked(self, action)
            }
            Message::Picked(action) => {
                self.action = action;
                Task::none()
            }
            Message::Formatted(format) => {
                self.format = format;
                Task::none()
            }
            Message::GeneratedExpired => {
                self.generated.expire();
                Task::none()
            }
            Message::Finished(job) => {
                self.pending = None;
                self.finish(job)
            }
            Message::CopyFeedbackExpired => {
                self.copy_feedback.expire();
                Task::none()
            }
            Message::SaveFeedbackExpired => {
                self.save_feedback.expire();
                Task::none()
            }
        }
    }

    fn start(&mut self, action: Action, request: Request) -> Task<Message> {
        if self.pending.is_some() {
            return Task::none();
        }

        if !request.ready {
            warn!("{} image export blocked, sprite sheets are still loading", self.kind);
            return self.reject(action);
        }

        self.run(action, request.work)
    }

    fn run(&mut self, action: Action, work: Work) -> Task<Message> {
        if self.pending.is_some() {
            return Task::none();
        }

        let kind = self.kind;

        self.pending = Some(action);

        Task::perform(async move {
            let build_result = (work.draw)();

            match action {
                Action::Copy => JobResult::Copy(build_result),
                Action::File => {
                    let result = build_result.and_then(|image| (work.save)(&image));
                    if let Err(err) = &result {
                        error!("{kind} image save failed: {err}");
                    }
                    JobResult::Save(result)
                }
            }
        }, Message::Finished)
    }

    fn write(&mut self, action: Action, written: Written) -> Task<Message> {
        if self.pending.is_some() {
            return Task::none();
        }

        let kind = self.kind;

        match action {
            Action::Copy => {
                let result = self
                    .ensure_clipboard()
                    .map_or_else(|| Err("Clipboard unavailable".to_string()), |clipboard| clipboard.set_text(written.body).map_err(|err| err.to_string()));

                if let Err(err) = &result {
                    error!("{kind} text copy failed: {err}");
                }

                self.settle(Action::Copy, result.is_ok())
            }
            Action::File => {
                self.pending = Some(Action::File);

                Task::perform(
                    smol::unblock(move || {
                        loadout::save(&written.body, &written.file).map(|_| ()).inspect_err(|err| error!("{kind} text export failed: {err}"))
                    }),
                    |result| Message::Finished(JobResult::Save(result)),
                )
            }
        }
    }

    fn settle(&mut self, action: Action, passed: bool) -> Task<Message> {
        if self.generating {
            return self.generated.set((action, passed), Message::GeneratedExpired);
        }

        match action {
            Action::Copy => self.copy_feedback.set(passed, Message::CopyFeedbackExpired),
            Action::File => self.save_feedback.set(passed, Message::SaveFeedbackExpired),
        }
    }

    fn reject(&mut self, action: Action) -> Task<Message> {
        self.settle(action, false)
    }

    fn finish(&mut self, job: JobResult) -> Task<Message> {
        let kind = self.kind;

        match job {
            JobResult::Copy(Ok(image)) => {
                let result = self
                    .ensure_clipboard()
                    .map_or_else(|| Err("Clipboard unavailable".to_string()), |clipboard| copy_to_clipboard(clipboard, &image));
                if let Err(err) = &result {
                    error!("{kind} statblock copy failed: {err}");
                }
                self.settle(Action::Copy, result.is_ok())
            }
            JobResult::Copy(Err(err)) => {
                error!("{kind} statblock export failed: {err}");
                self.settle(Action::Copy, false)
            }
            JobResult::Save(result) => self.settle(Action::File, result.is_ok()),
        }
    }

    fn ensure_clipboard(&mut self) -> Option<&mut Clipboard> {
        if self.clipboard.is_none() {
            match Clipboard::new() {
                Ok(clipboard) => self.clipboard = Some(clipboard),
                Err(err) => error!("Failed to open system clipboard: {err}"),
            }
        }
        self.clipboard.as_mut()
    }

    pub(crate) fn view(&self) -> Element<'_, Message> {
        let [copy, save] = self.buttons();

        column![copy, save].spacing(BUTTON_SPACING).align_x(Horizontal::Center).into()
    }

    pub(crate) fn view_row(&self) -> Element<'_, Message> {
        let [copy, save] = self.buttons();

        row![copy, save].spacing(BUTTON_SPACING).into()
    }

    pub(crate) fn view_picked(&self, offered: &'static [Export]) -> Element<'_, Message> {
        column![self.action_card(), self.format_card(offered), self.generate_button()].spacing(BUTTON_SPACING).align_x(Horizontal::Center).into()
    }

    fn generate_button(&self) -> Element<'_, Message> {
        let ended = self.generated.get().copied();
        let ran = self.pending.or(ended.map(|(action, _)| action)).unwrap_or(self.action);
        let (busy_label, success) = match ran {
            Action::Copy => ("Copying...", "Copied!"),
            Action::File => ("Exporting...", "Exported!"),
        };
        let busy = self.pending.is_some();
        let feedback = ended.map(|(_, passed)| passed);

        self.action_button(feedback_label(busy, feedback, GENERATE_LABEL, busy_label, success), busy, feedback, Message::Generate)
    }

    fn action_card(&self) -> Element<'_, Message> {
        pick_list(Action::ALL, Some(self.action), Message::Picked)
            .width(Length::Fixed(BUTTON_WIDTH))
            .text_size(BUTTON_TEXT_SIZE)
            .padding(CARD_PADDING)
            .style(theme::combo_box)
            .menu_style(theme::combo_box_menu)
            .into()
    }

    fn format_card(&self, offered: &'static [Export]) -> Element<'_, Message> {
        pick_list(offered, Some(self.format), Message::Formatted)
            .width(Length::Fixed(BUTTON_WIDTH))
            .text_size(BUTTON_TEXT_SIZE)
            .padding(CARD_PADDING)
            .style(theme::combo_box)
            .menu_style(theme::combo_box_menu)
            .into()
    }

    fn buttons(&self) -> [Element<'_, Message>; 2] {
        let copy_busy = self.pending == Some(Action::Copy);
        let copy_feedback = self.copy_feedback.get().copied();
        let copy_label = feedback_label(copy_busy, copy_feedback, "Copy Image", "Copying...", "Copied!");

        let save_busy = self.pending == Some(Action::File);
        let save_feedback = self.save_feedback.get().copied();
        let save_label = feedback_label(save_busy, save_feedback, "Export Image", "Exporting...", "Exported!");

        [
            self.action_button(copy_label, copy_busy, copy_feedback, Message::Clicked(Action::Copy)),
            self.action_button(save_label, save_busy, save_feedback, Message::Clicked(Action::File)),
        ]
    }

    fn action_button(&self, label: String, busy: bool, feedback: Option<bool>, pressed: Message) -> Element<'_, Message> {
        button(
            theme::centered_text(label)
                .size(BUTTON_TEXT_SIZE)
                .width(Length::Fill)
                .height(Length::Fill)
        )
            .width(Length::Fixed(BUTTON_WIDTH))
            .height(Length::Fixed(BUTTON_HEIGHT))
            .padding(0)
            .on_press_maybe(self.pending.is_none().then_some(pressed))
            .style(move |theme: &Theme, _status| button::Style {
                background: Some(Background::Color(feedback_color(theme, busy, feedback))),
                text_color: Color::WHITE,
                border: Border::default().rounded(BUTTON_RADIUS),
                ..Default::default()
            })
            .into()
    }
}

fn feedback_label(busy: bool, feedback: Option<bool>, idle: &str, busy_label: &str, success: &str) -> String {
    if busy {
        return busy_label.to_string();
    }

    feedback.map_or_else(|| idle.to_string(), |ok| if ok { success.to_string() } else { FAILED_LABEL.to_string() })
}

fn feedback_color(theme: &Theme, busy: bool, feedback: Option<bool>) -> Color {
    let palette = theme.palette();

    if busy {
        return palette.warning;
    }

    feedback.map_or_else(|| palette.primary, |ok| if ok { palette.success } else { palette.danger })
}
