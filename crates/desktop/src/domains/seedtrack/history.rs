use std::collections::HashMap;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{button, column, container, image as iced_image, mouse_area, row, scrollable, stack, text, text_input, Column, Id, Space};
use iced::{Alignment, Border, Color, Element, Length, Size, Task, Theme};

use crate::app::state::{SeedStart, SeedStep};
use crate::app::theme;
use crate::common::feedback::Slot;
use crate::widget::{dropdown, popup, smooth_scroll};

use super::{closed_style, menu_style, row_style, Unit, ARROW, DATE_SIZE, LIST_PADDING, LIST_SPACING, MENU_HEIGHT, ROW_PADDING};

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::SeedtrackHistory, Size::new(440.0, 540.0));
const MENU_ID: &str = "seedtrack-starts";
const ICON_WIDTH: f32 = 56.0;
const ICON_HEIGHT: f32 = 43.0;
const ENTRY_PADDING: [f32; 2] = [4.0, 10.0];
const ENTRY_SPACING: f32 = 12.0;
const SEED_SIZE: f32 = 15.0;
const START_SIZE: f32 = 11.0;
const NAME_SIZE: f32 = 14.0;
const SPACING: f32 = 10.0;
const HIGHLIGHT: f32 = 0.12;
const OUTLINE: f32 = 2.0;
const BOX_RADIUS: f32 = 4.0;
const DIMMED: f32 = 0.4;
const START_LABEL: &str = "Start";
const EMPTY_LABEL: &str = "No Seeds Yet";
const DELETE_CLEARANCE: f32 = 56.0;
const DELETE_WIDTH: f32 = 120.0;

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Toggle,
    Fold,
    Pick(usize),
    Name(String),
    Jump(usize),
    Delete,
    DeleteExpired,
}

#[derive(Default)]
pub(super) struct Ledger {
    pub(super) starts: Vec<SeedStart>,
    pub(super) current: Option<usize>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) is_open: bool,
    popup: popup::State,
    menu: bool,
    armed: Slot<()>,
}

fn seed_at(start: &SeedStart, index: usize) -> Option<u32> {
    index.checked_sub(1).map_or(Some(start.seed), |step| start.steps.get(step).map(|step| step.seed))
}

fn front(start: &SeedStart) -> u32 {
    start.steps.last().map_or(start.seed, |step| step.seed)
}

fn title(start: &SeedStart) -> String {
    if start.name.trim().is_empty() { start.seed.to_string() } else { start.name.clone() }
}

fn subtext(start: &SeedStart) -> String {
    format!("{} to {}", start.seed, front(start))
}

fn weak(theme: &Theme) -> text::Style {
    text::Style { color: Some(theme::weak_text_color(theme)) }
}

fn link(dimmed: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status| {
        let primary = theme.palette().primary;
        let lit = if dimmed { theme::weak_text_color(theme) } else if status == button::Status::Hovered { Color { a: 0.75, ..primary } } else { primary };

        button::Style { background: None, text_color: lit, ..button::Style::default() }
    }
}

impl Ledger {
    fn start(&self) -> Option<&SeedStart> {
        self.starts.get(self.current?)
    }

    fn start_mut(&mut self) -> Option<&mut SeedStart> {
        self.starts.get_mut(self.current?)
    }

    pub(super) fn last(&self) -> Option<u32> {
        let start = self.start()?;

        start.at.checked_sub(1).and_then(|step| start.steps.get(step)).map(|step| step.unit)
    }

    fn position(&self) -> Option<u32> {
        let start = self.start()?;

        seed_at(start, start.at)
    }

    pub(super) fn typed(&mut self, seed: u32) {
        if self.position() == Some(seed) {
            return;
        }

        if let Some(start) = self.start_mut().filter(|start| start.steps.is_empty()) {
            start.seed = seed;
            start.at = 0;
            return;
        }

        self.starts.push(SeedStart { seed, ..SeedStart::default() });
        self.current = self.starts.len().checked_sub(1);
    }

    pub(super) fn advance(&mut self, origin: u32, unit: u32, seed: u32, cells: u32) {
        if self.position() != Some(origin) {
            self.typed(origin);
        }

        let Some(start) = self.start_mut() else {
            return;
        };

        start.steps.truncate(start.at);
        start.steps.push(SeedStep { unit, seed, cells });
        start.at = start.steps.len();
    }

    pub(super) fn jump(&mut self, index: usize) -> Option<u32> {
        let start = self.start_mut()?;
        let seed = seed_at(start, index)?;

        start.at = index;
        Some(seed)
    }

    pub(super) fn pick(&mut self, index: usize) -> Option<u32> {
        let start = self.starts.get(index)?;
        let seed = seed_at(start, start.at)?;

        self.current = Some(index);
        Some(seed)
    }

    pub(super) fn remove(&mut self) {
        if let Some(index) = self.current.filter(|index| *index < self.starts.len()) {
            self.starts.remove(index);
            self.current = None;
        }
    }

    pub(super) fn name(&mut self, name: String) {
        if let Some(start) = self.start_mut() {
            start.name = name;
        }
    }
}

impl State {
    pub(super) fn open(&mut self) {
        self.is_open = true;
        self.menu = false;
    }

    pub(super) fn update(&mut self, message: Message) -> (Task<Message>, Option<Message>) {
        match message {
            Message::Popup(msg) => {
                if self.popup.update(msg, POPUP) {
                    self.is_open = false;
                }
            }
            Message::Toggle => self.menu = !self.menu,
            Message::Fold => self.menu = false,
            Message::Pick(_) => {
                self.menu = false;
                self.armed.clear();
                return (Task::none(), Some(message));
            }
            Message::Delete => {
                if !self.armed.take(&()) {
                    return (self.armed.set((), Message::DeleteExpired), None);
                }

                return (Task::none(), Some(Message::Delete));
            }
            Message::DeleteExpired => self.armed.expire(),
            Message::Name(_) | Message::Jump(_) => return (Task::none(), Some(message)),
        }

        (Task::none(), None)
    }

