use std::collections::HashMap;
use std::mem;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, image as iced_image, mouse_area, progress_bar, stack, text, text_input, Column, Row, Space};
use iced::{mouse, Border, Color, ContentFit, Element, Length, Padding, Point, Size, Subscription, Task, Theme};

use codex::gacha::Banner;
use foundry::common::job::ProgressCounter;
use foundry::domains::seedtrack::{self, Found};

use crate::app::theme;

use super::picker;
use super::{id_label, Unit};

pub(super) const SLOTS: usize = 12;
const COLUMNS: usize = 6;
const CELL_WIDTH: f32 = 96.0;
const CELL_HEIGHT: f32 = 74.0;
const GAP: f32 = 6.0;
const PAD: f32 = 12.0;
const RIPE: Duration = Duration::from_millis(160);
const SLACK: f32 = 6.0;
const GHOST_ALPHA: f32 = 0.75;
const EMPTY_FILL: f32 = 0.07;
const BADGE_FILL: f32 = 0.62;
const BADGE_SIZE: f32 = 11.0;
const ACTION_WIDTH: f32 = 300.0;
const RESULT_WIDTH: f32 = 420.0;
const TICK: Duration = Duration::from_millis(16);
const SEPARATOR: &str = ", ";
const PLUS: &str = "+";
const PLUS_SIZE: f32 = 34.0;

#[derive(Debug, Clone)]
pub enum Message {
    Press(usize),
    Release(usize),
    Enter(usize),
    Exit(usize),
    Moved(Point),
    Released,
    Cancel,
    Picker(picker::Message),
    Search,
    Abort,
    Searched(Found),
    Tick,
    ResultEdited(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Drag {
    #[default]
    Idle,
    Pressed {
        slot: usize,
        since: Instant,
        from: Option<Point>,
    },
    Moving {
        slot: usize,
        at: Point,
    },
}

struct Job {
    abort: Arc<AtomicBool>,
    progress: Arc<ProgressCounter>,
}

enum Phase {
    Idle,
    Running(Job),
    Done(Found),
}

pub struct State {
    rolls: Vec<u32>,
    drag: Drag,
    hovered: Option<usize>,
    target: usize,
    picker: picker::State,
    phase: Phase,
    result: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            rolls: Vec::new(),
            drag: Drag::Idle,
            hovered: None,
            target: 0,
            picker: picker::State::default(),
            phase: Phase::Idle,
            result: String::new(),
        }
    }
}

fn abandoned(event: iced::Event, _status: iced::event::Status, _window: iced::window::Id) -> Option<Message> {
    matches!(event, iced::Event::Mouse(mouse::Event::CursorLeft) | iced::Event::Window(iced::window::Event::Unfocused)).then_some(Message::Cancel)
}

fn described(found: &Found) -> String {
    found.seeds.iter().map(u32::to_string).collect::<Vec<_>>().join(SEPARATOR)
}

impl State {
    pub fn subscription(&self) -> Subscription<Message> {
        let ticking = if matches!(self.phase, Phase::Running(_)) { iced::time::every(TICK).map(|_| Message::Tick) } else { Subscription::none() };
        let dragging = if self.drag == Drag::Idle { Subscription::none() } else { iced::event::listen_with(abandoned) };

        Subscription::batch([ticking, dragging])
    }

    pub fn rolls(&self) -> &[u32] {
        &self.rolls
    }

    pub fn picker_open(&self) -> bool {
        self.picker.is_open
    }

