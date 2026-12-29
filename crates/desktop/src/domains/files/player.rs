use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{button, container, row, slider, space, text, Button, Container};
use iced::time::Instant;
use iced::{font, window, Element, Font, Length, Padding, Pixels, Subscription, Theme};
use tracing::warn;

use codex::files::sound;
use foundry::common::files::player::{self, Loudness, Repeat, Transport};
use foundry::common::layout;

use crate::app::state::SandboxVolume;
use crate::app::theme;
use crate::common::fonts;
use crate::systems::host::Audition;

pub(super) use foundry::common::files::player::plays;

const SCRUB_STEP: f32 = 1.0 / player::STEPS as f32;
const LOOP_DROP: f32 = 1.0;
const BOLD: Font = Font { weight: font::Weight::Bold, ..Font::DEFAULT };

#[derive(Debug, Clone)]
pub enum Message {
    Toggle,
    Scrubbed(f32),
    Released,
    Repeat,
    Volume,
    Tick(Instant),
}

struct Track {
    name: String,
    bytes: Arc<[u8]>,
    transport: Transport,
    elapsed: String,
    total: String,
    refused: bool,
}

#[derive(Default)]
pub(super) struct State {
    audition: Audition,
    track: Option<Track>,
    repeat: Repeat,
    loudness: Loudness,
    ticked: Option<Instant>,
}

impl State {
    pub(super) fn open(&mut self, path: &Path) -> bool {
        self.close();

        let Ok(bytes) = fs::read(path).inspect_err(|err| warn!(path = %path.display(), "sound read failed: {}", err)) else {
            return false;
        };

        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let transport = Transport::new(player::length(&bytes));

        self.track = Some(Track {
            name,
            bytes: Arc::from(bytes),
            elapsed: transport.elapsed(),
            total: transport.total(),
            transport,
            refused: false,
        });

        true
    }

    pub(super) fn close(&mut self) {
        self.audition.stop();
        self.track = None;
        self.ticked = None;
    }

    pub(super) fn halt(&mut self) {
        self.audition.stop();

        if let Some(track) = &mut self.track {
            track.transport.finish();
            track.elapsed = track.transport.elapsed();
        }
    }

    pub(super) fn subscription(&self) -> Subscription<Message> {
        match self.track.as_ref().filter(|track| track.transport.playing()) {
            Some(track) if track.transport.swift() => window::frames().map(Message::Tick),
            Some(_) => iced::time::every(player::TICK).map(Message::Tick),
            None => Subscription::none(),
        }
    }

    pub(super) fn update(&mut self, message: Message) {
        let Self { audition, track, repeat, loudness, ticked } = self;

        let Some(track) = track else {
            return;
        };

        let passed = match message {
            Message::Tick(now) => ticked.replace(now).map_or(Duration::ZERO, |last| now.saturating_duration_since(last)),
            Message::Toggle | Message::Scrubbed(_) | Message::Released | Message::Repeat | Message::Volume => Duration::ZERO,
        };

        match message {
            Message::Toggle => {
                *ticked = None;

                if track.transport.playing() {
                    audition.pause(true);
                    track.transport.pause();

                    return;
                }

                let started = match audition.spinning() {
                    true => {
                        audition.pause(false);

                        true
                    }
                    false => audition.spin(&track.name, &track.bytes, track.transport.position(), repeat.looped(), gain(*loudness)),
                };

                track.refused = !started;

                if started {
                    track.transport.play();
                }
            }
            Message::Scrubbed(fraction) => track.transport.drag(fraction),
            Message::Released => {
                *ticked = None;

                if let Some(target) = track.transport.release() {
                    audition.seek(target);
                }
            }
            Message::Repeat => {
                *repeat = repeat.toggled();
                audition.repeat(repeat.looped());
            }
            Message::Volume => {
                *loudness = loudness.louder();
                audition.tune(gain(*loudness));
            }
            Message::Tick(_) => {
                if audition.ended() {
                    audition.stop();
                    track.transport.finish();
                } else if let Some(position) = audition.position() {
                    track.transport.glide(position, passed);
                }
            }
        }

        track.elapsed = track.transport.elapsed();
    }

