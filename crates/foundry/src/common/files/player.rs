use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use codex::files::{sound, Caf};

use crate::Vfs;

pub const TICK: Duration = Duration::from_millis(33);
pub const UNMEASURED: &str = "-:--";
pub const SONGLESS: &str = "No music found";
pub const STEPS: i32 = 1000;

const LOOP_GLYPH: &str = "\u{1F5D8}";
const SINGLE_LABEL: &str = "1";
const LOW_LABEL: &str = "Low";
const MEDIUM_LABEL: &str = "Med";
const HIGH_LABEL: &str = "High";
const FINE_BELOW: Duration = Duration::from_secs(10);
const DRIFT: Duration = Duration::from_millis(80);
const MINUTE: u64 = 60;
const TENTH: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Loop,
    Single,
}

impl Repeat {
    pub fn toggled(self) -> Self {
        match self {
            Self::Loop => Self::Single,
            Self::Single => Self::Loop,
        }
    }

    pub fn looped(self) -> bool {
        self == Self::Loop
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Loop => LOOP_GLYPH,
            Self::Single => SINGLE_LABEL,
        }
    }

    pub fn symbol(self) -> bool {
        self == Self::Loop
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Loudness {
    Low,
    Medium,
    #[default]
    High,
}

impl Loudness {
    pub fn louder(self) -> Self {
        match self {
            Self::Low => Self::Medium,
            Self::Medium => Self::High,
            Self::High => Self::Low,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => LOW_LABEL,
            Self::Medium => MEDIUM_LABEL,
            Self::High => HIGH_LABEL,
        }
    }
}

pub fn plays(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case(sound::MUSIC) || extension.eq_ignore_ascii_case(sound::EFFECT))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub id: u32,
    pub file: String,
}

const SONG_DIGITS: usize = 3;

impl Song {
    pub fn label(&self) -> String {
        format!("{:0SONG_DIGITS$}", self.id)
    }
}

const SONG_LEADS: [&str; 11] = ["snd", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

fn numbered(name: &str) -> Option<u32> {
    let (stem, extension) = name.rsplit_once('.')?;

    if !extension.eq_ignore_ascii_case(sound::MUSIC) {
        return None;
    }

    let digits = stem.strip_prefix(SONG_LEADS[0]).unwrap_or(stem);

    if digits.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }

    digits.parse().ok()
}

pub fn songs(vfs: &Vfs) -> Vec<Song> {
    let ids: BTreeSet<u32> = SONG_LEADS.iter().flat_map(|lead| vfs.glob(lead)).filter_map(|name| numbered(&name)).collect();

    ids.into_iter()
        .filter_map(|id| sound::names(id, sound::MUSIC).into_iter().find(|name| vfs.find(name.as_str()).is_some()).map(|file| Song { id, file }))
        .collect()
}

pub fn length(bytes: &[u8]) -> Option<Duration> {
    Caf::parse(bytes).map_or_else(|_| sound::ogg_length(bytes), |caf| caf.length())
}