    pub fn picker_view<'a>(&'a self, window: Size, banner: Option<&'a Banner>, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        self.picker.view(window, banner, units).map(Message::Picker)
    }

    fn open(&mut self, slot: usize, banner: Option<&Banner>, units: &HashMap<u32, Unit>) {
        let Some(banner) = banner else {
            return;
        };

        self.target = slot.min(self.rolls.len());
        self.picker.open(banner, units);
    }

    fn slide(&mut self, from: usize, to: usize) {
        if from >= self.rolls.len() {
            return;
        }

        let unit = self.rolls.remove(from);
        let to = to.min(self.rolls.len());

        self.rolls.insert(to, unit);
    }

    pub fn update(&mut self, message: Message, banner: Option<&Banner>, units: &HashMap<u32, Unit>) -> Task<Message> {
        match message {
            Message::Press(slot) => {
                self.drag = Drag::Pressed { slot, since: Instant::now(), from: None };
            }
            Message::Enter(slot) => self.hovered = Some(slot),
            Message::Exit(slot) => {
                if self.hovered == Some(slot) {
                    self.hovered = None;
                }
            }
            Message::Moved(at) => {
                self.drag = match self.drag {
                    Drag::Pressed { slot, since, from } if slot < self.rolls.len() => {
                        let origin = from.unwrap_or(at);
                        let strayed = (at.x - origin.x).abs() > SLACK || (at.y - origin.y).abs() > SLACK;

                        if strayed || since.elapsed() >= RIPE { Drag::Moving { slot, at } } else { Drag::Pressed { slot, since, from: Some(origin) } }
                    }
                    Drag::Moving { slot, .. } => Drag::Moving { slot, at },
                    held => held,
                };
            }
            Message::Release(over) => match mem::take(&mut self.drag) {
                Drag::Pressed { slot, .. } if slot == over => self.open(slot, banner, units),
                Drag::Moving { slot, .. } => self.slide(slot, over),
                _ => (),
            },
            Message::Released => {
                if let Drag::Moving { slot, .. } = mem::take(&mut self.drag)
                    && slot < self.rolls.len()
                {
                    self.rolls.remove(slot);
                }
            }
            Message::Cancel => self.drag = Drag::Idle,
            Message::Picker(msg) => {
                if let Some(unit) = self.picker.update(msg, banner, units) {
                    if self.target < self.rolls.len() {
                        self.rolls[self.target] = unit;
                    } else if self.rolls.len() < SLOTS {
                        self.rolls.push(unit);
                    }
                }
            }
            Message::Search => {
                let Some(banner) = banner.filter(|_| !self.rolls.is_empty() && !matches!(self.phase, Phase::Running(_))) else {
                    return Task::none();
                };

                let abort = Arc::new(AtomicBool::new(false));
                let progress = Arc::new(ProgressCounter::default());
                let (worker_abort, worker_progress) = (abort.clone(), progress.clone());
                let banner = banner.clone();
                let rolls = self.rolls.clone();

                self.phase = Phase::Running(Job { abort, progress });
                self.result.clear();

                return Task::perform(
                    smol::unblock(move || seedtrack::search(&banner, &rolls, &worker_abort, &worker_progress)),
                    Message::Searched,
                );
            }
            Message::Abort => {
                if let Phase::Running(job) = &self.phase {
                    job.abort.store(true, Ordering::Relaxed);
                }
            }
            Message::Searched(found) => {
                if !matches!(self.phase, Phase::Running(_)) {
                    return Task::none();
                }

                if !found.aborted {
                    self.result = described(&found);
                }

                self.phase = Phase::Done(found);
            }
            Message::Tick | Message::ResultEdited(_) => (),
        }

        Task::none()
    }

    fn cell<'a>(&'a self, slot: usize, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let (width, height) = (Length::Fixed(CELL_WIDTH), Length::Fixed(CELL_HEIGHT));
        let lifted = matches!(self.drag, Drag::Moving { slot: held, .. } if held == slot);
        let aimed = matches!(self.drag, Drag::Moving { .. }) && self.hovered == Some(slot);

        let frame = move |theme: &Theme| {
            let palette = theme.palette();

            container::Style {
                background: Some(Color { a: EMPTY_FILL, ..palette.text }.into()),
                border: Border::default().rounded(6.0).width(if aimed { 2.0 } else { 1.0 }).color(if aimed { palette.primary } else { Color { a: 0.25, ..palette.text } }),
                ..container::Style::default()
            }
        };

        let shown = self.rolls.get(slot).filter(|_| !lifted);

        let face: Element<'a, Message> = match shown {
            Some(id) => units.get(id).and_then(|unit| unit.icon.clone()).map_or_else(
                || container(text(id_label(units, *id)).size(12)).center_x(width).center_y(height).into(),
                |handle| iced_image(handle).width(width).height(height).content_fit(ContentFit::Fill).into(),
            ),
            None => container(theme::bold_text(PLUS).size(PLUS_SIZE).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) }))
                .center_x(width)
                .center_y(height)
                .into(),
        };

        let badge = container(theme::bold_text((slot + 1).to_string()).size(BADGE_SIZE).color(Color::WHITE)).padding([1, 6]).style(|_: &Theme| container::Style {
            background: Some(Color { a: BADGE_FILL, ..Color::BLACK }.into()),
            border: Border::default().rounded(6.0),
            ..container::Style::default()
        });

        let tile = stack![
            container(face).width(width).height(height).style(frame),
            container(badge).width(width).height(height).align_x(Horizontal::Right).align_y(Vertical::Top).padding(3),
        ];

        let interaction = if shown.is_some() { mouse::Interaction::Grab } else { mouse::Interaction::Pointer };

        mouse_area(tile)
            .interaction(interaction)
            .on_press(Message::Press(slot))
            .on_release(Message::Release(slot))
            .on_enter(Message::Enter(slot))
            .on_exit(Message::Exit(slot))
            .into()
    }

    fn slots<'a>(&'a self, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let mut grid = Column::new().spacing(GAP);

        for line in 0..SLOTS / COLUMNS {
            let mut cells = Row::new().spacing(GAP);

            for column in 0..COLUMNS {
                cells = cells.push(self.cell(line * COLUMNS + column, units));
            }

            grid = grid.push(cells);
        }

        container(grid).padding(PAD).style(theme::outlined_card_container).into()
    }

    pub fn dragging(&self) -> bool {
        self.drag != Drag::Idle
    }

    pub fn view<'a>(&'a self, banner: Option<&'a Banner>, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let ready = banner.is_some() && !self.rolls.is_empty();

        let action = match &self.phase {
            Phase::Running(_) => theme::sized_button("Abort Search", ACTION_WIDTH, theme::danger_button).on_press(Message::Abort),
            Phase::Done(found) if found.aborted => theme::sized_button("Search Terminated!", ACTION_WIDTH, theme::danger_button).on_press_maybe(ready.then_some(Message::Search)),
            _ => theme::sized_button("Find Seed", ACTION_WIDTH, theme::primary_button).on_press_maybe(ready.then_some(Message::Search)),
        };

        let fraction = match &self.phase {
            Phase::Running(job) if job.progress.total() > 0 => job.progress.fraction(),
            Phase::Running(_) => 0.0,
            _ => 1.0,
        };

        let result = text_input("Seed", &self.result).on_input(Message::ResultEdited).style(theme::rounded_input).width(Length::Fixed(RESULT_WIDTH));

        column![
            self.slots(units),
            action,
            container(progress_bar(0.0..=1.0, fraction)).width(Length::Fixed(RESULT_WIDTH)),
            result,
        ]
        .spacing(12)
        .align_x(Horizontal::Center)
        .width(Length::Fill)
        .into()
    }

    pub fn ghost<'a>(&'a self, units: &'a HashMap<u32, Unit>) -> Element<'a, Message> {
        let Drag::Moving { slot, at } = self.drag else {
            return Space::new().into();
        };

        let Some(handle) = self.rolls.get(slot).and_then(|id| units.get(id)).and_then(|unit| unit.icon.clone()) else {
            return Space::new().into();
        };

        let placed = Padding::default().top((at.y - CELL_HEIGHT / 2.0).max(0.0)).left((at.x - CELL_WIDTH / 2.0).max(0.0));

        container(iced_image(handle).width(Length::Fixed(CELL_WIDTH)).height(Length::Fixed(CELL_HEIGHT)).opacity(GHOST_ALPHA))
            .padding(placed)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}