    pub(super) fn view<'a>(&'a self, window: Size, ledger: &'a Ledger, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        self.popup.view("Seed History", POPUP, window, Message::Popup, move || self.content(ledger, units), None)
    }

    fn picker<'a>(&'a self, ledger: &'a Ledger) -> Element<'a, Message> {
        let start = ledger.start();
        let label = start.map_or_else(|| EMPTY_LABEL.to_owned(), title);

        let closed = button(row![text(label).size(NAME_SIZE).width(Length::Fill), text(ARROW).size(NAME_SIZE)].spacing(8).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding(ROW_PADDING)
            .style(closed_style)
            .on_press_maybe((!ledger.starts.is_empty()).then_some(Message::Toggle));

        let mut menu = None;

        if self.menu {
            let mut list = Column::new().spacing(LIST_SPACING).padding(LIST_PADDING).width(Length::Fill);

            for (index, held) in ledger.starts.iter().enumerate().rev() {
                let named = text(title(held)).size(NAME_SIZE).width(Length::Fill);
                let sub = text(subtext(held)).size(DATE_SIZE).style(weak);

                list = list.push(button(column![named, sub]).width(Length::Fill).padding(ROW_PADDING).style(row_style(ledger.current == Some(index))).on_press(Message::Pick(index)));
            }

            menu = Some(container(smooth_scroll(scrollable(list).id(Id::new(MENU_ID)))).width(Length::Fill).max_height(MENU_HEIGHT).style(menu_style).into());
        }

        dropdown(closed, menu).into()
    }

    fn entry<'a>(units: &'a HashMap<u32, Unit>, index: usize, unit: Option<u32>, seed: u32, cells: u32, at: usize) -> Element<'a, Message> {
        let dimmed = index > at;
        let (width, height) = (Length::Fixed(ICON_WIDTH), Length::Fixed(ICON_HEIGHT));

        let held = unit.and_then(|id| units.get(&id));
        let face: Element<'a, Message> = match held.and_then(|held| if dimmed { held.shaded.as_ref().or(held.icon.as_ref()) } else { held.icon.as_ref() }) {
            Some(handle) => iced_image(handle.clone()).width(width).height(height).into(),
            None => match (unit, held) {
                (None, _) => container(text(START_LABEL).size(START_SIZE).color(Color::WHITE).center())
                    .center_x(width)
                    .center_y(height)
                    .style(|_: &Theme| container::Style { border: Border { color: Color::BLACK, width: OUTLINE, radius: BOX_RADIUS.into() }, ..container::Style::default() })
                    .into(),
                (Some(_), Some(held)) => container(text(held.label.clone()).size(START_SIZE).center().style(weak)).center_x(width).center_y(height).into(),
                (Some(id), None) => container(text(format!("{id:03}")).size(START_SIZE).center().style(weak)).center_x(width).center_y(height).into(),
            },
        };

        let seed = button(text(seed.to_string()).size(SEED_SIZE)).padding(0).style(link(dimmed)).on_press(Message::Jump(index));
        let current = index == at;
        let mut label = column![].spacing(2);

        if cells > 0 {
            label = label.push(text(format!("Advanced {cells} {}", if cells == 1 { "Cell" } else { "Cells" })).size(START_SIZE).style(weak));
        }

        container(row![face, label.push(seed)].spacing(ENTRY_SPACING).align_y(Alignment::Center))
            .width(Length::Fill)
            .padding(ENTRY_PADDING)
            .style(move |theme: &Theme| container::Style {
                background: current.then(|| Color { a: HIGHLIGHT, ..theme.palette().primary }.into()),
                border: Border::default().rounded(6.0),
                text_color: dimmed.then(|| Color { a: DIMMED, ..theme.palette().text }),
                ..container::Style::default()
            })
            .into()
    }

    fn content<'a>(&'a self, ledger: &'a Ledger, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let start = ledger.start();
        let name = text_input("Name...", start.map_or("", |start| start.name.as_str())).on_input_maybe(start.is_some().then_some(Message::Name)).style(theme::rounded_input);

        let mut entries = Column::new().spacing(LIST_SPACING).width(Length::Fill);

        if let Some(start) = start {
            entries = entries.push(Self::entry(units, 0, None, start.seed, 0, start.at));

            for (index, step) in start.steps.iter().enumerate() {
                entries = entries.push(Self::entry(units, index + 1, Some(step.unit), step.seed, step.cells, start.at));
            }
        }

        let listed = column![entries, Space::new().height(Length::Fixed(DELETE_CLEARANCE))];
        let body = column![self.picker(ledger), name, smooth_scroll(scrollable(listed).height(Length::Fill).width(Length::Fill))]
            .spacing(SPACING)
            .padding(16)
            .width(Length::Fill)
            .height(Length::Fill);

        let delete = button(theme::centered_text(if self.armed.is_set() { "Continue?" } else { "Delete" }).width(Length::Fill))
            .on_press_maybe(start.map(|_| Message::Delete))
            .width(Length::Fixed(DELETE_WIDTH))
            .padding([8, 16])
            .style(button::danger);

        let floating = container(delete).width(Length::Fill).height(Length::Fill).align_x(Horizontal::Center).align_y(Vertical::Bottom).padding(16);
        let area = mouse_area(stack![body, floating].width(Length::Fill).height(Length::Fill));

        if self.menu { area.on_press(Message::Fold).into() } else { area.into() }
    }
}
