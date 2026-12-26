use std::path::{Path, PathBuf};

use iced::widget::image::Handle;
use iced::widget::{button, column, container, text_input, Image};
use iced::{Alignment, ContentFit, Element, Length, Size, Task};
use image::RgbaImage;
use tracing::warn;

use foundry::domains::mods;
use foundry::systems::editor::nameplate::{self, Placed};
use foundry::systems::editor::plans::{Mount, Scope};
use foundry::systems::editor::SEPARATOR;
use foundry::Vfs;

use crate::app::{theme, Page};
use crate::common::feedback::{Slot, CONFIRM_LABEL, FAILURE_LABEL};
use crate::widget::popup;

pub(super) use foundry::systems::editor::nameplate::Kind;

const SIZE: Size = Size::new(580.0, 300.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Nameplate, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const BUTTON_SIZE: f32 = 15.0;
const BUTTON_PADDING: f32 = 10.0;
const INPUT_SIZE: f32 = 15.0;
const PLATE_SCALE: f32 = 2.0;
const PLATE_INSET: f32 = 10.0;

const INPUT_HINT: &str = "Type a name";
const GENERATE_LABEL: &str = "Generate";
const GENERATED_LABEL: &str = "Generated!";

pub(super) fn kind() -> popup::Kind {
    POPUP.kind()
}

#[derive(Clone)]
pub(super) struct Brief {
    pub(super) kind: Kind,
    pub(super) page: Page,
    pub(super) name: String,
}

#[derive(Clone, Debug)]
pub struct Place {
    file: String,
    target_mod: Option<String>,
    game: Option<PathBuf>,
}

impl Place {
    fn taken(&self, vfs: &Vfs) -> bool {
        self.target_mod.as_deref().is_none_or(|target| mods::find(vfs, target, Path::new(&self.file)).is_some())
    }
}

#[derive(Clone)]
pub(super) struct Plan {
    brief: Brief,
    place: Place,
    heading: String,
}

impl Plan {
    fn title(&self) -> String {
        match self.brief.name.is_empty() {
            true => self.heading.clone(),
            false => [self.brief.name.as_str(), self.heading.as_str()].join(SEPARATOR),
        }
    }
}

pub(super) fn plan(brief: &Brief, scope: &Scope<'_>, mount: &Mount<'_>, heading: &str) -> Option<Plan> {
    let game = scope.present.filter(|_| mount.target.is_none());

    if mount.locked || (mount.target.is_none() && game.is_none()) {
        return None;
    }

    let place = Place { file: scope.name.to_owned(), target_mod: mount.target.map(str::to_owned), game: game.map(Path::to_path_buf) };

    Some(Plan { brief: brief.clone(), place, heading: heading.to_owned() })
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Typed(String),
    Generate,
    Finished(Option<(Place, Placed)>),
    ConfirmExpired,
    FailureExpired,
    GeneratedExpired,
}

struct Draft {
    plan: Plan,
    title: String,
    text: String,
    plate: Option<RgbaImage>,
    shown: Option<Handle>,
}

impl Draft {
    fn write(&mut self, typed: &str) {
        self.text = nameplate::accepted(self.plan.brief.kind, typed);
        self.plate = nameplate::draw(self.plan.brief.kind, &self.text);
        self.shown = self.plate.as_ref().map(|plate| Handle::from_rgba(plate.width(), plate.height(), plate.as_raw().clone()));
    }
}

#[derive(Default)]
pub(super) struct State {
    draft: Option<Box<Draft>>,
    frame: popup::State,
    confirm: Slot<()>,
    failed: Slot<()>,
    generated: Slot<()>,
}

impl State {
    pub(super) fn begin(&mut self, plan: Plan, nudge: usize) {
        self.close();
        self.frame = popup::cascaded(nudge);

        let mut draft = Draft { title: plan.title(), text: String::new(), plate: None, shown: None, plan };
        let name = draft.plan.brief.name.clone();

        draft.write(&name);
        self.draft = Some(Box::new(draft));
    }

    fn close(&mut self) {
        self.draft = None;
        self.reset();
    }

    fn reset(&mut self) {
        self.confirm.clear();
        self.failed.clear();
        self.generated.clear();
    }

    pub(super) fn drafting(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn raised(&self) -> u64 {
        self.frame.raised()
    }

    pub(super) fn follow(&mut self, active_mod: Option<&str>, unlocked: bool) {
        let moved = self.draft.as_ref().is_some_and(|draft| {
            let target = draft.plan.place.target_mod.as_deref();

            target != active_mod || (target.is_none() && !unlocked)
        });

        if moved {
            self.close();
        }
    }

    pub(super) fn update(&mut self, message: Message, vfs: &Vfs) -> Task<Message> {
        match message {
            Message::Popup(msg) => {
                if self.frame.update(msg, POPUP) {
                    self.close();
                }

                Task::none()
            }
            Message::Typed(typed) => {
                self.reset();

                if let Some(draft) = self.draft.as_mut() {
                    draft.write(&typed);
                }

                Task::none()
            }
            Message::Generate => {
                let Some((plate, kind, place)) = self
                    .draft
                    .as_ref()
                    .and_then(|draft| Some((draft.plate.clone()?, draft.plan.brief.kind, draft.plan.place.clone())))
                else {
                    return Task::none();
                };

                if place.taken(vfs) && !self.confirm.take(&()) {
                    return self.confirm.set((), Message::ConfirmExpired);
                }

                self.confirm.clear();

                let lone = nameplate::lone(vfs, kind, &place.file);

                let work = move || {
                    let bytes = nameplate::encode(&plate)?;

                    nameplate::save(place.target_mod.as_deref(), &place.file, place.game.as_deref(), &bytes, lone).map(|placed| (place, placed))
                };

                Task::perform(smol::unblock(work), Message::Finished)
            }
            Message::Finished(None) => {
                warn!("The nameplate could not be created from the text");
                self.generated.clear();

                self.failed.set((), Message::FailureExpired)
            }
            Message::Finished(Some((place, placed))) => {
                if let Some(target) = place.target_mod.as_deref() {
                    nameplate::index(vfs, target, &placed);
                }

                self.failed.clear();
                self.generated.set((), Message::GeneratedExpired)
            }
            Message::ConfirmExpired => {
                self.confirm.expire();

                Task::none()
            }
            Message::FailureExpired => {
                self.failed.expire();

                Task::none()
            }
            Message::GeneratedExpired => {
                self.generated.expire();

                Task::none()
            }
        }
    }

    pub(super) fn view(&self, window: Size, page: Page) -> Option<Element<'_, Message>> {
        let draft = self.draft.as_deref().filter(|draft| draft.plan.brief.page == page)?;

        Some(self.frame.view(&draft.title, POPUP, window, Message::Popup, move || self.body(draft), None))
    }

    fn body<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let (width, height) = (nameplate::WIDTH as f32 * PLATE_SCALE, nameplate::HEIGHT as f32 * PLATE_SCALE);

        let plate: Option<Element<'a, Message>> = draft.shown.as_ref().map(|shown| {
            Image::new(shown.clone()).width(Length::Fixed(width)).height(Length::Fixed(height)).content_fit(ContentFit::Fill).into()
        });

        let stage = container(plate)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(PLATE_INSET)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(theme::card_container_muted);

        let input = text_input(INPUT_HINT, &draft.text)
            .on_input(Message::Typed)
            .on_submit(Message::Generate)
            .size(INPUT_SIZE)
            .padding(BUTTON_PADDING)
            .width(Length::Fill)
            .style(theme::rounded_input);

        column![stage, input, self.generate_button(draft.plate.is_some())]
            .spacing(GAP)
            .padding(BODY_PADDING)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn generate_button<'a>(&self, lit: bool) -> Element<'a, Message> {
        let (label, style): (&str, theme::ButtonStyleFn) = match (self.failed.is_set(), self.confirm.is_set(), self.generated.is_set()) {
            (true, _, _) => (FAILURE_LABEL, theme::danger_button),
            (false, true, _) => (CONFIRM_LABEL, theme::danger_button),
            (false, false, true) => (GENERATED_LABEL, theme::success_button),
            (false, false, false) => (GENERATE_LABEL, theme::primary_button),
        };

        button(theme::button_label(label).size(BUTTON_SIZE))
            .width(Length::Fill)
            .padding(BUTTON_PADDING)
            .style(style)
            .on_press_maybe(lit.then_some(Message::Generate))
            .into()
    }
}
