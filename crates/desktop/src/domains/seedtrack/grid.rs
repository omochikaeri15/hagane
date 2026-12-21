use std::collections::{HashMap, HashSet};

use iced::alignment::{Horizontal, Vertical};
use iced::widget::canvas::{self, Cache, Geometry, Path, Stroke};
use iced::widget::image::Handle;
use iced::widget::{button, container, image as iced_image, mouse_area, row, stack, text, Column, Row, Space, Stack};
use iced::{mouse, Alignment, Border, Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Theme};

use codex::gacha::{Guaranteed, Line, Spot, Track, STEP_UP_DRAW};
use foundry::domains::seedtrack::{Promise, Resource};

use crate::app::theme;
use crate::common::fonts;
use crate::common::row_window::{self, RowWindow};
use crate::widget::{dropdown, hover_hint};

use super::plan::{toned, Tone};
use super::{id_label, menu_style, own_button, row_style, Claim, Owning, Place, Unit, FUTURE_BASE, LEGEND_TICKET, LIST_PADDING, LIST_SPACING, OWNED_FILL, OWNED_TINT, PLATINUM_TICKET, ROW_PADDING};

const NUM_WIDTH: f32 = 40.0;
const CELL_WIDTH: f32 = 126.0;
const CELL_HEIGHT: f32 = 88.0;
const COLUMN_GAP: f32 = 14.0;
const NUMBER_GAP: f32 = 4.0;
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
const NUMBER_TITLES: [&str; 2] = ["#A", "B#"];
const TITLES: [&str; COLUMNS] = ["Track A", "100% A", "B 100%", "B Track"];
const LANE_TITLES: [&str; 2] = ["Banner A", "B Banner"];

const WHITE: Color = Color::from_rgb(0.92, 0.92, 0.92);
const ORANGE: Color = Color::from_rgb(0.98, 0.60, 0.22);
const YELLOW: Color = Color::from_rgb(0.98, 0.82, 0.25);
const PINK: Color = Color::from_rgb(0.96, 0.52, 0.78);
const RED: Color = Color::from_rgb(0.93, 0.30, 0.28);
const CYAN: Color = Color::from_rgb(0.20, 0.88, 0.90);
const PURPLE: Color = Color::from_rgb(0.70, 0.42, 0.95);
const WIRE_COLOR: Color = Color::from_rgb(0.30, 0.86, 0.52);
pub(super) const PLAN_COLOR: Color = Color::from_rgb(0.32, 0.58, 1.0);
const END_COLOR: Color = Color::from_rgb(0.12, 0.28, 0.66);
const CONNECT: f32 = 14.0;
const LANE_PAD: f32 = 6.0;
pub(super) const CALLOUT_ART: u32 = 180;
const CALLOUT_NAME: f32 = 11.0;
const CALLOUT_RANGE: f32 = 10.0;
const CALLOUT_PAD: f32 = 4.0;
const VACANT_EDGE: Color = Color::from_rgb(0.30, 0.30, 0.32);
const CAT_FOOD: Color = Color::from_rgb(0.95, 0.38, 0.10);
const RARE_TICKET: Color = Color::from_rgb(0.97, 0.90, 0.38);
const GUARANTEED: Color = Color::from_rgb(0.88, 0.50, 0.95);
const UNSET: Color = Color::from_rgb(0.62, 0.62, 0.64);
const REFUSED: Color = Color::from_rgb(0.40, 0.40, 0.42);
const MET: Color = Color::from_rgb(0.45, 0.45, 0.48);
const WANTED: Color = Color::from_rgb(0.95, 0.55, 0.15);
const UNSET_MARK: &str = "-";
const TARGET_MARK: &str = "T";
const FILLS_NOTE: &str = "This cell obtains a target";
const WANTED_NOTE: &str = "This target has not been obtained yet";
const MET_NOTE: &str = "This target is already met";
const MENU_WIDTH: f32 = 140.0;
const MENU_SIZE: f32 = 13.0;
const VERDICT_SIZE: f32 = 12.0;
const VERDICT_HEIGHT: f32 = 22.0;
const VERDICT_PAD: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Track(Spot),
    Promise(Spot),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Advance,
    Open(u32),
    Menu,
    Note,
}

#[derive(Debug, Clone)]
pub enum Message {
    Flip(Spot),
    Peek(Target),
    Unpeek(Target),
    Promise(Spot),
    Claim(Claim),
    Advance(Spot),
    Take(Spot),
    Scrolled(f32),
    Open(u32),
    Grip(Target),
    Press(Target, Click),
    Hover(Target),
    Leave(Target),
    Release,
    Pick(Target),
    Guarantee(Spot),
    Menu(Target),
    Pay(Spot, Resource),
    Fold,
}

pub(super) enum Action {
    Claim(Claim),
    Advance(u32, Spot, usize, Option<usize>),
    Open(u32),
    Cut(Spot),
    Roll(Spot, bool),
    Guarantee(Spot),
    Pay(Spot, Resource),
}

pub(super) struct Peek {
    pub(super) spot: Spot,
    pub(super) unit: u32,
    pub(super) tier: usize,
    pub(super) promise: Promise,
}

pub(super) struct Callout {
    pub(super) spot: Spot,
    pub(super) name: String,
    pub(super) range: String,
    pub(super) art: Option<Handle>,
    pub(super) dimmed: bool,
}

