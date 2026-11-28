use std::collections::{HashMap, HashSet};

use iced::alignment::{Horizontal, Vertical};
use iced::widget::canvas::{self, Cache, Geometry, Path, Stroke};
use iced::widget::{button, container, image as iced_image, mouse_area, stack, text, Column, Row, Space, Stack};
use iced::{mouse, Border, Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Theme};

use codex::gacha::{Guaranteed, Line, Spot, Track, STEP_UP_DRAW};
use foundry::domains::seedtrack::Promise;

use crate::app::theme;
use crate::common::fonts;
use crate::common::row_window::{self, RowWindow};
use crate::widget::hover_hint;

use super::{own_button, Claim, Owning, Place, Unit, OWNED_FILL, OWNED_TINT};

const NUM_WIDTH: f32 = 40.0;
const CELL_WIDTH: f32 = 126.0;
const CELL_HEIGHT: f32 = 88.0;
const COLUMN_GAP: f32 = 14.0;
const ROW_GAP: f32 = 10.0;
const ICON_WIDTH: f32 = 78.0;
const ICON_HEIGHT: f32 = 60.0;
const ICON_X: f32 = 8.0;
const ICON_Y: f32 = 8.0;
const STACK_X: f32 = 14.0;
const STACK_Y: f32 = 12.0;
const BADGE_WIDTH: f32 = 62.0;
const BADGE_HEIGHT: f32 = 48.0;
const TAG: f32 = 18.0;
const TAG_INSET: f32 = 4.0;
const ICON_INSET: f32 = 3.0;
const TAG_SIZE: f32 = 13.0;
const OUTLINE: f32 = 2.0;
const RADIUS: f32 = 7.0;
const ICON_RADIUS: f32 = 4.0;
const WIRE: f32 = 3.0;
const KNOT: f32 = 4.0;
const DARKEN: f32 = 0.4;
const FALLBACK_SIZE: f32 = 11.0;
const NUMBER_SIZE: f32 = 14.0;
const NUMBER_WIDTH: f32 = 32.0;
const NUMBER_HEIGHT: f32 = 26.0;
const TITLE_SIZE: f32 = 14.0;
pub(super) const HEADER_HEIGHT: f32 = 34.0;
const FRAME_FILL: f32 = 0.05;
const VACANT_FILL: f32 = 0.04;
const NUMBER_FILL: f32 = 0.14;
const TAG_FILL: f32 = 0.66;
const COLUMNS: usize = 4;
const SWAP: &str = "\u{1F5D8}";
const INFO: &str = "\u{24D8}";
const PROMISE: &str = "!";
const ELEVEN_NOTE: &str = "This cell is in a 100% column, which means you will get this Uber from an 11-draw";
const FIFTEEN_NOTE: &str = "This cell is in a 100% column, which means you will get this Uber from a 15-draw (3 + 5 + 7 step-up)";
const NUMBER_TITLE: &str = "#";
const TITLES: [&str; COLUMNS] = ["Track A", "100% A", "B 100%", "B Track"];

const WHITE: Color = Color::from_rgb(0.92, 0.92, 0.92);
const ORANGE: Color = Color::from_rgb(0.98, 0.60, 0.22);
const YELLOW: Color = Color::from_rgb(0.98, 0.82, 0.25);
const PINK: Color = Color::from_rgb(0.96, 0.52, 0.78);
const RED: Color = Color::from_rgb(0.93, 0.30, 0.28);
const BLUE: Color = Color::from_rgb(0.35, 0.62, 0.98);
const PURPLE: Color = Color::from_rgb(0.70, 0.42, 0.95);
const WIRE_COLOR: Color = Color::from_rgb(0.30, 0.86, 0.52);
const VACANT_EDGE: Color = Color::from_rgb(0.30, 0.30, 0.32);

#[derive(Debug, Clone)]
pub enum Message {
    Flip(Spot),
    Peek(Spot),
    Unpeek(Spot),
    Promise(Spot),
    Claim(Claim),
    Advance(Spot),
    Take(Spot),
    Scrolled(f32),
    Open(u32),
}

pub(super) enum Action {
    Claim(Claim),
    Advance(u32, Spot),
    Open(u32),
}

struct Alt {
    unit: u32,
    next: Spot,
    leads: bool,
}

struct Tile {
    spot: Spot,
    promise: Option<Promise>,
    tier: usize,
    unit: u32,
    next: Spot,
    alt: Option<Alt>,
}

