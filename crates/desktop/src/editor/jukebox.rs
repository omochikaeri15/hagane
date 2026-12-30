use std::sync::Arc;
use std::thread;
use std::time::Duration;

use iced::alignment::Vertical;
use iced::futures::channel::mpsc::unbounded;
use iced::widget::{button, container, row, scrollable, space, Column};
use iced::{Element, Length, Padding, Size, Subscription, Task, Theme};
use tracing::warn;

use foundry::common::files::player::{self as tape, Song, Transport, UNMEASURED};
use foundry::common::layout;
use foundry::{Vault, Vfs};

use crate::app::theme;
use crate::common::row_window::{self, RowWindow};
use crate::systems::player::{self, Look};
use crate::widget::{hover_hint, popup, smooth_scroll};

use super::figures::Subject;
use super::Seat;

const SIZE: Size = Size::new(layout::JUKEBOX_WIDTH, layout::JUKEBOX_HEIGHT);
const POPUP: popup::Spec = popup::Spec::new(popup::Kind::MusicPick, SIZE);

const BODY_PADDING: f32 = layout::JUKEBOX_PADDING;
const ROW_PADDING: f32 = layout::JUKEBOX_ROW_PADDING;
const ROW_GAP: f32 = layout::JUKEBOX_ROW_GAP;
const ROW_HEIGHT: f32 = layout::PLAYER_HEIGHT + ROW_PADDING * 2.0;
const ROW_PITCH: f32 = ROW_HEIGHT + ROW_GAP;
const ID_WIDTH: f32 = layout::JUKEBOX_ID_WIDTH;
const ID_SIZE: f32 = layout::JUKEBOX_ID_SIZE;