pub fn clock(at: Duration, fine: bool) -> String {
    let seconds = at.as_secs();
    let (minutes, seconds) = (seconds / MINUTE, seconds % MINUTE);

    if fine {
        return format!("{minutes}:{seconds:02}.{}", at.subsec_millis() / TENTH);
    }

    format!("{minutes}:{seconds:02}")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transport {
    length: Duration,
    position: Duration,
    grip: Option<Duration>,
    playing: bool,
}

impl Transport {
    pub fn new(length: Option<Duration>) -> Self {
        Self { length: length.unwrap_or_default(), ..Self::default() }
    }

    pub fn seekable(&self) -> bool {
        !self.length.is_zero()
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn position(&self) -> Duration {
        self.position
    }

    pub fn shown(&self) -> Duration {
        self.grip.unwrap_or(self.position)
    }

    pub fn fraction(&self) -> f32 {
        if !self.seekable() {
            return 0.0;
        }

        (self.shown().as_secs_f64() / self.length.as_secs_f64()).clamp(0.0, 1.0) as f32
    }

    pub fn step(&self) -> i32 {
        (self.fraction() * STEPS as f32).round() as i32
    }

    pub fn elapsed(&self) -> String {
        clock(self.shown(), self.fine())
    }

    pub fn total(&self) -> String {
        clock(self.length, self.fine())
    }

    pub fn play(&mut self) {
        self.playing = true;
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn drag(&mut self, fraction: f32) {
        let held = Duration::try_from_secs_f64(self.length.as_secs_f64() * f64::from(fraction.clamp(0.0, 1.0))).ok();

        if self.seekable() && held.is_some() {
            self.grip = held;
        }
    }

    pub fn drag_step(&mut self, step: i32) {
        self.drag(step as f32 / STEPS as f32);
    }

    pub fn release(&mut self) -> Option<Duration> {
        let target = self.grip.take()?;

        self.position = target;

        Some(target)
    }

    pub fn follow(&mut self, position: Duration) {
        self.position = if self.seekable() { position.min(self.length) } else { position };
    }

    pub fn glide(&mut self, heard: Duration, passed: Duration) {
        let coasted = self.position.saturating_add(passed);

        self.follow(if coasted.abs_diff(heard) <= DRIFT { coasted } else { heard });
    }

    pub fn swift(&self) -> bool {
        self.fine()
    }

    pub fn finish(&mut self) {
        self.playing = false;
        self.position = Duration::ZERO;
    }

    fn fine(&self) -> bool {
        self.seekable() && self.length < FINE_BELOW
    }
}

#[cfg(test)]
mod tests {
    use ab_glyph::{Font, FontRef};

    use crate::common::assets;

    use super::*;

    fn effect(samples: usize) -> Vec<u8> {
        let mut bytes = b"caff\x00\x01\x00\x00desc".to_vec();

        bytes.extend(32i64.to_be_bytes());
        bytes.extend(44100f64.to_be_bytes());
        bytes.extend(b"lpcm");

        for value in [2u32, 2, 1, 1, 16] {
            bytes.extend(value.to_be_bytes());
        }

        bytes.extend(b"data");
        bytes.extend((-1i64).to_be_bytes());
        bytes.extend(0u32.to_be_bytes());
        bytes.extend(vec![0; samples * 2]);
        bytes
    }

    #[test]
    fn only_the_two_sound_extensions_get_a_player() {
        assert!(plays(Path::new("audio/snd005.ogg")));
        assert!(plays(Path::new("SND010.CAF")));
        assert!(!plays(Path::new("unit001.csv")));
        assert!(!plays(Path::new("ogg")));
    }

    // A song is listed under the id the game would open it by, so a look-alike name is not one.
    #[test]
    fn a_song_is_numbered_only_by_a_name_the_game_opens() {
        assert_eq!(numbered("snd048.ogg"), Some(48));
        assert_eq!(numbered("003.ogg"), Some(3));
        assert_eq!(numbered("snd1204.OGG"), Some(1204));
        assert_eq!(numbered("snd048.caf"), None);
        assert_eq!(numbered("snd.ogg"), None);
        assert_eq!(numbered("snd04b.ogg"), None);
        assert_eq!(numbered("000_a.ogg"), None);
    }

    #[test]
    fn an_effect_is_as_long_as_its_samples() {
        assert_eq!(length(&effect(22_050)), Some(Duration::from_millis(500)));
        assert_eq!(length(b"not a sound"), None);
    }

    // A jingle under ten seconds would read 0:00 for most of its life, so it shows tenths.
    #[test]
    fn short_sounds_show_tenths_and_long_ones_do_not() {
        let jingle = Transport::new(Some(Duration::from_millis(4_250)));
        let mut track = Transport::new(Some(Duration::from_secs(185)));

        track.follow(Duration::from_millis(65_900));

        assert_eq!((jingle.elapsed(), jingle.total()), ("0:00.0".to_owned(), "0:04.2".to_owned()));
        assert_eq!((track.elapsed(), track.total()), ("1:05".to_owned(), "3:05".to_owned()));
    }

    // While the bar is held the audio keeps reporting where it is, and the bar must
    // stay under the finger; only the release moves the track.
    #[test]
    fn a_held_scrub_ignores_the_audio_until_it_is_let_go() {
        let mut track = Transport::new(Some(Duration::from_secs(100)));

        track.follow(Duration::from_secs(10));
        track.drag_step(STEPS / 2);
        track.follow(Duration::from_secs(11));

        assert_eq!(track.shown(), Duration::from_secs(50));
        assert_eq!(track.step(), STEPS / 2);
        assert_eq!(track.release(), Some(Duration::from_secs(50)));
        assert_eq!(track.position(), Duration::from_secs(50));
        assert_eq!(track.release(), None);
    }

    #[test]
    fn a_finished_track_goes_back_to_the_start_and_stops() {
        let mut track = Transport::new(Some(Duration::from_secs(100)));

        track.play();
        track.follow(Duration::from_secs(250));

        assert_eq!(track.fraction(), 1.0);

        track.finish();

        assert!(!track.playing());
        assert_eq!(track.position(), Duration::ZERO);
    }

    // Between two reports from the speaker the dot keeps moving with the clock, and a jump (a loop, a seek) is taken at once.
    #[test]
    fn a_short_sound_glides_between_reports() {
        let mut effect = Transport::new(Some(Duration::from_secs(1)));
        let frame = Duration::from_millis(7);

        assert!(effect.swift() && !Transport::new(Some(Duration::from_secs(185))).swift());

        effect.play();
        effect.glide(Duration::from_millis(30), Duration::ZERO);
        effect.glide(Duration::from_millis(30), frame);
        effect.glide(Duration::from_millis(41), frame);

        assert_eq!(effect.position(), frame * 2, "the same report twice still moved it");

        effect.glide(Duration::from_millis(600), frame);

        assert_eq!(effect.position(), Duration::from_millis(600));

        effect.glide(Duration::from_millis(3), frame);

        assert_eq!(effect.position(), Duration::from_millis(3), "a loop starts over");
    }

    // A file whose length cannot be read still plays, it just cannot be scrubbed.
    #[test]
    fn an_unmeasured_sound_has_no_scrub() {
        let mut unknown = Transport::new(None);

        unknown.drag(0.5);
        unknown.follow(Duration::from_secs(3));

        assert!(!unknown.seekable());
        assert_eq!(unknown.release(), None);
        assert_eq!((unknown.fraction(), unknown.elapsed()), (0.0, "0:03".to_owned()));
    }

    // The loop button is one glyph out of the bundled symbol font; a rebuild of that font that drops it leaves a blank button.
    #[test]
    fn the_symbol_font_draws_the_loop_glyph() {
        let font = FontRef::try_from_slice(assets::FONT_SYMBOLS).unwrap();

        assert!(Repeat::Loop.label().chars().all(|glyph| font.glyph_id(glyph).0 != 0));
    }

    #[test]
    fn the_two_buttons_cycle_in_order() {
        assert_eq!(Repeat::default(), Repeat::Loop);
        assert_eq!(Repeat::Loop.toggled(), Repeat::Single);
        assert_eq!(Repeat::Single.toggled().label(), "\u{1F5D8}");
        assert!(!Repeat::Single.symbol());
        assert_eq!([Loudness::Low, Loudness::Medium, Loudness::High].map(Loudness::louder), [Loudness::Medium, Loudness::High, Loudness::Low]);
        assert_eq!([Loudness::Low, Loudness::Medium, Loudness::High].map(Loudness::label), ["Low", "Med", "High"]);
    }
}