struct Promised {
    tier: usize,
    unit: u32,
    path: Vec<Spot>,
    before: Spot,
    next: Spot,
}

#[derive(Default)]
struct Variants {
    plain: Option<Promised>,
    rerolled: Option<Promised>,
}

struct Wire {
    points: Vec<Point>,
    dimmed: bool,
}

struct Badge {
    unit: u32,
    at: Point,
}

#[derive(Default)]
pub(super) struct Grid {
    tiles: Vec<[Option<Tile>; 2]>,
    promised: Vec<[Variants; 2]>,
    feeds: HashMap<Spot, Spot>,
    flipped: HashSet<Spot>,
    peeked: Option<Spot>,
    chosen: Vec<Spot>,
    passed: HashSet<Spot>,
    wires: Vec<Wire>,
    badges: Vec<Badge>,
    draws: usize,
    offset: f32,
    cache: Cache,
}

fn tier_color(tier: usize) -> Color {
    match tier {
        2 => YELLOW,
        3 => RED,
        4 => PURPLE,
        _ => WHITE,
    }
}

const fn tier_note(tier: usize) -> &'static str {
    match tier {
        2 => "This unit is Yellow, which means it is actually a Super Rare",
        3 => "This unit is Red, which means it is actually an Uber Rare",
        4 => "This unit is Purple, which means it is actually a Legend Rare",
        _ => "This unit is White, which means it is actually a Rare",
    }
}

fn promise_color(promise: Promise) -> Color {
    match promise {
        Promise::Rare => WHITE,
        Promise::FestSuper => ORANGE,
        Promise::Super => YELLOW,
        Promise::FestUber => PINK,
        Promise::Uber => RED,
        Promise::DoubleLegend => BLUE,
        Promise::Legend => PURPLE,
    }
}

const fn promise_note(promise: Promise) -> &'static str {
    match promise {
        Promise::Rare => "This cell is White, which means it is a Rare slot",
        Promise::FestSuper => "This cell is Orange, which means it is a Fest Super Rare slot",
        Promise::Super => "This cell is Yellow, which means it is a Super Rare slot",
        Promise::FestUber => "This cell is Pink, which means it is a Fest Uber Rare slot",
        Promise::Uber => "This cell is Red, which means it is an Uber Rare slot",
        Promise::DoubleLegend => "This cell is Blue, which means it is a 2x Legend Rare slot",
        Promise::Legend => "This cell is Purple, which means it is a Legend Rare slot",
    }
}

fn at<'a, M: 'a>(x: f32, y: f32, content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .padding(Padding::default().left(x).top(y))
        .width(Length::Fixed(CELL_WIDTH))
        .height(Length::Fixed(CELL_HEIGHT))
        .into()
}

fn darker(color: Color, dimmed: bool) -> Color {
    if !dimmed {
        return color;
    }

    Color { r: color.r * DARKEN, g: color.g * DARKEN, b: color.b * DARKEN, ..color }
}

fn frame<'a, M: 'a>(color: Color, dimmed: bool, owned: bool) -> Element<'a, M> {
    let color = darker(color, dimmed);
    let fill = if owned { Color { a: OWNED_FILL, ..darker(OWNED_TINT, dimmed) } } else { Color { a: FRAME_FILL, ..color } };

    container(Space::new())
        .width(Length::Fixed(CELL_WIDTH))
        .height(Length::Fixed(CELL_HEIGHT))
        .style(move |_: &Theme| container::Style {
            background: Some(fill.into()),
            border: Border { color, width: OUTLINE, radius: RADIUS.into() },
            ..container::Style::default()
        })
        .into()
}

fn vacant<'a, M: 'a>() -> Element<'a, M> {
    container(Space::new())
        .width(Length::Fixed(CELL_WIDTH))
        .height(Length::Fixed(CELL_HEIGHT))
        .style(|theme: &Theme| container::Style {
            background: Some(Color { a: VACANT_FILL, ..theme.palette().text }.into()),
            border: Border { color: VACANT_EDGE, width: OUTLINE, radius: RADIUS.into() },
            ..container::Style::default()
        })
        .into()
}

