use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use iced::widget::{button, column, container, pick_list, row, slider, text, text_input};
use iced::{Alignment, Element, Length, Size, Task, Theme};
use tracing::warn;

use foundry::domains::cat::animation as cat_animation;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::animation as enemy_animation;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::mods;
use foundry::systems::animation::MotionSet;
use foundry::systems::editor::plans::{Mount, Scope};
use foundry::systems::editor::portrait::{self, Tint};
use foundry::systems::editor::{self as core, SEPARATOR};
use foundry::Vfs;

use crate::app::{theme, Page};
use crate::common::feedback::{Slot, CONFIRM_LABEL, FAILURE_LABEL};
use crate::systems::animation::still;
use crate::widget::popup;

pub(super) use foundry::systems::editor::portrait::Style;

const SIZE: Size = Size::new(700.0, 580.0);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Portrait, SIZE);

const BODY_PADDING: f32 = 12.0;
const GAP: f32 = 8.0;
const BUTTON_SIZE: f32 = 15.0;
const BUTTON_PADDING: f32 = 10.0;

const ZOOM_TEXT: f32 = 14.0;
const ZOOM_INPUT_WIDTH: f32 = 58.0;
const ZOOM_STEP: f32 = 0.002;

const ZOOM_LABEL: &str = "Zoom:";
const ZOOM_UNIT: &str = "%";
const BARE_LABEL: &str = "No Tint";
const DARK_LABEL: &str = "No Glow";
const GLOW_LABEL: &str = "Yellow Glow";
const CREATE_LABEL: &str = "Create";
const CREATED_LABEL: &str = "Created!";