    pub(super) fn view(&self) -> Element<'_, Message> {
        let Some(track) = &self.track else {
            return space().into();
        };

        let glyph = if track.transport.playing() { fonts::PAUSE } else { fonts::PLAY };
        let repeat_font = if self.repeat.symbol() { fonts::MISC_SYMBOLS } else { BOLD };
        let scrub = slider(0.0..=1.0, track.transport.fraction(), Message::Scrubbed)
            .step(SCRUB_STEP)
            .on_release(Message::Released)
            .width(Length::Fill)
            .height(layout::PLAYER_HEIGHT);

        let (repeat_size, repeat_drop) = if self.repeat.symbol() { (layout::PLAYER_LOOP_SIZE, LOOP_DROP) } else { (layout::PLAYER_GLYPH_SIZE, 0.0) };
        let scrubber = row![time(&track.elapsed), scrub, time(&track.total)].spacing(layout::PLAYER_SCRUB_GAP).align_y(Vertical::Center).width(Length::Fill);

        let bar = row![
            control(glyph, fonts::MISC_SYMBOLS, layout::PLAYER_GLYPH_SIZE, layout::PLAYER_BUTTON_WIDTH).on_press_maybe((!track.refused).then_some(Message::Toggle)),
            scrubber,
            lowered(self.repeat.label(), repeat_font, repeat_size, layout::PLAYER_BUTTON_WIDTH, repeat_drop).on_press(Message::Repeat),
            control(self.loudness.label(), Font::DEFAULT, layout::PLAYER_TEXT_SIZE, layout::PLAYER_VOLUME_WIDTH).on_press(Message::Volume),
        ]
            .spacing(layout::PLAYER_GAP)
            .align_y(Vertical::Center);

        let panel = container(bar)
            .max_width(layout::PLAYER_WIDTH)
            .padding(layout::PLAYER_PADDING)
            .style(theme::card_container);

        container(panel)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center)
            .into()
    }
}

fn control<'a>(label: &'a str, font: Font, size: f32, width: f32) -> Button<'a, Message> {
    lowered(label, font, size, width, 0.0)
}

fn lowered<'a>(label: &'a str, font: Font, size: f32, width: f32, drop: f32) -> Button<'a, Message> {
    button(text(label).font(font).size(size).width(Length::Fill).height(Length::Fill).center())
        .width(Length::Fixed(width))
        .height(Length::Fixed(layout::PLAYER_HEIGHT))
        .padding(Padding { top: drop * 2.0, ..Padding::ZERO })
        .style(|theme: &Theme, status| theme::toggle_button(theme, status, false))
}

fn time(label: &str) -> Container<'_, Message> {
    container(
        text(label)
            .size(layout::PLAYER_TIME_SIZE)
            .line_height(LineHeight::Absolute(Pixels(layout::PLAYER_TIME_LINE)))
            .width(Length::Fixed(layout::PLAYER_TIME_WIDTH))
            .wrapping(Wrapping::None)
            .center(),
    )
        .padding([layout::PLAYER_TIME_PAD_Y, layout::PLAYER_TIME_PAD_X])
        .style(theme::placeholder_box)
}

fn gain(loudness: Loudness) -> f32 {
    let step = match loudness {
        Loudness::Low => SandboxVolume::Low,
        Loudness::Medium => SandboxVolume::Medium,
        Loudness::High => SandboxVolume::High,
    };

    sound::gain(step.percent())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The button shares the sandbox's three audible steps, and starts where a fresh game does.
    #[test]
    fn the_volume_button_plays_at_the_sandbox_steps() {
        assert_eq!([Loudness::Low, Loudness::Medium, Loudness::High].map(gain), [0.2, 0.5, 1.0]);
        assert_eq!(gain(Loudness::default()), sound::gain(sound::STARTING_VOLUME));
    }
}