fn tag<'a, M: Clone + 'a>(glyph: &'a str, symbol: bool, press: Option<M>) -> Element<'a, M> {
    filled_tag(glyph, symbol, press, Color { a: TAG_FILL, ..Color::BLACK })
}

fn filled_tag<'a, M: Clone + 'a>(glyph: &'a str, symbol: bool, press: Option<M>, fill: Color) -> Element<'a, M> {
    let shown = if symbol { text(glyph).font(fonts::MISC_SYMBOLS).line_height(fonts::MISC_SYMBOLS_LINE_HEIGHT) } else { theme::bold_text(glyph) };
    let shown = shown.size(TAG_SIZE).color(Color::WHITE).center();

    let body = container(shown).center_x(Length::Fixed(TAG)).center_y(Length::Fixed(TAG)).style(move |_: &Theme| container::Style {
        background: Some(fill.into()),
        border: Border::default().rounded(TAG / 2.0),
        ..container::Style::default()
    });

    match press {
        Some(message) => button(body).padding(0).style(|_: &Theme, _| button::Style::default()).on_press(message).into(),
        None => mouse_area(body).interaction(mouse::Interaction::Help).into(),
    }
}

fn top_right<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    at(CELL_WIDTH - TAG - TAG_INSET, TAG_INSET, content)
}

fn bottom_right<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    at(CELL_WIDTH - TAG - TAG_INSET, CELL_HEIGHT - TAG - TAG_INSET, content)
}

fn icon_top<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    at(ICON_X + ICON_WIDTH - TAG - ICON_INSET, ICON_Y + ICON_INSET, content)
}

fn icon_bottom<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    at(ICON_X + ICON_WIDTH - TAG - ICON_INSET, ICON_Y + ICON_HEIGHT - TAG - ICON_INSET, content)
}

fn claim<'a>(owning: Owning<'_>, id: u32, place: Place, dimmed: bool) -> Element<'a, Message> {
    icon_bottom(own_button(owning, id, place, TAG, dimmed, Message::Claim))
}

impl Grid {
    pub(super) fn rebuild(&mut self, lines: &[Line], draws: Option<usize>) {
        self.flipped.clear();
        self.peeked = None;
        self.chosen.clear();
        self.draws = draws.unwrap_or_default();
        self.feeds.clear();

        self.tiles = lines
            .iter()
            .map(|line| {
                line.cells.clone().map(|cell| {
                    cell.map(|cell| {
                        let alt = match (cell.reroll, cell.detours.first()) {
                            (Some(reroll), _) => Some(Alt { unit: reroll.unit, next: reroll.next, leads: true }),
                            (None, Some(detour)) => Some(Alt { unit: detour.unit, next: detour.next, leads: false }),
                            (None, None) => None,
                        };

                        Tile { spot: cell.spot, promise: cell.value.map(Promise::of), tier: cell.tier, unit: cell.unit, next: cell.next, alt }
                    })
                })
            })
            .collect();

        for tile in self.tiles.iter().flatten().flatten() {
            if tile.alt.as_ref().is_some_and(|alt| alt.leads)
                && let Some(before) = tile.spot.0.checked_sub(2)
            {
                self.feeds.insert(Spot(before), tile.spot);
            }
        }

        let convert = |promised: &Option<Guaranteed>| {
            promised.clone().filter(|_| draws.is_some()).map(|promised| Promised {
                tier: promised.tier,
                unit: promised.unit,
                path: promised.path,
                before: promised.before,
                next: promised.next,
            })
        };

        self.promised = lines
            .iter()
            .map(|line| [0, 1].map(|side| Variants { plain: convert(&line.guaranteed[side]), rerolled: convert(&line.guaranteed_rerolled[side]) }))
            .collect();

        self.rewire();
    }

    pub(super) fn scrolled(&mut self, offset: f32) {
        self.offset = offset;
    }

    fn front(&self, tile: &Tile) -> (u32, Spot) {
        match &tile.alt {
            Some(alt) if self.switching(tile) => (alt.unit, alt.next),
            _ => (tile.unit, tile.next),
        }
    }