pub(super) fn kind() -> popup::Kind {
    POPUP.kind()
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Choice {
    label: &'static str,
    on: bool,
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    Cat(Option<u32>, usize),
    Enemy(Option<u32>),
}

impl Seen {
    pub(super) fn of(style: Style, focus: &core::Focus) -> Seen {
        match style {
            Style::Deploy(_) | Style::Banner(_) => Seen::Cat(focus.cat, focus.form),
            Style::Enemy => Seen::Enemy(focus.enemy),
        }
    }
}

pub(super) enum Turn {
    Stay,
    Close,
    Take(Plan),
}

pub(super) enum Actor {
    Cat(Box<CatEntry>),
    Enemy(Box<EnemyEntry>),
}

#[derive(Clone)]
pub(super) struct Sitter {
    pub(super) page: Page,
    pub(super) seen: Seen,
    pub(super) style: Style,
    pub(super) actor: Rc<Actor>,
}

impl Sitter {
    fn form(&self) -> usize {
        match self.style {
            Style::Deploy(form) | Style::Banner(form) => form,
            Style::Enemy => 0,
        }
    }

    fn name(&self) -> String {
        match self.actor.as_ref() {
            Actor::Cat(cat) => cat.display_name(self.form()),
            Actor::Enemy(enemy) => enemy.display_name(),
        }
    }

    fn set(&self, vfs: &Vfs) -> (String, MotionSet) {
        let (key, set) = match self.actor.as_ref() {
            Actor::Cat(cat) => (cat_animation::set_id(cat, self.form()), cat_animation::motions(cat, self.form(), vfs)),
            Actor::Enemy(enemy) => (enemy_animation::set_id(enemy), enemy_animation::motions(enemy, vfs)),
        };

        (key, portrait::poses(set))
    }

    fn related(&self, other: &Sitter) -> bool {
        match (self.actor.as_ref(), other.actor.as_ref()) {
            (Actor::Cat(held), Actor::Cat(next)) => held.id == next.id,
            (Actor::Enemy(held), Actor::Enemy(next)) => held.id == next.id,
            _ => false,
        }
    }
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
    sitter: Sitter,
    place: Place,
    heading: String,
}

impl Plan {
    fn title(&self) -> String {
        [self.sitter.name().as_str(), self.heading.as_str()].join(SEPARATOR)
    }
}

pub(super) fn plan(sitter: Sitter, scope: &Scope<'_>, mount: &Mount<'_>, heading: &str) -> Option<Plan> {
    let game = scope.present.filter(|_| mount.target.is_none());

    if mount.locked || (mount.target.is_none() && game.is_none()) {
        return None;
    }

    let place = Place { file: scope.name.to_owned(), target_mod: mount.target.map(str::to_owned), game: game.map(Path::to_path_buf) };

    Some(Plan { sitter, place, heading: heading.to_owned() })
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Still(still::Message),
    Create,
    Finished(Option<(Place, PathBuf)>),
    ConfirmExpired,
    FailureExpired,
    CreatedExpired,
}

struct Draft {
    plan: Plan,
    title: String,
    still: still::State,
}

#[derive(Default)]
pub(super) struct State {
    draft: Option<Box<Draft>>,
    next: Option<Box<Plan>>,
    serial: u64,
    frame: popup::State,
    confirm: Slot<()>,
    failed: Slot<()>,
    created: Slot<()>,
}

impl State {
    pub(super) fn begin(&mut self, plan: Plan, nudge: usize, vfs: &Vfs) -> Task<Message> {
        self.close();
        self.frame = popup::cascaded(nudge);

        self.serial += 1;

        let (key, set) = plan.sitter.set(vfs);
        let (still, task) = still::State::open(self.serial, plan.sitter.style, &key, set);

        self.draft = Some(Box::new(Draft { title: plan.title(), plan, still }));

        task.map(Message::Still)
    }

    pub(super) fn strayed(&self, page: Page, focus: &core::Focus) -> Option<Style> {
        let held = self.draft.as_ref().map(|draft| &draft.plan)?;
        let sitter = &self.next.as_deref().unwrap_or(held).sitter;

        (sitter.page == page && sitter.seen != Seen::of(sitter.style, focus)).then_some(sitter.style)
    }

    pub(super) fn turn(&mut self, turn: Turn) {
        match turn {
            Turn::Stay => {}
            Turn::Close => self.close(),
            Turn::Take(plan) => self.next = Some(Box::new(plan)),
        }
    }

    fn take(&mut self, plan: Plan, vfs: &Vfs) -> Task<Message> {
        self.reset();
        self.serial += 1;

        let Some(draft) = self.draft.as_mut() else {
            return Task::none();
        };

        let (key, set) = plan.sitter.set(vfs);
        let related = plan.sitter.related(&draft.plan.sitter);
        let task = draft.still.turn(self.serial, plan.sitter.style, &key, set, related);

        draft.title = plan.title();
        draft.plan = plan;

        task.map(Message::Still)
    }

    fn close(&mut self) {
        self.draft = None;
        self.next = None;
        self.reset();
    }

    fn reset(&mut self) {
        self.confirm.clear();
        self.failed.clear();
        self.created.clear();
    }

    pub(super) fn drafting(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn raised(&self) -> u64 {
        self.frame.raised()
    }

    pub(super) fn waking(&self) -> bool {
        self.next.is_some() || self.draft.as_ref().is_some_and(|draft| draft.still.holding())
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

    pub(super) fn tick(&mut self, vfs: &Vfs) -> Task<Message> {
        if let Some(plan) = self.next.take() {
            return self.take(*plan, vfs);
        }

        self.update_still(still::Message::Tick)
    }

    fn update_still(&mut self, message: still::Message) -> Task<Message> {
        self.draft.as_mut().map_or_else(Task::none, |draft| draft.still.update(message).map(Message::Still))
    }

    pub(super) fn update(&mut self, message: Message, vfs: &Vfs) -> Task<Message> {
        match message {
            Message::Popup(msg) => {
                if self.frame.update(msg, POPUP) {
                    self.close();
                }

                Task::none()
            }
            Message::Still(msg) => self.update_still(msg),
            Message::Create => {
                let ready = self.draft.as_ref().filter(|draft| draft.still.ready());

                let Some((sitting, place)) = ready.and_then(|draft| Some((draft.still.sitting()?, draft.plan.place.clone()))) else {
                    return Task::none();
                };

                if place.taken(vfs) && !self.confirm.take(&()) {
                    return self.confirm.set((), Message::ConfirmExpired);
                }

                self.confirm.clear();

                let work = move || {
                    let bytes = sitting.finish()?;

                    portrait::save(place.target_mod.as_deref(), &place.file, place.game.as_deref(), &bytes).map(|path| (place, path))
                };

                Task::perform(smol::unblock(work), Message::Finished)
            }
            Message::Finished(None) => {
                warn!("The icon could not be created from the sprite");
                self.created.clear();

                self.failed.set((), Message::FailureExpired)
            }
            Message::Finished(Some((place, path))) => {
                if let Some(target) = place.target_mod.as_deref() {
                    portrait::index(vfs, target, &path);
                }

                self.failed.clear();
                self.created.set((), Message::CreatedExpired)
            }
            Message::ConfirmExpired => {
                self.confirm.expire();

                Task::none()
            }
            Message::FailureExpired => {
                self.failed.expire();

                Task::none()
            }
            Message::CreatedExpired => {
                self.created.expire();

                Task::none()
            }
        }
    }

    pub(super) fn view(&self, window: Size, page: Page) -> Option<Element<'_, Message>> {
        let draft = self.draft.as_deref().filter(|draft| draft.plan.sitter.page == page)?;

        Some(self.frame.view(&draft.title, POPUP, window, Message::Popup, move || self.body(draft), None))
    }

    fn body<'a>(&'a self, draft: &'a Draft) -> Element<'a, Message> {
        let stage = container(draft.still.stage_view().map(Message::Still)).width(Length::Fill).height(Length::Fill);

        let side = column![zoom_row(&draft.still), pickers(&draft.still), self.create_button(draft.still.ready() || draft.still.settling())]
            .spacing(GAP)
            .width(Length::Fill);

        let strip = row![draft.still.controls_view().map(Message::Still), side]
            .spacing(GAP)
            .align_y(Alignment::Center);

        column![stage, strip].spacing(GAP).padding(BODY_PADDING).width(Length::Fill).height(Length::Fill).into()
    }

    fn create_button<'a>(&self, lit: bool) -> Element<'a, Message> {
        let (label, style): (&str, theme::ButtonStyleFn) = match (self.failed.is_set(), self.confirm.is_set(), self.created.is_set()) {
            (true, _, _) => (FAILURE_LABEL, theme::danger_button),
            (false, true, _) => (CONFIRM_LABEL, theme::danger_button),
            (false, false, true) => (CREATED_LABEL, theme::success_button),
            (false, false, false) => (CREATE_LABEL, theme::primary_button),
        };

        button(theme::button_label(label).size(BUTTON_SIZE))
            .width(Length::Fill)
            .padding(BUTTON_PADDING)
            .style(style)
            .on_press_maybe(lit.then_some(Message::Create))
            .into()
    }
}

fn zoom_row<'a>(still: &still::State) -> Option<Element<'a, Message>> {
    if still.style() == Style::Enemy {
        return None;
    }

    let track = slider(still.zoom_travel(), still.zoom_seat(), |seat| Message::Still(still::Message::ZoomSlid(seat)))
        .step(ZOOM_STEP)
        .width(Length::Fill);

    let input = text_input(&still.zoom_hint(), &still.zoom_text())
        .on_input(|typed| Message::Still(still::Message::ZoomTyped(typed)))
        .width(Length::Fixed(ZOOM_INPUT_WIDTH))
        .style(theme::rounded_input);

    Some(
        row![theme::bold_text(ZOOM_LABEL).size(ZOOM_TEXT), track, input, text(ZOOM_UNIT).size(ZOOM_TEXT)]
            .spacing(GAP)
            .align_y(Alignment::Center)
            .into(),
    )
}

fn pickers<'a>(still: &still::State) -> Option<Element<'a, Message>> {
    let style = still.style();
    let tint = || picker(BARE_LABEL, style.tint().map(Tint::label), still.tint().is_some(), still::Message::Tinted);
    let glow = || picker(DARK_LABEL, style.glows().then_some(GLOW_LABEL), still.glowing(), still::Message::Glowing);

    match style {
        Style::Enemy => None,
        Style::Deploy(_) => Some(tint()),
        Style::Banner(_) => Some(row![tint(), glow()].spacing(GAP).into()),
    }
}

fn picker<'a>(bare: &'static str, offered: Option<&'static str>, on: bool, to_message: fn(bool) -> still::Message) -> Element<'a, Message> {
    let Some(offered) = offered else {
        return container(text(bare).size(BUTTON_SIZE))
            .width(Length::Fill)
            .padding(BUTTON_PADDING)
            .style(|theme: &Theme| container::Style { text_color: Some(theme::weak_text_color(theme)), ..theme::combo_box_idle(theme) })
            .into();
    };

    let options = [Choice { label: bare, on: false }, Choice { label: offered, on: true }];
    let chosen = options[usize::from(on)];

    pick_list(options, Some(chosen), move |choice| Message::Still(to_message(choice.on)))
        .width(Length::Fill)
        .padding(BUTTON_PADDING)
        .text_size(BUTTON_SIZE)
        .style(theme::combo_box)
        .menu_style(theme::combo_box_menu)
        .into()
}
