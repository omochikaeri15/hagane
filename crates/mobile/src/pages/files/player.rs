use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use slint::{ComponentHandle, Timer, TimerMode};
use tracing::warn;

use codex::files::sound;
use foundry::common::files::player::{self, Loudness, Repeat, Transport};

use crate::host::Audition;
use crate::pages::sandbox::Volume;
use crate::{AppWindow, Files};

use super::Shared;

pub(super) use foundry::common::files::player::plays;

struct Track {
    relative: PathBuf,
    name: String,
    bytes: Arc<[u8]>,
    transport: Transport,
    refused: bool,
}

#[derive(Default)]
pub(super) struct Player {
    audition: Audition,
    track: Option<Track>,
    repeat: Repeat,
    loudness: Loudness,
    timer: Timer,
}

impl Player {
    pub(super) fn holds(&self, relative: &Path) -> bool {
        self.track.as_ref().is_some_and(|track| track.relative == relative)
    }

    pub(super) fn open(&mut self, relative: PathBuf, path: &Path) -> bool {
        self.close();

        let Ok(bytes) = std::fs::read(path).inspect_err(|err| warn!(path = %path.display(), "sound read failed: {}", err)) else {
            return false;
        };
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let transport = Transport::new(player::length(&bytes));

        self.track = Some(Track { relative, name, bytes: Arc::from(bytes), transport, refused: false });

        true
    }

    pub(super) fn close(&mut self) {
        self.audition.stop();
        self.timer.stop();
        self.track = None;
    }

    pub(super) fn halt(&mut self) {
        self.audition.stop();
        self.timer.stop();

        if let Some(track) = &mut self.track {
            track.transport.finish();
        }
    }

    pub(super) fn hold(&self, held: bool) {
        if self.playing() {
            self.audition.pause(held);
        }
    }

    pub(super) fn show(&self, files: &Files) {
        files.set_player_repeat(self.repeat.label().into());
        files.set_player_repeat_symbol(self.repeat.symbol());
        files.set_player_volume(self.loudness.label().into());

        let Some(track) = &self.track else {
            return;
        };

        files.set_player_playing(track.transport.playing());
        files.set_player_ready(!track.refused);
        files.set_player_seekable(track.transport.seekable());
        files.set_player_step(track.transport.step());
        files.set_player_elapsed(track.transport.elapsed().into());
        files.set_player_total(track.transport.total().into());
    }

    fn playing(&self) -> bool {
        self.track.as_ref().is_some_and(|track| track.transport.playing())
    }

    fn toggle(&mut self) {
        let Self { audition, track, repeat, loudness, .. } = self;

        let Some(track) = track else {
            return;
        };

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

    fn scrub(&mut self, step: i32) {
        if let Some(track) = &mut self.track {
            track.transport.drag_step(step);
        }
    }

    fn seek(&mut self, step: i32) {
        let Some(track) = &mut self.track else {
            return;
        };

        track.transport.drag_step(step);

        if let Some(target) = track.transport.release() {
            self.audition.seek(target);
        }
    }

    fn repeat(&mut self) {
        self.repeat = self.repeat.toggled();
        self.audition.repeat(self.repeat.looped());
    }

    fn volume(&mut self) {
        self.loudness = self.loudness.louder();
        self.audition.tune(gain(self.loudness));
    }

    fn tick(&mut self) {
        let Some(track) = &mut self.track else {
            return;
        };

        if self.audition.ended() {
            self.audition.stop();
            track.transport.finish();
        } else if let Some(position) = self.audition.position() {
            track.transport.follow(position);
        }
    }
}

fn gain(loudness: Loudness) -> f32 {
    let step = match loudness {
        Loudness::Low => Volume::Low,
        Loudness::Medium => Volume::Medium,
        Loudness::High => Volume::High,
    };

    sound::gain(step.percent())
}

fn act(weak: &slint::Weak<AppWindow>, state: &Shared, change: impl FnOnce(&mut Player)) {
    let Some(ui) = weak.upgrade() else {
        return;
    };
    let mut held = state.borrow_mut();

    change(&mut held.player);
    held.player.show(&ui.global::<Files>());

    if !held.player.playing() {
        held.player.timer.stop();

        return;
    }

    if held.player.timer.running() {
        return;
    }

    let landing: Weak<std::cell::RefCell<super::State>> = Rc::downgrade(state);
    let weak = weak.clone();

    held.player.timer.start(TimerMode::Repeated, player::TICK, move || {
        if let Some(state) = landing.upgrade() {
            act(&weak, &state, Player::tick);
        }
    });
}

pub(super) fn wire(window: &AppWindow, state: &Shared) {
    let files = window.global::<Files>();
    let on = || (window.as_weak(), Rc::clone(state));

    files.set_player_steps(player::STEPS);
    state.borrow().player.show(&files);

    let (weak, held) = on();
    files.on_player_toggle(move || act(&weak, &held, Player::toggle));

    let (weak, held) = on();
    files.on_player_scrub(move |step| act(&weak, &held, |player| player.scrub(step)));

    let (weak, held) = on();
    files.on_player_seek(move |step| act(&weak, &held, |player| player.seek(step)));

    let (weak, held) = on();
    files.on_player_repeat_toggle(move || act(&weak, &held, Player::repeat));

    let (weak, held) = on();
    files.on_player_volume_cycle(move || act(&weak, &held, Player::volume));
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