    pub(super) fn update(&mut self, message: Message) -> Option<Action> {
        match message {
            Message::Claim(claim) => return Some(Action::Claim(claim)),
            Message::Open(id) => return Some(Action::Open(id)),
            Message::Advance(spot) => return self.tile(spot).map(|tile| self.front(tile)).map(|(unit, next)| Action::Advance(unit, next)),
            Message::Take(spot) => return self.promise_at(spot).map(|promised| Action::Advance(promised.unit, promised.next)),
            Message::Scrolled(offset) => {
                self.offset = offset;
                return None;
            }
            Message::Flip(spot) => {
                if !self.flipped.remove(&spot) {
                    self.flipped.insert(spot);
                }
            }
            Message::Peek(spot) => self.peeked = Some(spot),
            Message::Unpeek(spot) => {
                if self.peeked == Some(spot) {
                    self.peeked = None;
                }
            }
            Message::Promise(spot) => {
                if let Some(held) = self.chosen.iter().position(|chosen| *chosen == spot) {
                    self.chosen.remove(held);
                } else {
                    self.chosen.push(spot);
                }
            }
        }

        self.rewire();
        None
    }

    fn tile(&self, spot: Spot) -> Option<&Tile> {
        self.tiles.get(spot.row())?.get(Self::side(spot.track()))?.as_ref()
    }

    fn skipped(&self, spot: Spot) -> bool {
        self.feeds.get(&spot).and_then(|dupe| self.tile(*dupe)).is_some_and(|dupe| !self.switching(dupe))
    }

    fn promise_at(&self, spot: Spot) -> Option<&Promised> {
        let variants = self.promised.get(spot.row())?.get(Self::side(spot.track()))?;

        if self.tile(spot).is_some_and(|tile| self.switching(tile)) { variants.rerolled.as_ref() } else { variants.plain.as_ref() }
    }

    const fn side(track: Track) -> usize {
        match track {
            Track::A => 0,
            Track::B => 1,
        }
    }

    fn switching(&self, tile: &Tile) -> bool {
        tile.alt.as_ref().is_some_and(|alt| alt.leads != self.flipped.contains(&tile.spot))
    }

    fn blocked(&self, spot: Spot) -> bool {
        self.chosen.iter().any(|chosen| self.promise_at(*chosen).is_some_and(|promised| chosen.0 < spot.0 && spot.0 < promised.next.0))
    }

    fn column_x(column: usize) -> f32 {
        NUM_WIDTH + COLUMN_GAP + column as f32 * (CELL_WIDTH + COLUMN_GAP)
    }

    const fn track_column(track: Track) -> usize {
        match track {
            Track::A => 0,
            Track::B => COLUMNS - 1,
        }
    }

    fn row_y(row: usize) -> f32 {
        row as f32 * (CELL_HEIGHT + ROW_GAP)
    }

    pub(super) fn margin(&self) -> f32 {
        NUM_WIDTH + COLUMN_GAP
    }

    pub(super) fn width(&self) -> f32 {
        NUM_WIDTH + COLUMNS as f32 * (COLUMN_GAP + CELL_WIDTH)
    }

    fn height(&self) -> f32 {
        (Self::row_y(self.tiles.len()) - ROW_GAP).max(0.0)
    }

    fn switch_wire(&self, from: Spot, to: Spot) -> Option<Wire> {
        if to.row() >= self.tiles.len() {
            return None;
        }

        let (from_column, to_column) = (Self::track_column(from.track()), Self::track_column(to.track()));
        let rightward = to_column >= from_column;
        let edge = if rightward { Self::column_x(from_column) + CELL_WIDTH } else { Self::column_x(from_column) };
        let gutter = if rightward { edge + COLUMN_GAP / 2.0 } else { edge - COLUMN_GAP / 2.0 };
        let middle = Self::row_y(from.row()) + CELL_HEIGHT / 2.0;
        let border = Self::row_y(to.row()) - ROW_GAP / 2.0;
        let target = Self::column_x(to_column) + CELL_WIDTH / 2.0;

        Some(Wire {
            points: vec![
                Point::new(edge, middle),
                Point::new(gutter, middle),
                Point::new(gutter, border),
                Point::new(target, border),
                Point::new(target, Self::row_y(to.row())),
            ],
            dimmed: false,
        })
    }