pub(super) fn kind() -> popup::Kind {
    POPUP.kind()
}

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    Chose(u32),
    Row(u32, player::Message),
    Deck(player::Message),
    Scrolled(f32),
    Measured(u64, u32, Option<Duration>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Aim {
    pub(super) seat: Seat,
    pub(super) subject: Subject,
    pub(super) index: usize,
}

struct Entry {
    song: Song,
    label: String,
    start: String,
    total: String,
    measured: bool,
}

impl Entry {
    fn timed(&mut self, length: Option<Duration>) {
        let transport = Transport::new(length);

        self.start = transport.elapsed();
        self.total = if transport.seekable() { transport.total() } else { UNMEASURED.to_owned() };
        self.measured = true;
    }
}

#[derive(Default)]
pub(super) struct State {
    frame: popup::State,
    aim: Option<Aim>,
    title: String,
    entries: Vec<Entry>,
    stamp: u64,
    wanted: bool,
    deck: player::State,
    live: Option<u32>,
    offset: f32,
}

impl State {
    pub(super) fn open(&mut self, aim: Aim, title: String, vfs: &Vfs) {
        self.frame = popup::cascaded(1);
        self.offset = 0.0;
        self.aim = Some(aim);
        self.title = title;
        self.silence();

        let stamp = vfs.fingerprint();

        if stamp == self.stamp && !self.entries.is_empty() {
            return;
        }

        self.entries = tape::songs(vfs)
            .into_iter()
            .map(|song| Entry {
                label: song.label(),
                start: Transport::default().elapsed(),
                total: UNMEASURED.to_owned(),
                measured: false,
                song,
            })
            .collect();
        self.stamp = stamp;
        self.wanted = !self.entries.is_empty();
    }

    pub(super) fn close(&mut self) {
        self.silence();
        self.aim = None;
        self.offset = 0.0;
    }

    fn silence(&mut self) {
        self.deck.close();
        self.live = None;
    }

    pub(super) fn aim(&self) -> Option<Aim> {
        self.aim
    }

    pub(super) fn raised(&self) -> u64 {
        self.frame.raised()
    }

    pub(super) fn subscription(&self) -> Subscription<Message> {
        match self.aim {
            Some(_) => self.deck.subscription().map(Message::Deck),
            None => Subscription::none(),
        }
    }

    pub(super) fn furnish(&mut self, vault: &Arc<Vault>) -> Task<Message> {
        if !std::mem::take(&mut self.wanted) {
            return Task::none();
        }

        let songs: Vec<Song> = self.entries.iter().filter(|entry| !entry.measured).map(|entry| entry.song.clone()).collect();
        let (stamp, vault) = (self.stamp, Arc::clone(vault));
        let (tx, rx) = unbounded();

        thread::spawn(move || {
            for song in songs {
                let length = read(&vault.vfs, &song.file).and_then(|bytes| tape::length(&bytes));

                if tx.unbounded_send(Message::Measured(stamp, song.id, length)).is_err() {
                    return;
                }
            }
        });

        Task::stream(rx)
    }

    fn cue(&mut self, id: u32, vfs: &Vfs) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.song.id == id) else {
            return false;
        };

        let Some(bytes) = read(vfs, &entry.song.file) else {
            return false;
        };

        entry.timed(tape::length(&bytes));
        self.deck.load(entry.song.file.clone(), bytes);
        self.live = Some(id);

        true
    }

    pub(super) fn update(&mut self, message: Message, vfs: &Vfs) -> Option<u32> {
        match message {
            Message::Popup(msg) => {
                if self.frame.update(msg, POPUP) {
                    self.close();
                }
            }
            Message::Chose(id) => return self.aim.map(|_| id),
            Message::Row(_, msg @ (player::Message::Repeat | player::Message::Volume)) | Message::Deck(msg) => self.deck.update(msg),
            Message::Row(id, msg) => {
                if self.live == Some(id) || self.cue(id, vfs) {
                    self.deck.update(msg);
                }
            }
            Message::Scrolled(offset) => self.offset = offset,
            Message::Measured(stamp, id, length) => {
                if stamp == self.stamp
                    && let Some(entry) = self.entries.iter_mut().find(|entry| entry.song.id == id && !entry.measured)
                {
                    entry.timed(length);
                }
            }
        }

        None
    }

    pub(super) fn view(&self, window: Size, held: Option<u32>) -> Option<Element<'_, Message>> {
        self.aim?;

        let height = self.frame.body_height(POPUP, window);

        Some(self.frame.view(&self.title, POPUP, window, Message::Popup, move || self.body(height, held), None))
    }

    fn body(&self, height: f32, held: Option<u32>) -> Element<'_, Message> {
        let RowWindow { range, pad_before, pad_after } = row_window::compute_with(self.entries.len(), height - BODY_PADDING, self.offset, ROW_PITCH, 0.0);
        let mut list = Column::with_capacity(range.len() + 2);

        if pad_before > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_before)));
        }

        for entry in self.entries.get(range).unwrap_or_default() {
            list = list.push(self.line(entry, held == Some(entry.song.id)));
        }

        if pad_after > 0.0 {
            list = list.push(space().height(Length::Fixed(pad_after)));
        }

        let seated = container(list).width(Length::Fill).padding(Padding::ZERO.top(BODY_PADDING).left(BODY_PADDING).right(BODY_PADDING));

        smooth_scroll(
            scrollable(seated)
                .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .into()
    }

    fn line<'a>(&'a self, entry: &'a Entry, held: bool) -> Element<'a, Message> {
        let id = entry.song.id;
        let badge = button(theme::bold_text(entry.label.as_str()).size(ID_SIZE).width(Length::Fill).height(Length::Fill).center())
            .width(Length::Fixed(ID_WIDTH))
            .height(Length::Fixed(layout::PLAYER_HEIGHT))
            .padding(0)
            .style(move |theme: &Theme, status| theme::toggle_button(theme, status, held))
            .on_press(Message::Chose(id));

        let strip = (self.live == Some(id))
            .then(|| self.deck.bar())
            .flatten()
            .unwrap_or_else(|| self.deck.strip(Look { playing: false, refused: false, fraction: 0.0, elapsed: &entry.start, total: &entry.total }))
            .map(move |msg| Message::Row(id, msg));

        let seated = container(row![hover_hint(badge, entry.song.file.as_str()), strip].spacing(layout::PLAYER_GAP).align_y(Vertical::Center))
            .width(Length::Fill)
            .padding(ROW_PADDING)
            .style(theme::card_container);

        container(seated).height(Length::Fixed(ROW_PITCH)).into()
    }
}

fn read(vfs: &Vfs, file: &str) -> Option<Arc<[u8]>> {
    let path = vfs.find(file)?;

    vfs.source(&path).read().inspect_err(|err| warn!(file, "Music list could not read a song: {}", err)).ok()
}
