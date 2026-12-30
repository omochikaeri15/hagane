use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use iced::alignment::{Horizontal, Vertical};
use iced::futures::channel::mpsc::unbounded;
use iced::widget::image::Handle;
use iced::widget::{button, container, image as iced_image, scrollable, space, stack, Column, Row};
use iced::{Border, ContentFit, Element, Length, Padding, Size, Task, Theme};

use foundry::common::layout;
use foundry::domains::utilities::background::{self as builder, Catalog};
use foundry::domains::utilities::castle;
use foundry::{Vault, Vfs};

use crate::app::theme;
use crate::common::row_window::{self, RowWindow};
use crate::widget::{chip, popup, smooth_scroll};

use super::ground::{BACKGROUND_TITLE, CASTLE_TITLE};
use super::Seat;

const CARD_GAP: f32 = layout::GALLERY_GAP;
const CARD_RADIUS: f32 = layout::GALLERY_RADIUS;
const CARD_RING: f32 = layout::GALLERY_RING;
const BODY_PADDING: f32 = layout::GALLERY_PADDING;
const BAR_RESERVE: f32 = layout::GALLERY_BAR;
const TAG_INSET: f32 = layout::GALLERY_TAG_INSET;
const POPUP_HEIGHT: f32 = layout::GALLERY_HEIGHT;
const BACKGROUND_CARD: Size = Size::new(layout::GALLERY_BACKGROUND_WIDTH, layout::GALLERY_BACKGROUND_HEIGHT);
const BACKGROUND_ACROSS: f32 = layout::GALLERY_BACKGROUND_ACROSS;
const CASTLE_CARD: Size = Size::new(layout::GALLERY_CASTLE_WIDTH, layout::GALLERY_CASTLE_HEIGHT);
const CASTLE_INSET: f32 = layout::GALLERY_CASTLE_INSET;
const CASTLE_ACROSS: f32 = layout::GALLERY_CASTLE_ACROSS;

const fn sized(card: Size, across: f32) -> Size {
    Size::new(card.width * across + CARD_GAP * (across - 1.0) + BODY_PADDING * 2.0 + BAR_RESERVE + layout::GALLERY_FRAME * 2.0, POPUP_HEIGHT)
}

const BACKGROUND_POPUP: popup::Spec = popup::Spec::new(popup::Kind::BackgroundPick, sized(BACKGROUND_CARD, BACKGROUND_ACROSS));
const CASTLE_POPUP: popup::Spec = popup::Spec::new(popup::Kind::CastlePick, sized(CASTLE_CARD, CASTLE_ACROSS));

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shelf {
    Backgrounds,
    Castles,
}

impl Shelf {
    fn spec(self) -> popup::Spec {
        match self {
            Shelf::Backgrounds => BACKGROUND_POPUP,
            Shelf::Castles => CASTLE_POPUP,
        }
    }

    pub(super) fn kind(self) -> popup::Kind {
        self.spec().kind()
    }