#[derive(Clone, Copy)]
pub(super) struct PlanCell {
    pub(super) unit: u32,
    pub(super) tier: usize,
    pub(super) next: Spot,
    pub(super) entry: bool,
    pub(super) draws: usize,
    pub(super) listing: Option<usize>,
    pub(super) paid: Resource,
    pub(super) choices: [bool; 4],
    pub(super) filling: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Head {
    pub(super) spot: Spot,
    pub(super) open: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Reached {
    pub(super) unit: u32,
    pub(super) tier: usize,
    pub(super) next: Spot,
}

#[derive(Clone, Copy)]
pub(super) struct Offer {
    pub(super) unit: u32,
    pub(super) tier: usize,
}

#[derive(Clone, Copy)]
struct Mark {
    target: Target,
    paid: Option<Resource>,
    choices: [bool; 4],
    unit: u32,
    lit: Option<bool>,
    dimmed: bool,
}

impl Mark {
    const fn plain(target: Target, unit: u32, dimmed: bool) -> Self {
        Self { target, paid: None, choices: [false; 4], unit, lit: None, dimmed }
    }

    const fn planned(target: Target, cell: &PlanCell) -> Self {
        Self { target, paid: Some(cell.paid), choices: cell.choices, unit: cell.unit, lit: Some(cell.filling), dimmed: false }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Front,
    Behind,
}

#[derive(Clone, Copy)]
struct Grip {
    side: Option<Side>,
    from: Target,
    click: Option<Click>,
    shut: bool,
    moved: bool,
    dragging: bool,
    over: Option<Target>,
}

pub(super) struct Jump {
    pub(super) lead: Option<Spot>,
    pub(super) before: Spot,
    pub(super) next: Spot,
    pub(super) unit: u32,
}

#[derive(Default)]
pub(super) struct PlanView {
    pub(super) cells: HashMap<Spot, PlanCell>,
    pub(super) promises: HashMap<Spot, PlanCell>,
    pub(super) links: Vec<(Spot, Spot)>,
    pub(super) jumps: Vec<Jump>,
    pub(super) end: Option<Spot>,
    pub(super) callouts: Vec<Callout>,
    pub(super) active: bool,
    pub(super) head: Option<Head>,
    pub(super) reach: HashMap<Spot, Reached>,
    pub(super) offers: HashMap<Spot, Offer>,
    pub(super) verdict: Option<(String, Tone)>,
    pub(super) targets: HashMap<u32, bool>,
    pub(super) behind: Option<Target>,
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

#[derive(PartialEq)]
struct Wire {
    points: Vec<Point>,
    color: Color,
    knot: bool,
}

struct Badge {
    unit: u32,
    at: Point,
    color: Color,
    spot: Spot,
}

#[derive(Default)]
pub(super) struct Grid {
    tiles: Vec<[Option<Tile>; 2]>,
    promised: Vec<[Variants; 2]>,
    feeds: HashMap<Spot, Spot>,
    flipped: HashSet<Spot>,
    peeked: Option<Target>,
    chosen: Vec<Spot>,
    passed: HashSet<Spot>,
    wires: Vec<Wire>,
    badges: Vec<Badge>,
    draws: usize,
    plan: PlanView,
    missed: HashSet<Spot>,
    offset: f32,
    cache: Cache,
    grip: Option<Grip>,
    menu: Option<Target>,
    peeks: Vec<Peek>,
}

pub(super) fn tier_color(tier: usize) -> Color {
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

pub(super) fn promise_color(promise: Promise) -> Color {
    match promise {
        Promise::Rare => WHITE,
        Promise::FestSuper => ORANGE,
        Promise::Super => YELLOW,
        Promise::FestUber => PINK,
        Promise::Uber => RED,
        Promise::DoubleLegend => CYAN,
        Promise::Legend => PURPLE,
    }
}

const fn promise_note(promise: Promise) -> &'static str {
    match promise {
        Promise::Rare => "This cell is White, which means it is a Rare slot",
        Promise::FestSuper => "This cell is Orange, which means it is a 26% Super Rare slot",
        Promise::Super => "This cell is Yellow, which means it is a Super Rare slot",
        Promise::FestUber => "This cell is Pink, which means it is a 9% Uber Rare slot",
        Promise::Uber => "This cell is Red, which means it is an Uber Rare slot",
        Promise::DoubleLegend => "This cell is Cyan, which means it is a 2\u{00d7} Legend Rare slot",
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

fn tag_body<'a, M: 'a>(glyph: &'a str, symbol: bool, fill: Color) -> container::Container<'a, M> {
    let shown = if symbol { text(glyph).font(fonts::MISC_SYMBOLS).line_height(fonts::MISC_SYMBOLS_LINE_HEIGHT) } else { theme::bold_text(glyph) };
    let shown = shown.size(TAG_SIZE).color(Color::WHITE).center();

    container(shown).center_x(Length::Fixed(TAG)).center_y(Length::Fixed(TAG)).style(move |_: &Theme| container::Style {
        background: Some(fill.into()),
        border: Border::default().rounded(TAG / 2.0),
        ..container::Style::default()
    })
}

fn gesture<'a>(body: impl Into<Element<'a, Message>>, press: Message) -> Element<'a, Message> {
    mouse_area(body).on_press(press).interaction(mouse::Interaction::Pointer).into()
}

fn filled_tag<'a, M: Clone + 'a>(glyph: &'a str, symbol: bool, press: Option<M>, fill: Color) -> Element<'a, M> {
    let body = tag_body(glyph, symbol, fill);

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

fn bottom_left<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    at(TAG_INSET, CELL_HEIGHT - TAG - TAG_INSET, content)
}

fn middle_right<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    at(CELL_WIDTH - TAG - TAG_INSET, (CELL_HEIGHT - TAG) / 2.0, content)
}

const fn glyph(resource: Resource) -> &'static str {
    match resource {
        Resource::CatFood => "C",
        Resource::RareTicket => "R",
        Resource::Platinum => "P",
        Resource::Legend => "L",
        Resource::Guaranteed => "G",
    }
}

const fn named(resource: Resource) -> &'static str {
    match resource {
        Resource::CatFood => "Cat Food",
        Resource::RareTicket => "Rare Ticket",
        Resource::Platinum => "Platinum Ticket",
        Resource::Legend => "Legend Ticket",
        Resource::Guaranteed => "Guaranteed",
    }
}

const fn tinted(resource: Resource) -> Color {
    match resource {
        Resource::CatFood => CAT_FOOD,
        Resource::RareTicket => RARE_TICKET,
        Resource::Platinum => PLATINUM_TICKET,
        Resource::Legend => LEGEND_TICKET,
        Resource::Guaranteed => GUARANTEED,
    }
}

fn disc<'a, M: 'a>(content: impl Into<Element<'a, M>>, fill: Color) -> container::Container<'a, M> {
    container(content).center_x(Length::Fixed(TAG)).center_y(Length::Fixed(TAG)).style(move |_: &Theme| container::Style {
        background: Some(fill.into()),
        border: Border::default().rounded(TAG / 2.0),
        ..container::Style::default()
    })
}

#[derive(Clone, Copy)]
enum Wish {
    Fills,
    Wanted,
    Met,
}

fn target_tag<'a>(wish: Wish, dimmed: bool, press: Option<Message>) -> Element<'a, Message> {
    let (color, note) = match wish {
        Wish::Fills => (PLAN_COLOR, FILLS_NOTE),
        Wish::Wanted => (WANTED, WANTED_NOTE),
        Wish::Met => (MET, MET_NOTE),
    };

    let mark = disc(theme::bold_text(TARGET_MARK).size(TAG_SIZE).color(darker(Color::WHITE, dimmed)).center(), darker(color, dimmed));
    let mark: Element<'a, Message> = match press {
        Some(press) => gesture(mark, press),
        None => mark.into(),
    };

    middle_right(hover_hint(mark, note))
}

fn icon_bottom<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    at(ICON_X + ICON_WIDTH - TAG - ICON_INSET, ICON_Y + ICON_HEIGHT - TAG - ICON_INSET, content)
}

fn claim<'a>(owning: Owning<'_>, id: u32, place: Place, dimmed: bool) -> Element<'a, Message> {
    if id >= FUTURE_BASE {
        return Space::new().into();
    }

    icon_bottom(own_button(owning, id, place, TAG, dimmed, Message::Claim))
}