    fn rewire(&mut self) {
        let mut kept: Vec<(Spot, usize)> = Vec::new();

        for chosen in self.chosen.iter().rev() {
            let Some(promised) = self.promise_at(*chosen) else {
                continue;
            };

            let reach = (chosen.0, promised.next.0);

            if kept.iter().all(|(held, end)| reach.1 <= held.0 || *end <= reach.0) {
                kept.push((*chosen, reach.1));
            }
        }

        self.chosen = kept.iter().rev().map(|(chosen, _)| *chosen).collect();

        let mut wires = Vec::new();
        let mut badges = Vec::new();
        let mut passed = HashSet::new();

        for chosen in &self.chosen {
            let Some(promised) = self.promise_at(*chosen) else {
                continue;
            };

            let walked: HashSet<Spot> = promised.path.iter().copied().collect();

            passed.extend((chosen.0..promised.next.0).map(Spot).filter(|spot| !walked.contains(spot)));

            if promised.next.row() < self.tiles.len() {
                let border = Self::row_y(promised.before.row()) - ROW_GAP / 2.0;
                let start = Self::column_x(Self::track_column(promised.before.track())) + CELL_WIDTH / 2.0;
                let target = Self::column_x(Self::track_column(promised.next.track())) + CELL_WIDTH / 2.0;
                let landing = Self::row_y(promised.next.row());
                let turn = landing - ROW_GAP / 2.0;

                let mut points = vec![Point::new(start, border), Point::new(target, border)];

                if turn > border {
                    points.push(Point::new(target, turn));
                }

                points.push(Point::new(target, landing));
                wires.push(Wire { points, dimmed: false });
                badges.push(Badge { unit: promised.unit, at: Point::new((start + target) / 2.0, border) });
            }
        }

        self.passed = passed;

        let switches: Vec<Wire> = self
            .tiles
            .iter()
            .flatten()
            .flatten()
            .filter(|tile| self.switching(tile))
            .filter_map(|tile| {
                let dimmed = self.passed.contains(&tile.spot) || self.skipped(tile.spot);

                tile.alt.as_ref().and_then(|alt| self.switch_wire(tile.spot, alt.next)).map(|wire| Wire { dimmed, ..wire })
            })
            .collect();

        wires.splice(0..0, switches);

        self.badges = badges;
        self.wires = wires;
        self.cache.clear();
    }

    pub(super) fn header<'a, M: 'a>(&self, width: f32) -> Element<'a, M> {
        let titled = |label: &'a str, width: f32| theme::bold_text(label).size(TITLE_SIZE).width(Length::Fixed(width)).align_x(Horizontal::Center);
        let mut titles = Row::new().spacing(COLUMN_GAP).align_y(Vertical::Center).push(titled(NUMBER_TITLE, NUM_WIDTH));

        for title in TITLES {
            titles = titles.push(titled(title, CELL_WIDTH));
        }