    fn title(self) -> &'static str {
        match self {
            Shelf::Backgrounds => BACKGROUND_TITLE,
            Shelf::Castles => CASTLE_TITLE,
        }
    }

    fn card(self) -> Size {
        match self {
            Shelf::Backgrounds => BACKGROUND_CARD,
            Shelf::Castles => CASTLE_CARD,
        }
    }

    fn pitch(self) -> f32 {
        self.card().height + CARD_GAP
    }

    fn listed(self, vfs: &Vfs) -> Vec<u32> {
        match self {
            Shelf::Backgrounds => Catalog::scan(vfs).ids,
            Shelf::Castles => castle::ids(vfs),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Chose(u32),
    Scrolled(f32),
    Drawn(u64, u32, Handle),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Aim {
    pub(super) seat: Seat,
    pub(super) row: usize,
    pub(super) column: usize,
}

pub(super) struct State {
    shelf: Shelf,
    variant: i32,
    frame: popup::State,
    aim: Option<Aim>,
    ids: Vec<u32>,
    stills: HashMap<u32, Handle>,
    stamp: u64,
    wanted: bool,
    halt: Option<Arc<AtomicBool>>,
    offset: f32,
}

impl State {
    pub(super) fn new(shelf: Shelf) -> Self {
        State { shelf, variant: 0, frame: popup::State::default(), aim: None, ids: Vec::new(), stills: HashMap::new(), stamp: 0, wanted: false, halt: None, offset: 0.0 }
    }

    pub(super) fn open(&mut self, aim: Aim, place: Option<u32>, vfs: &Vfs) {
        self.frame = popup::cascaded(1);
        self.offset = 0.0;
        self.aim = Some(aim);

        let stamp = vfs.fingerprint();
        let variant = place.map_or(0, |place| castle::variant(vfs, place));

        if stamp == self.stamp && variant == self.variant && !self.ids.is_empty() {
            return;
        }

        self.stop();
        self.stills.clear();
        self.ids = self.shelf.listed(vfs);
        self.variant = variant;
        self.stamp = stamp;
        self.wanted = !self.ids.is_empty();
    }

    pub(super) fn close(&mut self) {
        self.stop();
        self.aim = None;
        self.ids.clear();
        self.stills.clear();
        self.wanted = false;
        self.offset = 0.0;
    }

    pub(super) fn aim(&self) -> Option<Aim> {
        self.aim
    }

    pub(super) fn raised(&self) -> u64 {
        self.frame.raised()
    }

    fn stop(&mut self) {
        if let Some(halt) = self.halt.take() {
            halt.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn furnish(&mut self, vault: &Arc<Vault>, density: f32) -> Task<Message> {
        if !std::mem::take(&mut self.wanted) {
            return Task::none();
        }

        let density = if density.is_finite() && density > 1.0 { density } else { 1.0 };
        let (shelf, variant, card) = (self.shelf, self.variant, self.shelf.card());
        let (ids, stamp, vault) = (self.ids.clone(), self.stamp, Arc::clone(vault));
        let halt = Arc::new(AtomicBool::new(false));
        let (tx, rx) = unbounded();

        self.halt = Some(Arc::clone(&halt));

        thread::spawn(move || {
            let emit = |still: builder::Still| {
                let handle = Handle::from_rgba(still.width, still.height, still.pixels);
                let _ = tx.unbounded_send(Message::Drawn(stamp, still.id, handle));
            };

            match shelf {
                Shelf::Backgrounds => builder::stills(&vault.vfs, &ids, (card.width * density).ceil() as u32, emit, &halt),
                Shelf::Castles => castle::stills(&vault.vfs, &ids, variant, ((card.height - CASTLE_INSET * 2.0) * density).ceil() as u32, emit, &halt),
            }
        });

        Task::stream(rx)
    }

    pub(super) fn update(&mut self, message: Message) -> Option<u32> {
        match message {
            Message::Popup(msg) => {
                if self.frame.update(msg, self.shelf.spec()) {
                    self.close();
                }
            }
            Message::Chose(id) => return self.aim.map(|_| id),
            Message::Scrolled(offset) => self.offset = offset,
            Message::Drawn(stamp, id, handle) => {
                if stamp == self.stamp && self.aim.is_some() {
                    self.stills.insert(id, handle);
                }
            }
        }

        None
    }

    pub(super) fn view(&self, window: Size, held: Option<u32>) -> Option<Element<'_, Message>> {
        self.aim?;

        let spec = self.shelf.spec();
        let width = self.frame.body_width(spec, window);
        let height = self.frame.body_height(spec, window);

        Some(self.frame.view(self.shelf.title(), spec, window, Message::Popup, move || self.body(width, height, held), None))
    }

    fn body(&self, width: f32, height: f32, held: Option<u32>) -> Element<'_, Message> {
        let (card, pitch) = (self.shelf.card(), self.shelf.pitch());
        let room = (width - BODY_PADDING * 2.0 - BAR_RESERVE).max(card.width);
        let across = (((room + CARD_GAP) / (card.width + CARD_GAP)).floor() as usize).max(1);
        let lines = self.ids.len().div_ceil(across);
        let RowWindow { range, pad_before, pad_after } = row_window::compute_with(lines, height - BODY_PADDING, self.offset, pitch, 0.0);
        let mut list = Column::with_capacity(range.len() + 2);

        if pad_before > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_before)));
        }

        for line in range {
            let mut cards = Row::new().spacing(CARD_GAP).height(Length::Fixed(pitch));

            for id in self.ids.iter().skip(line * across).take(across) {
                cards = cards.push(self.card(*id, held == Some(*id)));
            }

            list = list.push(cards);
        }

        if pad_after > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_after)));
        }

        let seated = container(list).width(Length::Fill).center_x(Length::Fill).padding(Padding::ZERO.top(BODY_PADDING).left(BODY_PADDING).right(BODY_PADDING));

        smooth_scroll(
            scrollable(seated)
                .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .into()
    }

    fn card(&self, id: u32, held: bool) -> Element<'_, Message> {
        let card = self.shelf.card();
        let (wide, tall) = (Length::Fixed(card.width), Length::Fixed(card.height));
        let face: Element<'_, Message> = match (self.stills.get(&id), self.shelf) {
            (Some(handle), Shelf::Backgrounds) => iced_image(handle.clone()).width(wide).height(tall).border_radius(CARD_RADIUS).into(),
            (Some(handle), Shelf::Castles) => container(iced_image(handle.clone()).content_fit(ContentFit::Contain))
                .width(wide)
                .height(tall)
                .padding(CASTLE_INSET)
                .center_x(wide)
                .center_y(tall)
                .style(theme::card_container)
                .into(),
            (None, _) => container(space()).width(wide).height(tall).style(theme::placeholder_box).into(),
        };

        let tag = container(chip(id.to_string(), layout::GALLERY_TAG_SIZE))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(TAG_INSET)
            .align_x(Horizontal::Right)
            .align_y(Vertical::Bottom);

        let ring = container(space()).width(Length::Fill).height(Length::Fill).style(move |theme: &Theme| container::Style {
            border: Border { color: theme.palette().primary, width: if held { CARD_RING } else { 0.0 }, radius: CARD_RADIUS.into() },
            ..container::Style::default()
        });

        let tile = stack![face, ring, tag].width(wide).height(tall);

        button(tile)
            .padding(0)
            .style(|_: &Theme, _| button::Style::default())
            .on_press(Message::Chose(id))
            .into()
    }
}