fn peekers<'a>(layers: Stack<'a, Message>, target: Target, peeked: bool) -> Stack<'a, Message> {
    if peeked {
        return layers.push(at(ICON_X + STACK_X, ICON_Y + STACK_Y, mouse_area(Space::new().width(Length::Fixed(ICON_WIDTH)).height(Length::Fixed(ICON_HEIGHT))).on_exit(Message::Unpeek(target))));
    }

    layers
        .push(at(ICON_X + ICON_WIDTH, ICON_Y + STACK_Y, mouse_area(Space::new().width(Length::Fixed(STACK_X)).height(Length::Fixed(ICON_HEIGHT))).on_enter(Message::Peek(target))))
        .push(at(ICON_X + STACK_X, ICON_Y + ICON_HEIGHT, mouse_area(Space::new().width(Length::Fixed(ICON_WIDTH - STACK_X)).height(Length::Fixed(STACK_Y))).on_enter(Message::Peek(target))))
}

fn opened(id: u32) -> Option<Message> {
    (id < FUTURE_BASE).then_some(Message::Open(id))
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
            promised.clone().map(|promised| Promised {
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

    pub(super) fn plan(&mut self, view: PlanView) {
        let kept = |head: Option<Head>| head.filter(|head| head.open).map(|head| head.spot);
        let anchor = |side: Side| match side {
            Side::Front => kept(view.head).map(Target::Track),
            Side::Behind => view.behind.filter(|_| kept(view.head).is_some()),
        };

        match self.grip {
            Some(grip) if grip.dragging && grip.side.is_some() => self.grip = grip.side.and_then(anchor).map(|from| Grip { from, ..grip }),
            _ if kept(self.plan.head) != kept(view.head) => self.grip = None,
            _ => (),
        }

        if let Some(Target::Track(spot)) = self.menu
            && !view.cells.contains_key(&spot)
        {
            self.menu = None;
        }

        self.missed = view.end.map_or_else(HashSet::new, |end| (0..end.0).map(Spot).filter(|spot| !view.cells.contains_key(spot)).collect());
        self.plan = view;

        if self.planned() {
            self.chosen.clear();
        }

        self.rewire();
    }

    pub(super) fn lanes(&self) -> bool {
        !self.plan.callouts.is_empty()
    }

    fn planned(&self) -> bool {
        self.plan.end.is_some()
    }

    fn after(&self, spot: Spot) -> bool {
        self.plan.head.is_some_and(|head| spot >= head.spot)
    }

    pub(super) fn dragging(&self) -> bool {
        self.grip.is_some_and(|grip| grip.dragging)
    }

    pub(super) fn grabbing(&self) -> bool {
        self.grip.is_some_and(|grip| grip.dragging && grip.side.is_some())
    }

    pub(super) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    fn edge(&self, target: Target) -> Option<Side> {
        let head = self.plan.head.filter(|head| head.open)?;

        if target == Target::Track(head.spot) {
            Some(Side::Front)
        } else if self.plan.behind == Some(target) {
            Some(Side::Behind)
        } else {
            None
        }
    }

    fn armed(&self, target: Target) -> bool {
        self.grip.is_some_and(|grip| !grip.dragging && grip.from == target)
    }

    fn grab<'a>(&self, base: Element<'a, Message>, target: Target) -> Element<'a, Message> {
        if self.grip.is_some() || self.edge(target).is_none() {
            return base;
        }

        mouse_area(base).on_press(Message::Grip(target)).interaction(mouse::Interaction::Grab).into()
    }

    fn pressed(&self, target: Target, clickable: bool) -> Option<Message> {
        if self.plan.head.is_none() {
            return clickable.then_some(match target {
                Target::Track(spot) => Message::Advance(spot),
                Target::Promise(spot) => Message::Take(spot),
            });
        }

        let held = self.edge(target).is_some();

        (clickable || held).then_some(Message::Press(target, if clickable { Click::Advance } else { Click::Note }))
    }

    fn held(&self, target: Target) -> bool {
        self.grip.is_none() && self.edge(target).is_some()
    }

    fn info<'a>(&self, target: Target, unit: u32, note: &'a str) -> Element<'a, Message> {
        let shown = if self.held(target) {
            let click = if unit < FUTURE_BASE { Click::Open(unit) } else { Click::Note };

            gesture(tag_body(INFO, true, Color { a: TAG_FILL, ..Color::BLACK }), Message::Press(target, click))
        } else {
            tag(INFO, true, opened(unit))
        };

        icon_top(hover_hint(shown, note))
    }

    fn noted<'a>(&self, target: Target, glyph: &'a str, symbol: bool, fill: Color) -> Element<'a, Message> {
        if self.held(target) {
            return gesture(tag_body(glyph, symbol, fill), Message::Press(target, Click::Note));
        }

        filled_tag(glyph, symbol, None::<Message>, fill)
    }

    fn clicked(&self, target: Target) -> Option<Action> {
        match target {
            Target::Track(spot) => self.plan.cells.get(&spot).filter(|cell| cell.entry).map(|cell| Action::Advance(cell.unit, cell.next, spot.row() + 1, cell.listing)),
            Target::Promise(spot) => self.plan.promises.get(&spot).map(|cell| Action::Advance(cell.unit, cell.next, spot.row() + cell.draws, cell.listing)),
        }
    }

    fn dropped(&self, side: Side, target: Target) -> Option<Action> {
        let head = self.plan.head.filter(|head| head.open)?.spot;

        match (side, target) {
            (_, Target::Promise(spot)) if self.plan.offers.contains_key(&spot) => Some(Action::Guarantee(spot)),
            (Side::Front, Target::Track(spot) | Target::Promise(spot)) if spot < head => Some(Action::Cut(spot)),
            (Side::Front, Target::Track(spot)) if self.plan.reach.contains_key(&spot) => Some(Action::Roll(spot, false)),
            (Side::Behind, Target::Track(spot)) if spot < head => Some(Action::Cut(Spot(spot.0 + 1))),
            (Side::Behind, Target::Track(spot)) if self.plan.reach.contains_key(&spot) => Some(Action::Roll(spot, true)),
            (Side::Behind, Target::Promise(spot)) if spot < head => self.plan.promises.get(&spot).map(|cell| Action::Cut(cell.next)),
            (Side::Front | Side::Behind, Target::Track(_) | Target::Promise(_)) => None,
        }
    }

    fn unplanned(&self, spot: Spot) -> bool {
        self.plan.end.is_some_and(|end| spot.0 < end.0) && !self.plan.promises.contains_key(&spot)
    }

    pub(super) fn scrolled(&mut self, offset: f32) {
        self.offset = offset;
    }

    pub(super) fn offset(&self) -> f32 {
        self.offset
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
            Message::Advance(spot) if self.planned() => return self.plan.cells.get(&spot).filter(|cell| cell.entry).map(|cell| Action::Advance(cell.unit, cell.next, spot.row() + 1, cell.listing)),
            Message::Advance(spot) => return self.tile(spot).map(|tile| self.front(tile)).map(|(unit, next)| Action::Advance(unit, next, spot.row() + 1, None)),
            Message::Take(spot) if self.planned() => return self.plan.promises.get(&spot).map(|cell| Action::Advance(cell.unit, cell.next, spot.row() + cell.draws, cell.listing)),
            Message::Take(spot) => return self.promise_at(spot).map(|promised| Action::Advance(promised.unit, promised.next, spot.row() + promised.path.len() + 1, None)),
            Message::Promise(_) if self.planned() => return None,
            Message::Scrolled(offset) => {
                self.offset = offset;
                return None;
            }
            Message::Grip(target) => {
                if let Some(side) = self.edge(target) {
                    self.grip = Some(Grip { side: Some(side), from: target, click: None, shut: false, moved: false, dragging: true, over: Some(target) });
                    self.menu = None;
                }

                return None;
            }
            Message::Press(target, click) => {
                let shut = self.menu == Some(target);

                self.grip = Some(Grip { side: self.edge(target), from: target, click: Some(click), shut, moved: false, dragging: true, over: Some(target) });
                self.menu = None;

                return None;
            }
            Message::Hover(target) => {
                let grip = self.grip.as_mut().filter(|grip| grip.dragging)?;

                grip.over = Some(target);

                let (Some(side), Target::Track(_)) = (grip.side, target) else {
                    return None;
                };

                if target == grip.from {
                    return None;
                }

                let moved = self.dropped(side, target);

                if let Some(grip) = self.grip.as_mut().filter(|_| moved.is_some()) {
                    grip.moved = true;
                }

                return moved;
            }
            Message::Leave(target) => {
                if let Some(grip) = self.grip.as_mut().filter(|grip| grip.over == Some(target)) {
                    grip.over = None;
                }

                return None;
            }
            Message::Release => {
                let grip = self.grip.filter(|grip| grip.dragging)?;

                self.grip = None;

                if grip.moved {
                    return match (grip.over, grip.side) {
                        (Some(over @ Target::Promise(_)), Some(side)) => self.dropped(side, over),
                        _ => None,
                    };
                }

                return match (grip.over, grip.side) {
                    (Some(over), _) if over == grip.from => match grip.click {
                        Some(Click::Advance) => self.clicked(over),
                        Some(Click::Open(unit)) => Some(Action::Open(unit)),
                        Some(Click::Menu) => {
                            self.menu = (!grip.shut).then_some(over);
                            None
                        }
                        Some(Click::Note) | None => {
                            if grip.side.is_some() {
                                self.grip = Some(Grip { dragging: false, over: None, ..grip });
                            }

                            None
                        }
                    },
                    (Some(over), Some(side)) => self.dropped(side, over),
                    (Some(_) | None, _) => None,
                };
            }
            Message::Pick(target) => {
                let grip = self.grip.take()?;

                if target == grip.from {
                    return None;
                }

                return grip.side.and_then(|side| self.dropped(side, target));
            }
            Message::Guarantee(spot) => return self.dropped(Side::Behind, Target::Promise(spot)),
            Message::Menu(target) => {
                self.menu = if self.menu == Some(target) { None } else { Some(target) };
                return None;
            }
            Message::Pay(spot, resource) => {
                self.menu = None;
                return Some(Action::Pay(spot, resource));
            }
            Message::Fold => {
                self.menu = None;
                return None;
            }
            Message::Flip(spot) => {
                if !self.flipped.remove(&spot) {
                    self.flipped.insert(spot);
                }
            }
            Message::Peek(target) => self.peeked = Some(target),
            Message::Unpeek(target) => {
                if self.peeked == Some(target) {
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

    fn promise_alt(&self, spot: Spot) -> Option<&Promised> {
        let tile = self.tile(spot).filter(|tile| tile.alt.is_some())?;
        let variants = self.promised.get(spot.row())?.get(Self::side(spot.track()))?;

        if self.switching(tile) { variants.plain.as_ref() } else { variants.rerolled.as_ref() }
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
        self.unplanned(spot) || self.chosen.iter().any(|chosen| self.promise_at(*chosen).is_some_and(|promised| chosen.0 < spot.0 && spot.0 < promised.next.0))
    }

    fn column_x(column: usize) -> f32 {
        NUM_WIDTH + NUMBER_GAP + column as f32 * (CELL_WIDTH + COLUMN_GAP)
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
        NUM_WIDTH + NUMBER_GAP
    }

    pub(super) fn width(&self) -> f32 {
        (NUM_WIDTH + NUMBER_GAP) * 2.0 + COLUMNS as f32 * CELL_WIDTH + (COLUMNS - 1) as f32 * COLUMN_GAP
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
            color: WIRE_COLOR,
            knot: true,
        })
    }

    fn bounced(lead: Option<Spot>, before: Spot, next: Spot) -> Option<Spot> {
        lead.filter(|lead| lead.track() != before.track() && next.track() == lead.track() && next.row() == before.row())
    }

    fn badge_at(lead: Option<Spot>, before: Spot, next: Spot) -> Point {
        let border = Self::row_y(before.row()) - ROW_GAP / 2.0;
        let start = Self::column_x(Self::track_column(before.track())) + CELL_WIDTH / 2.0;
        let target = Self::column_x(Self::track_column(next.track())) + CELL_WIDTH / 2.0;

        if Self::bounced(lead, before, next).is_some() { Point::new(target, border) } else { Point::new((start + target) / 2.0, border) }
    }

    fn jump_wire(&self, lead: Option<Spot>, before: Spot, next: Spot, color: Color) -> Option<Wire> {
        if next.row() >= self.tiles.len() {
            return None;
        }

        if let Some(lead) = Self::bounced(lead, before, next) {
            let middle = Self::column_x(Self::track_column(lead.track())) + CELL_WIDTH / 2.0;

            return Some(Wire { points: vec![Point::new(middle, Self::row_y(lead.row()) + CELL_HEIGHT), Point::new(middle, Self::row_y(next.row()))], color, knot: true });
        }

        let border = Self::row_y(before.row()) - ROW_GAP / 2.0;
        let start = Self::column_x(Self::track_column(before.track())) + CELL_WIDTH / 2.0;
        let target = Self::column_x(Self::track_column(next.track())) + CELL_WIDTH / 2.0;
        let landing = Self::row_y(next.row());
        let turn = landing - ROW_GAP / 2.0;

        let mut points = Vec::new();

        match lead {
            Some(lead) if lead.track() == before.track() => points.push(Point::new(start, Self::row_y(lead.row()) + CELL_HEIGHT)),
            Some(lead) => {
                if let Some(route) = self.switch_wire(lead, before) {
                    points.extend(route.points.iter().take(route.points.len().saturating_sub(2)));
                }
            }
            None => (),
        }

        points.extend([Point::new(start, border), Point::new(target, border)]);

        if turn > border {
            points.push(Point::new(target, turn));
        }

        points.push(Point::new(target, landing));

        Some(Wire { points, color, knot: true })
    }

    fn link_wire(&self, from: Spot, to: Spot) -> Option<Wire> {
        if to.0 != from.0 + 2 {
            return self.switch_wire(from, to).map(|wire| Wire { color: PLAN_COLOR, ..wire });
        }

        if to.row() >= self.tiles.len() {
            return None;
        }

        let middle = Self::column_x(Self::track_column(from.track())) + CELL_WIDTH / 2.0;

        Some(Wire { points: vec![Point::new(middle, Self::row_y(from.row()) + CELL_HEIGHT), Point::new(middle, Self::row_y(to.row()))], color: PLAN_COLOR, knot: true })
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

            let lead = promised.path.last().copied();

            if let Some(wire) = self.jump_wire(lead, promised.before, promised.next, WIRE_COLOR) {
                wires.push(wire);
                badges.push(Badge { unit: promised.unit, at: Self::badge_at(lead, promised.before, promised.next), color: WIRE_COLOR, spot: promised.before });
            }
        }

        self.passed = passed;

        let planned: HashSet<(Spot, Spot)> = self.plan.links.iter().copied().collect();
        let mut covered = HashSet::new();

        let switches: Vec<Wire> = self
            .tiles
            .iter()
            .flatten()
            .flatten()
            .filter(|tile| self.switching(tile))
            .filter_map(|tile| {
                let alt = tile.alt.as_ref()?;
                let wire = self.switch_wire(tile.spot, alt.next)?;
                let link = (tile.spot, alt.next);

                if planned.contains(&link) {
                    covered.insert(link);
                    return Some(Wire { color: PLAN_COLOR, ..wire });
                }

                if self.plan.cells.contains_key(&tile.spot) || self.after(tile.spot) {
                    return None;
                }

                let dimmed = self.passed.contains(&tile.spot) || self.skipped(tile.spot) || self.missed.contains(&tile.spot);

                Some(Wire { color: darker(WIRE_COLOR, dimmed), ..wire })
            })
            .collect();

        wires.splice(0..0, switches);

        for (spot, reached) in &self.plan.reach {
            if reached.next.0 != spot.0 + 2
                && let Some(wire) = self.switch_wire(*spot, reached.next)
            {
                wires.push(wire);
            }
        }

        for (from, to) in &self.plan.links {
            if !covered.contains(&(*from, *to))
                && let Some(wire) = self.link_wire(*from, *to)
            {
                wires.push(wire);
            }
        }

        for jump in &self.plan.jumps {
            if let Some(wire) = self.jump_wire(jump.lead, jump.before, jump.next, PLAN_COLOR) {
                wires.push(wire);
                badges.push(Badge { unit: jump.unit, at: Self::badge_at(jump.lead, jump.before, jump.next), color: PLAN_COLOR, spot: jump.before });
            }
        }

        if let Some(end) = self.plan.end.filter(|end| end.row() < self.tiles.len()) {
            let left = Self::column_x(Self::track_column(end.track()));
            let gap = Self::row_y(end.row()) - ROW_GAP / 2.0;
            let into = Point::new(left + CELL_WIDTH / 2.0, Self::row_y(end.row()));

            for wire in wires.iter_mut().filter(|wire| wire.color == PLAN_COLOR) {
                if let Some(last) = wire.points.last_mut().filter(|last| **last == into) {
                    last.y = gap;
                    wire.knot = false;
                }
            }

            wires.push(Wire { points: vec![Point::new(Self::column_x(0), gap), Point::new(Self::column_x(COLUMNS - 1) + CELL_WIDTH, gap)], color: END_COLOR, knot: false });
        }

        for callout in self.plan.callouts.iter().filter(|callout| callout.spot.row() < self.tiles.len()) {
            let gap = Self::row_y(callout.spot.row()) - ROW_GAP / 2.0;
            let inner = Self::column_x(Self::track_column(callout.spot.track())) + CELL_WIDTH / 2.0;
            let outer = match callout.spot.track() {
                Track::A => 0.0,
                Track::B => self.width(),
            };

            wires.push(Wire { points: vec![Point::new(outer, gap), Point::new(inner, gap)], color: darker(PLAN_COLOR, callout.dimmed), knot: callout.dimmed });
        }

        self.badges = badges;
        self.peeks = self.notable();

        if self.wires != wires {
            self.wires = wires;
            self.cache.clear();
        }
    }

    fn notable(&self) -> Vec<Peek> {
        let mut peeks = Vec::new();

        for tile in self.tiles.iter().flatten().flatten() {
            let Some(promise) = tile.promise.filter(|promise| matches!(promise, Promise::FestUber | Promise::Uber | Promise::DoubleLegend | Promise::Legend)) else {
                continue;
            };

            let (unit, tier) = match (self.plan.cells.get(&tile.spot), self.plan.reach.get(&tile.spot).filter(|_| self.after(tile.spot))) {
                (Some(cell), _) => (cell.unit, cell.tier),
                (None, Some(reached)) => (reached.unit, reached.tier),
                (None, None) => (self.front(tile).0, tile.tier),
            };

            peeks.push(Peek { spot: tile.spot, unit, tier, promise });
        }

        peeks
    }

    pub(super) fn peeks(&self) -> &[Peek] {
        &self.peeks
    }

    pub(super) fn row_offset(row: usize) -> f32 {
        Self::row_y(row.saturating_sub(1))
    }

    pub(super) fn header<'a, M: 'a>(&self, width: f32, lane: f32) -> Element<'a, M> {
        let titled = |label: &'a str, width: f32| theme::bold_text(label).size(TITLE_SIZE).width(Length::Fixed(width)).align_x(Horizontal::Center);
        let mut columns = Row::new().spacing(COLUMN_GAP).align_y(Vertical::Center);

        for title in TITLES {
            columns = columns.push(titled(title, CELL_WIDTH));
        }

        let core = row![
            titled(NUMBER_TITLES[0], NUM_WIDTH),
            Space::new().width(Length::Fixed(NUMBER_GAP)),
            columns,
            Space::new().width(Length::Fixed(NUMBER_GAP)),
            titled(NUMBER_TITLES[1], NUM_WIDTH),
        ]
        .align_y(Vertical::Center);

        let mut titles = Row::new().align_y(Vertical::Center);

        if lane > 0.0 {
            titles = titles.push(titled(LANE_TITLES[0], lane));
        }

        titles = titles.push(core);

        if lane > 0.0 {
            titles = titles.push(titled(LANE_TITLES[1], lane));
        }

        container(titles).width(Length::Fixed(width)).height(Length::Fixed(HEADER_HEIGHT)).align_y(Vertical::Center).style(theme::zebra_table_header).into()
    }

    fn face<'a>(&self, units: &'a HashMap<u32, Unit>, id: u32, tier: usize, dimmed: bool, named: bool, press: Option<Message>) -> Element<'a, Message> {
        let unit = units.get(&id);
        let (width, height) = (Length::Fixed(ICON_WIDTH), Length::Fixed(ICON_HEIGHT));
        let shown = unit.and_then(|unit| if dimmed { unit.shaded.as_ref().or(unit.icon.as_ref()) } else { unit.icon.as_ref() });
        let picture: Element<'a, Message> = match shown {
            Some(handle) => iced_image(handle.clone()).width(width).height(height).into(),
            None => {
                let label = unit.map_or_else(|| id_label(units, id), |unit| unit.label.clone());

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

    fn resource_tag<'a>(&self, target: Target, spot: Spot, paid: Option<Resource>, choices: [bool; 4], dimmed: bool) -> Element<'a, Message> {
        let (mark, color) = paid.map_or((UNSET_MARK, UNSET), |paid| (glyph(paid), tinted(paid)));
        let body = disc(theme::bold_text(mark).size(TAG_SIZE).color(darker(color, dimmed)).center(), Color { a: TAG_FILL, ..Color::BLACK });

        let held = self.held(target);

        let Some(paid) = paid.filter(|_| self.plan.head.is_some()) else {
            return bottom_left(if held { gesture(body, Message::Press(target, Click::Note)) } else { body.into() });
        };

        let pressed = if held { gesture(body, Message::Press(target, Click::Menu)) } else { button(body).padding(0).style(|_: &Theme, _| button::Style::default()).on_press(Message::Menu(target)).into() };

        let menu = (self.menu == Some(target)).then(|| {
            let mut list = Column::new().spacing(LIST_SPACING).padding(LIST_PADDING).width(Length::Fill);

            for (resource, allowed) in Resource::CHOICES.into_iter().zip(choices) {
                let shown = text(named(resource)).size(MENU_SIZE).color(if allowed { tinted(resource) } else { REFUSED });

                list = list.push(button(shown).width(Length::Fill).padding(ROW_PADDING).style(row_style(paid == resource)).on_press_maybe(allowed.then_some(Message::Pay(spot, resource))));
            }

            container(list).width(Length::Fill).style(menu_style).into()
        });

        bottom_left(dropdown(pressed, menu).menu_width(MENU_WIDTH).into())
    }

    fn badged<'a>(&'a self, layers: Stack<'a, Message>, mark: Mark) -> Stack<'a, Message> {
        if !self.plan.active {
            return layers;
        }

        let spot = match mark.target {
            Target::Track(spot) | Target::Promise(spot) => spot,
        };

        let layers = layers.push(self.resource_tag(mark.target, spot, mark.paid, mark.choices, mark.dimmed));

        let Some(met) = self.plan.targets.get(&mark.unit).copied() else {
            return layers;
        };

        let wish = match (mark.lit, met) {
            (Some(true), _) => Wish::Fills,
            (Some(false), _) | (None, true) => Wish::Met,
            (None, false) => Wish::Wanted,
        };

        layers.push(target_tag(wish, mark.dimmed, self.held(mark.target).then_some(Message::Press(mark.target, Click::Note))))
    }

    fn droppable<'a>(&self, content: Element<'a, Message>, target: Target) -> Element<'a, Message> {
        let Some(grip) = self.grip else {
            return content;
        };

        let area = mouse_area(Space::new().width(Length::Fixed(CELL_WIDTH)).height(Length::Fixed(CELL_HEIGHT))).on_enter(Message::Hover(target)).on_exit(Message::Leave(target));
        let area = match (grip.dragging, grip.side) {
            (true, Some(_)) => area.interaction(mouse::Interaction::Grabbing),
            (true, None) => area.interaction(mouse::Interaction::Pointer),
            (false, _) => area.on_press(Message::Pick(target)).interaction(mouse::Interaction::Pointer),
        };

        stack![content, area].width(Length::Fixed(CELL_WIDTH)).height(Length::Fixed(CELL_HEIGHT)).into()
    }

    fn tile_view<'a>(&'a self, tile: &'a Tile, units: &'a HashMap<u32, Unit>, owning: Owning<'a>) -> Element<'a, Message> {
        let target = Target::Track(tile.spot);

        if let Some(cell) = self.plan.cells.get(&tile.spot) {
            let edge = if self.armed(target) { PLAN_COLOR } else { tile.promise.map_or_else(|| tier_color(cell.tier), promise_color) };

            let mut layers: Stack<'a, Message> = Stack::new()
                .width(Length::Fixed(CELL_WIDTH))
                .height(Length::Fixed(CELL_HEIGHT))
                .push(self.grab(frame(edge, false, owning.has(cell.unit)), target))
                .push(at(ICON_X, ICON_Y, self.face(units, cell.unit, cell.tier, false, true, self.pressed(target, cell.entry))))
                .push(self.info(target, cell.unit, tier_note(cell.tier)))
                .push(claim(owning, cell.unit, Place::Track(tile.spot), false));

            if let Some(promise) = tile.promise {
                layers = layers.push(top_right(hover_hint(self.noted(target, INFO, true, Color { a: TAG_FILL, ..Color::BLACK }), promise_note(promise))));
            }

            let layers = self.badged(layers, Mark::planned(target, cell));

            return self.droppable(layers.into(), target);
        }

        if self.after(tile.spot) {
            return match self.plan.reach.get(&tile.spot) {
                Some(reached) => self.reach_view(tile, reached, units, owning),
                None => self.plain_view(tile, units, owning, true),
            };
        }

        self.plain_view(tile, units, owning, false)
    }

    fn reach_view<'a>(&'a self, tile: &'a Tile, reached: &'a Reached, units: &'a HashMap<u32, Unit>, owning: Owning<'a>) -> Element<'a, Message> {
        let target = Target::Track(tile.spot);
        let edge = if self.armed(target) { PLAN_COLOR } else { tile.promise.map_or_else(|| tier_color(reached.tier), promise_color) };

        let mut layers: Stack<'a, Message> = Stack::new()
            .width(Length::Fixed(CELL_WIDTH))
            .height(Length::Fixed(CELL_HEIGHT))
            .push(self.grab(frame(edge, false, owning.has(reached.unit)), target))
            .push(at(ICON_X, ICON_Y, self.face(units, reached.unit, reached.tier, false, true, self.pressed(target, false))))
            .push(self.info(target, reached.unit, tier_note(reached.tier)))
            .push(claim(owning, reached.unit, Place::Track(tile.spot), false));

        if let Some(promise) = tile.promise {
            layers = layers.push(top_right(hover_hint(self.noted(target, INFO, true, Color { a: TAG_FILL, ..Color::BLACK }), promise_note(promise))));
        }

        let layers = self.badged(layers, Mark::plain(target, reached.unit, false));

        self.droppable(layers.into(), target)
    }

    fn plain_view<'a>(&'a self, tile: &'a Tile, units: &'a HashMap<u32, Unit>, owning: Owning<'a>, unreachable: bool) -> Element<'a, Message> {
        let passed = unreachable || self.passed.contains(&tile.spot) || self.missed.contains(&tile.spot);
        let faded = passed || self.skipped(tile.spot);
        let switching = self.switching(tile);
        let (front, _) = self.front(tile);
        let advance = (!self.planned()).then_some(Message::Advance(tile.spot));
        let mut layers: Stack<'a, Message> = Stack::new().width(Length::Fixed(CELL_WIDTH)).height(Length::Fixed(CELL_HEIGHT));

        layers = layers.push(frame(tile.promise.map_or_else(|| tier_color(tile.tier), promise_color), passed, owning.has(front)));

        let info = || icon_top(hover_hint(tag(INFO, true, opened(front)), tier_note(tile.tier)));

        match &tile.alt {
            None => layers = layers.push(at(ICON_X, ICON_Y, self.face(units, front, tile.tier, faded, true, advance))).push(info()).push(claim(owning, front, Place::Track(tile.spot), faded)),
            Some(alt) => {
                let back = if switching { tile.unit } else { alt.unit };
                let peeked = self.peeked == Some(Target::Track(tile.spot));
                let back_face = at(ICON_X + STACK_X, ICON_Y + STACK_Y, self.face(units, back, tile.tier, true, peeked, None));
                let front_face = at(ICON_X, ICON_Y, self.face(units, front, tile.tier, faded, !peeked, advance));

                layers = if peeked {
                    layers.push(front_face).push(info()).push(claim(owning, front, Place::Track(tile.spot), faded)).push(back_face)
                } else {
                    layers.push(back_face).push(front_face).push(info()).push(claim(owning, front, Place::Track(tile.spot), faded))
                };

                let spot = tile.spot;

                layers = peekers(layers, Target::Track(spot), peeked).push(bottom_right(tag(SWAP, true, Some(Message::Flip(spot)))));
            }
        }

        if let Some(promise) = tile.promise {
            layers = layers.push(top_right(hover_hint(tag(INFO, true, None), promise_note(promise))));
        }

        let target = Target::Track(tile.spot);
        let layers = self.badged(layers, Mark::plain(target, front, faded));

        self.droppable(layers.into(), target)
    }

    fn promise_view<'a>(&'a self, spot: Spot, promised: &'a Promised, units: &'a HashMap<u32, Unit>, owning: Owning<'a>, unreachable: bool) -> Element<'a, Message> {
        let chosen = self.chosen.contains(&spot);
        let blocked = unreachable || self.blocked(spot);
        let fill = if chosen { WIRE_COLOR } else { Color { a: TAG_FILL, ..Color::BLACK } };
        let note = if self.draws == STEP_UP_DRAW { FIFTEEN_NOTE } else { ELEVEN_NOTE };
        let free = !self.planned();

        let target = Target::Promise(spot);
        let back = self.promise_alt(spot).filter(|other| other.unit != promised.unit);
        let peeked = back.is_some() && self.peeked == Some(target);
        let front = at(ICON_X, ICON_Y, self.face(units, promised.unit, promised.tier, blocked, !peeked, free.then_some(Message::Take(spot))));
        let info = icon_top(hover_hint(tag(INFO, true, opened(promised.unit)), tier_note(promised.tier)));
        let owned = claim(owning, promised.unit, Place::Promise(spot), blocked);
        let mut layers: Stack<'a, Message> = Stack::new().width(Length::Fixed(CELL_WIDTH)).height(Length::Fixed(CELL_HEIGHT)).push(frame(tier_color(promised.tier), blocked, owning.has(promised.unit)));

        layers = match back {
            None => layers.push(front).push(info).push(owned),
            Some(other) => {
                let back_face = at(ICON_X + STACK_X, ICON_Y + STACK_Y, self.face(units, other.unit, other.tier, true, peeked, None));
                let layers = if peeked { layers.push(front).push(info).push(owned).push(back_face) } else { layers.push(back_face).push(front).push(info).push(owned) };

                peekers(layers, target, peeked)
            }
        };

        let layers = layers
            .push(top_right(hover_hint(tag(INFO, true, None), note)))
            .push(bottom_right(filled_tag(PROMISE, false, free.then_some(Message::Promise(spot)), darker(fill, blocked && !chosen))));
        let layers = self.badged(layers, Mark::plain(target, promised.unit, blocked));

        self.droppable(layers.into(), target)
    }

    fn offer_view<'a>(&'a self, spot: Spot, offer: &'a Offer, head: Head, units: &'a HashMap<u32, Unit>, owning: Owning<'a>) -> Element<'a, Message> {
        let note = if self.draws == STEP_UP_DRAW { FIFTEEN_NOTE } else { ELEVEN_NOTE };
        let press = head.open.then_some(Message::Guarantee(spot));

        let layers = stack![
            frame(tier_color(offer.tier), false, owning.has(offer.unit)),
            at(ICON_X, ICON_Y, self.face(units, offer.unit, offer.tier, false, true, None)),
            icon_top(hover_hint(tag(INFO, true, opened(offer.unit)), tier_note(offer.tier))),
            claim(owning, offer.unit, Place::Promise(spot), false),
            top_right(hover_hint(tag(INFO, true, None), note)),
            bottom_right(filled_tag(PROMISE, false, press, Color { a: TAG_FILL, ..Color::BLACK })),
        ]
        .width(Length::Fixed(CELL_WIDTH))
        .height(Length::Fixed(CELL_HEIGHT));

        let target = Target::Promise(spot);
        let layers = self.badged(layers, Mark::plain(target, offer.unit, false));

        self.droppable(layers.into(), target)
    }

    fn planned_view<'a>(&'a self, spot: Spot, cell: &'a PlanCell, units: &'a HashMap<u32, Unit>, owning: Owning<'a>) -> Element<'a, Message> {
        let note = if cell.draws == STEP_UP_DRAW { FIFTEEN_NOTE } else { ELEVEN_NOTE };
        let target = Target::Promise(spot);
        let edge = if self.armed(target) { PLAN_COLOR } else { tier_color(cell.tier) };

        let layers = stack![
            self.grab(frame(edge, false, owning.has(cell.unit)), target),
            at(ICON_X, ICON_Y, self.face(units, cell.unit, cell.tier, false, true, self.pressed(target, true))),
            self.info(target, cell.unit, tier_note(cell.tier)),
            claim(owning, cell.unit, Place::Promise(spot), false),
            top_right(hover_hint(self.noted(target, INFO, true, Color { a: TAG_FILL, ..Color::BLACK }), note)),
            bottom_right(self.noted(target, PROMISE, false, PLAN_COLOR)),
        ]
        .width(Length::Fixed(CELL_WIDTH))
        .height(Length::Fixed(CELL_HEIGHT));

        let layers = self.badged(layers, Mark::planned(target, cell));

        self.droppable(layers.into(), target)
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

    fn callout<'a>(&self, callout: &'a Callout, lane: f32, size: Size) -> Element<'a, Message> {
        let left = callout.spot.track() == Track::A;
        let room = (lane - CONNECT - LANE_PAD).max(0.0);
        let mut body = Column::new().spacing(2).width(Length::Fixed(room)).align_x(Alignment::Center);

        if room >= CALLOUT_ART as f32
            && let Some(handle) = &callout.art
        {
            body = body.push(iced_image(handle.clone()));
        }

        let dimmed = callout.dimmed;
        let edge = darker(PLAN_COLOR, dimmed);

        body = body
            .push(
                text(callout.name.as_str())
                    .size(CALLOUT_NAME)
                    .width(Length::Fill)
                    .align_x(Horizontal::Center)
                    .style(move |theme: &Theme| text::Style { color: Some(darker(theme.palette().text, dimmed)) }),
            )
            .push(
                text(callout.range.as_str())
                    .size(CALLOUT_RANGE)
                    .width(Length::Fill)
                    .align_x(Horizontal::Center)
                    .style(move |theme: &Theme| text::Style { color: Some(darker(theme::weak_text_color(theme), dimmed)) }),
            );

        let card = container(body).padding(CALLOUT_PAD).style(move |theme: &Theme| container::Style {
            background: Some(theme.palette().background.into()),
            border: Border { color: edge, width: OUTLINE, radius: RADIUS.into() },
            ..container::Style::default()
        });

        let bar = container(Space::new()).width(Length::Fixed(CONNECT)).height(Length::Fixed(WIRE)).style(move |_: &Theme| container::Style { background: Some(edge.into()), ..container::Style::default() });
        let content = if left { row![card, bar] } else { row![bar, card] };
        let x = if left { 0.0 } else { lane + self.width() };

        container(
            container(content.align_y(Alignment::Center))
                .width(Length::Fixed(lane))
                .height(Length::Fixed(CELL_HEIGHT))
                .align_y(Alignment::Center)
                .align_x(if left { Alignment::End } else { Alignment::Start }),
        )
        .padding(Padding::default().left(x).top((Self::row_y(callout.spot.row()) - ROW_GAP / 2.0 - CELL_HEIGHT / 2.0).max(0.0)))
        .width(Length::Fixed(size.width))
        .height(Length::Fixed(size.height))
        .into()
    }

    pub(super) fn view<'a>(&'a self, units: &'a HashMap<u32, Unit>, owning: Owning<'a>, viewport: f32, lane: f32) -> Element<'a, Message> {
        let RowWindow { range, pad_before, pad_after } = row_window::compute_with(self.tiles.len(), viewport, self.offset, CELL_HEIGHT, ROW_GAP);
        let visible = range.clone();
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
                let head = self.plan.head.filter(|head| spot >= head.spot);

                match (self.plan.promises.get(&spot), head, self.plan.offers.get(&spot)) {
                    (Some(cell), _, _) => self.planned_view(spot, cell, units, owning),
                    (None, Some(head), Some(offer)) => self.offer_view(spot, offer, head, units, owning),
                    (None, head, None | Some(_)) => self.promise_at(spot).map_or_else(vacant, |promised| self.promise_view(spot, promised, units, owning, head.is_some())),
                }
            };

            rows = rows.push(
                row![
                    Self::number(row),
                    Space::new().width(Length::Fixed(NUMBER_GAP)),
                    Row::new().spacing(COLUMN_GAP).push(tile(0)).push(promised(Track::A)).push(promised(Track::B)).push(tile(1)),
                    Space::new().width(Length::Fixed(NUMBER_GAP)),
                    Self::number(row),
                ],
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
                None => container(text(unit.map_or_else(|| id_label(units, badge.unit), |unit| unit.label.clone())).size(FALLBACK_SIZE).center())
                    .center_x(Length::Fixed(BADGE_WIDTH))
                    .center_y(Length::Fixed(BADGE_HEIGHT))
                    .into(),
            };

            let edge = if owning.has(badge.unit) { OWNED_TINT } else { badge.color };
            let backed = container(picture).style(|theme: &Theme| container::Style {
                background: Some(theme.palette().background.into()),
                border: Border::default().rounded(4.0),
                ..container::Style::default()
            });
            let rim = container(Space::new()).width(Length::Fixed(BADGE_WIDTH)).height(Length::Fixed(BADGE_HEIGHT)).style(move |_: &Theme| container::Style {
                border: Border { color: edge, width: OUTLINE + 1.0, radius: 4.0.into() },
                ..container::Style::default()
            });
            let outlined = stack![backed, rim].width(Length::Fixed(BADGE_WIDTH)).height(Length::Fixed(BADGE_HEIGHT));

            let named: Element<'a, Message> = match unit {
                Some(unit) => hover_hint(outlined, unit.label.as_str()),
                None => outlined.into(),
            };

            let shown: Element<'a, Message> = if badge.unit < FUTURE_BASE {
                let mark = own_button(owning, badge.unit, Place::Badge(badge.spot), TAG, false, Message::Claim);
                let corner = container(mark).width(Length::Fixed(BADGE_WIDTH)).height(Length::Fixed(BADGE_HEIGHT)).align_x(Horizontal::Right).align_y(Vertical::Bottom).padding(ICON_INSET);

                stack![named, corner].into()
            } else {
                named
            };

            layers = layers.push(container(shown).padding(placed).width(Length::Fixed(size.width)).height(Length::Fixed(size.height)));
        }

        if let (Some(end), Some((said, tone))) = (self.plan.end, &self.plan.verdict)
            && end.row() < self.tiles.len()
        {
            let gap = Self::row_y(end.row()) - ROW_GAP / 2.0;
            let label = theme::bold_text(said.as_str()).size(VERDICT_SIZE).style(toned(*tone));
            let boxed = container(label).padding([0.0, VERDICT_PAD]).height(Length::Fixed(VERDICT_HEIGHT)).align_y(Vertical::Center).style(|theme: &Theme| container::Style {
                background: Some(theme.palette().background.into()),
                border: Border { color: END_COLOR, width: OUTLINE, radius: ICON_RADIUS.into() },
                ..container::Style::default()
            });

            layers = layers.push(
                container(boxed)
                    .padding(Padding::default().left(self.margin()).right(self.margin()).top((gap - VERDICT_HEIGHT / 2.0).max(0.0)))
                    .width(Length::Fixed(size.width))
                    .height(Length::Fixed(size.height))
                    .align_x(Horizontal::Center),
            );
        }

        if lane <= 0.0 {
            return layers.into();
        }

        let whole = Size::new(size.width + lane * 2.0, size.height);
        let mut framed = stack![container(layers).padding(Padding::default().left(lane))].width(Length::Fixed(whole.width)).height(Length::Fixed(whole.height));

        for callout in self.plan.callouts.iter().filter(|callout| visible.contains(&callout.spot.row())) {
            framed = framed.push(self.callout(callout, lane, whole));
        }

        framed.into()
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

                frame.stroke(&path, Stroke::default().with_color(wire.color).with_width(WIRE).with_line_join(canvas::LineJoin::Round).with_line_cap(canvas::LineCap::Round));

                if let Some(end) = rest.last().filter(|_| wire.knot) {
                    frame.fill(&Path::circle(*end, KNOT), wire.color);
                }
            }
        })]
    }
}