        container(titles)
            .width(Length::Fixed(width))
            .height(Length::Fixed(HEADER_HEIGHT))
            .align_y(Vertical::Center)
            .style(theme::zebra_table_header)
            .into()
    }

    fn face<'a>(&self, units: &'a HashMap<u32, Unit>, id: u32, tier: usize, dimmed: bool, named: bool, press: Option<Message>) -> Element<'a, Message> {
        let unit = units.get(&id);
        let (width, height) = (Length::Fixed(ICON_WIDTH), Length::Fixed(ICON_HEIGHT));
        let shown = unit.and_then(|unit| if dimmed { unit.shaded.as_ref().or(unit.icon.as_ref()) } else { unit.icon.as_ref() });
        let picture: Element<'a, Message> = match shown {
            Some(handle) => iced_image(handle.clone()).width(width).height(height).into(),
            None => {
                let label = unit.map_or_else(|| format!("{id:03}"), |unit| unit.label.clone());

                container(text(label).size(FALLBACK_SIZE).center().style(move |theme: &Theme| text::Style { color: Some(darker(theme.palette().text, dimmed)) }))
                    .center_x(width)
                    .center_y(height)
                    .into()
            }
        };

        let color = darker(tier_color(tier), dimmed);
        let outline = container(Space::new()).width(width).height(height).style(move |_: &Theme| container::Style {
            border: Border { color, width: OUTLINE, radius: ICON_RADIUS.into() },
            ..container::Style::default()
        });

        let layered = stack![picture, outline].width(width).height(height);

        let shown = match unit.filter(|_| named) {
            Some(unit) => hover_hint(layered, unit.label.as_str()),
            None => layered.into(),
        };

        match press {
            Some(message) => mouse_area(shown).on_press(message).interaction(mouse::Interaction::Pointer).into(),
            None => shown,
        }
    }

    fn tile_view<'a>(&'a self, tile: &'a Tile, units: &'a HashMap<u32, Unit>, owning: Owning<'a>) -> Element<'a, Message> {
        let passed = self.passed.contains(&tile.spot);
        let faded = passed || self.skipped(tile.spot);
        let switching = self.switching(tile);
        let (front, _) = self.front(tile);
        let advance = Some(Message::Advance(tile.spot));
        let mut layers: Stack<'a, Message> = Stack::new().width(Length::Fixed(CELL_WIDTH)).height(Length::Fixed(CELL_HEIGHT));

        layers = layers.push(frame(tile.promise.map_or_else(|| tier_color(tile.tier), promise_color), passed, owning.has(front)));

        let info = || icon_top(hover_hint(tag(INFO, true, Some(Message::Open(front))), tier_note(tile.tier)));

        match &tile.alt {
            None => layers = layers.push(at(ICON_X, ICON_Y, self.face(units, front, tile.tier, faded, true, advance))).push(info()).push(claim(owning, front, Place::Track(tile.spot), faded)),
            Some(alt) => {
                let back = if switching { tile.unit } else { alt.unit };
                let peeked = self.peeked == Some(tile.spot);
                let back_face = at(ICON_X + STACK_X, ICON_Y + STACK_Y, self.face(units, back, tile.tier, true, peeked, None));
                let front_face = at(ICON_X, ICON_Y, self.face(units, front, tile.tier, faded, !peeked, advance));

                layers = if peeked {
                    layers.push(front_face).push(info()).push(claim(owning, front, Place::Track(tile.spot), faded)).push(back_face)
                } else {
                    layers.push(back_face).push(front_face).push(info()).push(claim(owning, front, Place::Track(tile.spot), faded))
                };

                let spot = tile.spot;

                layers = if peeked {
                    layers.push(at(
                        ICON_X + STACK_X,
                        ICON_Y + STACK_Y,
                        mouse_area(Space::new().width(Length::Fixed(ICON_WIDTH)).height(Length::Fixed(ICON_HEIGHT))).on_exit(Message::Unpeek(spot)),
                    ))
                } else {
                    layers
                        .push(at(
                            ICON_X + ICON_WIDTH,
                            ICON_Y + STACK_Y,
                            mouse_area(Space::new().width(Length::Fixed(STACK_X)).height(Length::Fixed(ICON_HEIGHT))).on_enter(Message::Peek(spot)),
                        ))
                        .push(at(
                            ICON_X + STACK_X,
                            ICON_Y + ICON_HEIGHT,
                            mouse_area(Space::new().width(Length::Fixed(ICON_WIDTH - STACK_X)).height(Length::Fixed(STACK_Y))).on_enter(Message::Peek(spot)),
                        ))
                };

                layers = layers.push(bottom_right(tag(SWAP, true, Some(Message::Flip(spot)))));
            }
        }

        if let Some(promise) = tile.promise {
            layers = layers.push(top_right(hover_hint(tag(INFO, true, None), promise_note(promise))));
        }

        layers.into()
    }

    fn promise_view<'a>(&'a self, spot: Spot, promised: &'a Promised, units: &'a HashMap<u32, Unit>, owning: Owning<'a>) -> Element<'a, Message> {
        let chosen = self.chosen.contains(&spot);
        let blocked = self.blocked(spot);
        let fill = if chosen { WIRE_COLOR } else { Color { a: TAG_FILL, ..Color::BLACK } };
        let note = if self.draws == STEP_UP_DRAW { FIFTEEN_NOTE } else { ELEVEN_NOTE };

        stack![
            frame(tier_color(promised.tier), blocked, owning.has(promised.unit)),
            at(ICON_X, ICON_Y, self.face(units, promised.unit, promised.tier, blocked, true, Some(Message::Take(spot)))),
            icon_top(hover_hint(tag(INFO, true, Some(Message::Open(promised.unit))), tier_note(promised.tier))),
            claim(owning, promised.unit, Place::Promise(spot), blocked),
            top_right(hover_hint(tag(INFO, true, None), note)),
            bottom_right(filled_tag(PROMISE, false, Some(Message::Promise(spot)), fill)),
        ]
        .width(Length::Fixed(CELL_WIDTH))
        .height(Length::Fixed(CELL_HEIGHT))
        .into()
    }

    fn number<'a>(row: usize) -> Element<'a, Message> {
        let pill = container(theme::bold_text((row + 1).to_string()).size(NUMBER_SIZE))
            .center_x(Length::Fixed(NUMBER_WIDTH))
            .center_y(Length::Fixed(NUMBER_HEIGHT))
            .style(|theme: &Theme| container::Style {
                background: Some(Color { a: NUMBER_FILL, ..theme.palette().text }.into()),
                border: Border::default().rounded(NUMBER_HEIGHT / 2.0),
                ..container::Style::default()
            });

        container(pill).center_x(Length::Fixed(NUM_WIDTH)).center_y(Length::Fixed(CELL_HEIGHT)).into()
    }

    pub(super) fn view<'a>(&'a self, units: &'a HashMap<u32, Unit>, owning: Owning<'a>, viewport: f32) -> Element<'a, Message> {
        let RowWindow { range, pad_before, pad_after } = row_window::compute_with(self.tiles.len(), viewport, self.offset, CELL_HEIGHT, ROW_GAP);
        let mut rows = Column::new().spacing(ROW_GAP);

        if pad_before > 0.0 {
            rows = rows.push(Space::new().height(Length::Fixed(pad_before)));
        }

        for row in range {
            let Some(tiles) = self.tiles.get(row) else {
                continue;
            };

            let tile = |side: usize| tiles[side].as_ref().map_or_else(vacant, |tile| self.tile_view(tile, units, owning));
            let promised = |track: Track| {
                let spot = Spot::at(row, track);

                self.promise_at(spot).map_or_else(vacant, |promised| self.promise_view(spot, promised, units, owning))
            };

            rows = rows.push(
                Row::new()
                    .spacing(COLUMN_GAP)
                    .push(Self::number(row))
                    .push(tile(0))
                    .push(promised(Track::A))
                    .push(promised(Track::B))
                    .push(tile(1)),
            );
        }

        if pad_after > 0.0 {
            rows = rows.push(Space::new().height(Length::Fixed(pad_after)));
        }

        let size = Size::new(self.width(), self.height());
        let wires = canvas::Canvas::new(Wires { cache: &self.cache, wires: &self.wires }).width(Length::Fixed(size.width)).height(Length::Fixed(size.height));

        let mut layers = stack![rows, wires].width(Length::Fixed(size.width)).height(Length::Fixed(size.height));

        for badge in &self.badges {
            let placed = Padding::default().left((badge.at.x - BADGE_WIDTH / 2.0).max(0.0)).top((badge.at.y - BADGE_HEIGHT / 2.0).max(0.0));
            let unit = units.get(&badge.unit);
            let picture: Element<'a, Message> = match unit.and_then(|unit| unit.icon.clone()) {
                Some(handle) => iced_image(handle).width(Length::Fixed(BADGE_WIDTH)).height(Length::Fixed(BADGE_HEIGHT)).into(),
                None => container(text(unit.map_or_else(|| format!("{:03}", badge.unit), |unit| unit.label.clone())).size(FALLBACK_SIZE).center())
                    .center_x(Length::Fixed(BADGE_WIDTH))
                    .center_y(Length::Fixed(BADGE_HEIGHT))
                    .into(),
            };

            let outlined = container(picture).style(|theme: &Theme| container::Style {
                background: Some(theme.palette().background.into()),
                border: Border { color: WIRE_COLOR, width: OUTLINE + 1.0, radius: 4.0.into() },
                ..container::Style::default()
            });

            let shown: Element<'a, Message> = match unit {
                Some(unit) => hover_hint(outlined, unit.label.as_str()),
                None => outlined.into(),
            };

            layers = layers.push(container(shown).padding(placed).width(Length::Fixed(size.width)).height(Length::Fixed(size.height)));
        }

        layers.into()
    }
}

struct Wires<'a> {
    cache: &'a Cache,
    wires: &'a [Wire],
}

impl<M> canvas::Program<M> for Wires<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        vec![self.cache.draw(renderer, bounds.size(), |frame| {
            for wire in self.wires {
                let Some((first, rest)) = wire.points.split_first() else {
                    continue;
                };

                let path = Path::new(|builder| {
                    builder.move_to(*first);

                    for point in rest {
                        builder.line_to(*point);
                    }
                });

                let color = darker(WIRE_COLOR, wire.dimmed);

                frame.stroke(&path, Stroke::default().with_color(color).with_width(WIRE).with_line_join(canvas::LineJoin::Round).with_line_cap(canvas::LineCap::Round));

                if let Some(end) = rest.last() {
                    frame.fill(&Path::circle(*end, KNOT), color);
                }
            }
        })]
    }
}
