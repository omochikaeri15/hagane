use std::any::Any;
use std::cell::{Cell, RefCell};
use std::io::Cursor;
use std::num::NonZero;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use rodio::buffer::SamplesBuffer;
#[cfg(target_os = "android")]
use rodio::cpal::BufferSize;
use rodio::decoder::DecoderError;
use rodio::{ChannelCount, Decoder, DeviceSinkBuilder, DeviceSinkError, MixerDeviceSink, Player, SampleRate, Source};
use tracing::{debug, info, warn};

use emulator::engine::{AudioHost, AudioSource, SoundData};

use super::assets::{FileIndex, SharedLedger, SharedStash};

const BUFFER_VOICES: i32 = 24;
const STREAM_VOICES: i32 = 2;
const BUFFER_PRIORITY: i32 = 0;
const STREAM_PRIORITY: i32 = -1;
const FILES_DIR: &[u8] = b"files";
const QUIETEST: f32 = 0.001;
const AUDITION_LEVEL: f32 = 1.0;
const UNSOUGHT: u64 = u64::MAX;
const CAF_MAGIC: &[u8; 4] = b"caff";
const CAF_HEADER: usize = 8;
const CHUNK_HEADER: usize = 12;
const DESCRIPTION: &[u8; 4] = b"desc";
const SAMPLES: &[u8; 4] = b"data";
const LITTLE_ENDIAN: u32 = 2;
const EDIT_COUNT: usize = 4;
#[cfg(target_os = "android")]
const STEREO: NonZero<u16> = NonZero::<u16>::MIN.saturating_add(1);
#[cfg(target_os = "android")]
const CLIP_RATE: NonZero<u32> = NonZero::<u32>::MIN.saturating_add(44_099);
#[cfg(target_os = "android")]
const BUFFERS_PER_SECOND: u32 = 20;

#[derive(Clone)]
struct Effect {
    channels: u16,
    rate: u32,
    samples: Arc<[f32]>,
}

struct EffectData {
    name: String,
    effect: Effect,
}

impl SoundData for EffectData {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Clone)]
enum Clip {
    Effect { name: String, effect: Effect },
    Track { name: String, bytes: Arc<[u8]> },
}

trait Playing {
    fn set_level(&self, level: f32);
    fn stop(&self);
    fn busy(&self) -> bool;
    fn hold(&self, held: bool);
}

#[cfg(target_os = "android")]
fn open_output() -> Result<MixerDeviceSink, DeviceSinkError> {
    DeviceSinkBuilder::from_default_device()?
        .with_sample_rate(CLIP_RATE)
        .with_channels(STEREO)
        .with_buffer_size(BufferSize::Fixed(CLIP_RATE.get() / BUFFERS_PER_SECOND))
        .open_sink_or_fallback()
        .or_else(|error| {
            warn!("emu: the audio output refused {CLIP_RATE} Hz: {error}");

            DeviceSinkBuilder::open_default_sink()
        })
}

#[cfg(not(target_os = "android"))]
fn open_output() -> Result<MixerDeviceSink, DeviceSinkError> {
    DeviceSinkBuilder::open_default_sink()
}

pub(super) struct Speaker {
    output: Option<MixerDeviceSink>,
    voices: RefCell<Vec<Weak<Voice>>>,
    muted: Cell<bool>,
}

impl Speaker {
    pub(super) fn open() -> Rc<Self> {
        let output = open_output().inspect_err(|error| warn!("emu: no audio output: {error}")).ok();

        if let Some(output) = &output {
            info!(config = ?output.config(), "emu: audio output opened");
        }

        Rc::new(Self { output, voices: RefCell::new(Vec::new()), muted: Cell::new(false) })
    }

    pub(super) fn hold(&self, held: bool) {
        for voice in self.voices.borrow().iter().filter_map(Weak::upgrade) {
            if let Some(playing) = voice.playing.borrow().as_ref() {
                playing.hold(held);
            }
        }
    }

    pub(super) fn mute(&self, muted: bool) {
        self.muted.set(muted);
    }

    pub(super) fn hush(&self) {
        for voice in self.voices.borrow().iter().filter_map(Weak::upgrade) {
            voice.stop();
        }
    }

    fn start(&self, clip: &Clip, looped: bool, level: f32) -> Option<Box<dyn Playing>> {
        if self.muted.get() {
            return None;
        }

        let mixer = self.output.as_ref()?.mixer();
        let (player, queue) = Player::new();
        let cut = Arc::new(AtomicBool::new(false));

        player.set_volume(level);

        match clip {
            Clip::Effect { name, effect } => {
                let (Some(channels), Some(rate)) = (NonZero::new(effect.channels), NonZero::new(effect.rate)) else {
                    warn!("emu: {name} has no channels or no sample rate");

                    return None;
                };
                let source = SamplesBuffer::new(channels, rate, effect.samples.to_vec());

                if looped {
                    player.append(Severable { source: source.repeat_infinite(), cut: Arc::clone(&cut) });
                } else {
                    player.append(Severable { source, cut: Arc::clone(&cut) });
                }
            }
            Clip::Track { name, bytes } => {
                let cursor = Cursor::new(Arc::clone(bytes));
                let decoded = if looped {
                    Decoder::new_looped(cursor).map(|source| player.append(Severable { source, cut: Arc::clone(&cut) }))
                } else {
                    Decoder::new(cursor).map(|source| player.append(Severable { source, cut: Arc::clone(&cut) }))
                };

                if let Err(error) = decoded {
                    warn!("emu: {name} could not be decoded: {error}");

                    return None;
                }
            }
        }

        mixer.add(queue);

        Some(Box::new(Playback { player, cut }))
    }
}

#[derive(Default)]
pub struct Audition {
    speaker: Option<Rc<Speaker>>,
    playing: Option<Box<dyn Playing>>,
    spin: Option<Spin>,
}

impl Audition {
    pub fn play(&mut self, name: &str, bytes: Arc<[u8]>, looped: bool) -> bool {
        self.stop();

        let speaker = self.speaker.get_or_insert_with(Speaker::open);

        self.playing = speaker.start(&Clip::Track { name: name.to_owned(), bytes }, looped, AUDITION_LEVEL);
        self.playing.is_some()
    }

    pub fn spin(&mut self, name: &str, bytes: &Arc<[u8]>, from: Duration, looped: bool, level: f32) -> bool {
        self.stop();

        let clip = match bytes.starts_with(CAF_MAGIC) {
            true => parse_caf(bytes).map(|effect| Clip::Effect { name: name.to_owned(), effect }),
            false => Some(Clip::Track { name: name.to_owned(), bytes: Arc::clone(bytes) }),
        };

        let Some(clip) = clip else {
            warn!("Sound preview could not read {name}");

            return false;
        };

        let speaker = self.speaker.get_or_insert_with(Speaker::open);

        self.spin = speaker.spin(&clip, from, looped, audible(level));

        if self.spin.is_none() {
            self.speaker = None;
        }

        self.spin.is_some()
    }

    pub fn spinning(&self) -> bool {
        self.spin.is_some()
    }

    pub fn pause(&self, paused: bool) {
        let Some(spin) = &self.spin else {
            return;
        };

        if paused {
            spin.player.pause();
        } else {
            spin.player.play();
        }
    }

    pub fn seek(&self, to: Duration) {
        if let Some(spin) = &self.spin {
            spin.dial.sought.store(nanos(to), Ordering::Relaxed);
        }
    }

    pub fn repeat(&self, looped: bool) {
        if let Some(spin) = &self.spin {
            spin.dial.looped.store(looped, Ordering::Relaxed);
        }
    }

    pub fn tune(&self, level: f32) {
        if let Some(spin) = &self.spin {
            spin.player.set_volume(audible(level));
        }
    }

    pub fn position(&self) -> Option<Duration> {
        self.spin.as_ref().map(|spin| spin.dial.position())
    }

    pub fn ended(&self) -> bool {
        self.spin.as_ref().is_some_and(|spin| spin.dial.ended.load(Ordering::Relaxed))
    }

    pub fn stop(&mut self) {
        if let Some(playing) = self.playing.take() {
            playing.stop();
        }

        if let Some(spin) = self.spin.take() {
            spin.dial.cut.store(true, Ordering::Relaxed);
            spin.player.stop();
        }

        self.speaker = None;
    }

    pub fn hold(&self, held: bool) {
        if let Some(playing) = &self.playing {
            playing.hold(held);
        }
    }
}

struct Dial {
    pace: u64,
    played: AtomicU64,
    sought: AtomicU64,
    looped: AtomicBool,
    ended: AtomicBool,
    cut: AtomicBool,
}

impl Dial {
    fn new(pace: u64, from: Duration, looped: bool) -> Self {
        Self {
            pace,
            played: AtomicU64::new(0),
            sought: AtomicU64::new(if from.is_zero() { UNSOUGHT } else { nanos(from) }),
            looped: AtomicBool::new(looped),
            ended: AtomicBool::new(false),
            cut: AtomicBool::new(false),
        }
    }

    fn position(&self) -> Duration {
        match self.sought.load(Ordering::Relaxed) {
            UNSOUGHT => Duration::try_from_secs_f64(self.played.load(Ordering::Relaxed) as f64 / self.pace as f64).unwrap_or_default(),
            sought => Duration::from_nanos(sought),
        }
    }
}

fn nanos(at: Duration) -> u64 {
    u64::try_from(at.as_nanos()).map_or(UNSOUGHT - 1, |nanos| nanos.min(UNSOUGHT - 1))
}

fn audible(volume: f32) -> f32 {
    if volume > QUIETEST { volume.min(1.0) } else { 0.0 }
}

enum Feed {
    Effect { effect: Effect, channels: ChannelCount, rate: SampleRate, at: usize },
    Track { bytes: Arc<[u8]>, decoder: Box<Decoder<Cursor<Arc<[u8]>>>> },
}

impl Feed {
    fn open(clip: &Clip) -> Option<Self> {
        match clip {
            Clip::Effect { name, effect } => {
                let (Some(channels), Some(rate)) = (NonZero::new(effect.channels), NonZero::new(effect.rate)) else {
                    warn!("emu: {name} has no channels or no sample rate");

                    return None;
                };

                Some(Self::Effect { effect: effect.clone(), channels, rate, at: 0 })
            }
            Clip::Track { name, bytes } => Self::decode(bytes)
                .inspect_err(|error| warn!("emu: {name} could not be decoded: {error}"))
                .ok()
                .map(|decoder| Self::Track { bytes: Arc::clone(bytes), decoder: Box::new(decoder) }),
        }
    }

    fn decode(bytes: &Arc<[u8]>) -> Result<Decoder<Cursor<Arc<[u8]>>>, DecoderError> {
        Decoder::builder().with_data(Cursor::new(Arc::clone(bytes))).with_byte_len(bytes.len() as u64).with_seekable(true).with_gapless(false).build()
    }

    fn channels(&self) -> ChannelCount {
        match self {
            Self::Effect { channels, .. } => *channels,
            Self::Track { decoder, .. } => decoder.channels(),
        }
    }

    fn rate(&self) -> SampleRate {
        match self {
            Self::Effect { rate, .. } => *rate,
            Self::Track { decoder, .. } => decoder.sample_rate(),
        }
    }

    fn pace(&self) -> u64 {
        u64::from(self.channels().get()) * u64::from(self.rate().get())
    }

    fn sample_at(&self, at: Duration) -> u64 {
        (at.as_secs_f64() * f64::from(self.rate().get())) as u64 * u64::from(self.channels().get())
    }

    fn rewind(&mut self) -> bool {
        match self {
            Self::Effect { at, .. } => {
                *at = 0;

                true
            }
            Self::Track { bytes, decoder } => Self::decode(bytes)
                .inspect_err(|error| warn!("emu: a looping track could not be reopened: {error}"))
                .map(|fresh| **decoder = fresh)
                .is_ok(),
        }
    }

    fn seek(&mut self, to: Duration) -> Option<u64> {
        let sample = self.sample_at(to);

        match self {
            Self::Effect { effect, at, .. } => {
                *at = usize::try_from(sample).map_or(effect.samples.len(), |sample| sample.min(effect.samples.len()));

                Some(*at as u64)
            }
            Self::Track { decoder, .. } => decoder
                .try_seek(to)
                .inspect_err(|error| warn!("emu: a track could not be moved to {to:?}: {error}"))
                .ok()
                .map(|()| sample),
        }
    }

    fn next(&mut self) -> Option<f32> {
        match self {
            Self::Effect { effect, at, .. } => {
                let sample = effect.samples.get(*at).copied()?;

                *at += 1;

                Some(sample)
            }
            Self::Track { decoder, .. } => decoder.next(),
        }
    }
}

struct Scrubbed {
    feed: Feed,
    dial: Arc<Dial>,
}

impl Scrubbed {
    fn settle(&mut self) {
        let sought = self.dial.sought.load(Ordering::Relaxed);

        if sought == UNSOUGHT {
            return;
        }

        if let Some(sample) = self.feed.seek(Duration::from_nanos(sought)) {
            self.dial.played.store(sample, Ordering::Relaxed);
        }

        self.dial.sought.compare_exchange(sought, UNSOUGHT, Ordering::Relaxed, Ordering::Relaxed).ok();
    }
}

impl Iterator for Scrubbed {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.dial.cut.load(Ordering::Relaxed) {
            return None;
        }

        self.settle();

        if let Some(sample) = self.feed.next() {
            self.dial.played.fetch_add(1, Ordering::Relaxed);

            return Some(sample);
        }

        let wrapped = self.dial.looped.load(Ordering::Relaxed) && self.feed.rewind();
        let sample = wrapped.then(|| self.feed.next()).flatten();

        match sample {
            Some(_) => self.dial.played.store(1, Ordering::Relaxed),
            None => self.dial.ended.store(true, Ordering::Relaxed),
        }

        sample
    }
}

impl Source for Scrubbed {
    fn current_span_len(&self) -> Option<usize> {
        match &self.feed {
            Feed::Effect { .. } => None,
            Feed::Track { decoder, .. } => decoder.current_span_len(),
        }
    }

    fn channels(&self) -> ChannelCount {
        self.feed.channels()
    }

    fn sample_rate(&self) -> SampleRate {
        self.feed.rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

struct Spin {
    player: Player,
    dial: Arc<Dial>,
}

impl Speaker {
    fn spin(&self, clip: &Clip, from: Duration, looped: bool, level: f32) -> Option<Spin> {
        let mixer = self.output.as_ref()?.mixer();
        let feed = Feed::open(clip)?;
        let dial = Arc::new(Dial::new(feed.pace(), from, looped));
        let (player, queue) = Player::new();

        player.set_volume(level);
        player.append(Scrubbed { feed, dial: Arc::clone(&dial) });
        mixer.add(queue);

        Some(Spin { player, dial })
    }
}

struct Severable<S> {
    source: S,
    cut: Arc<AtomicBool>,
}

impl<S: Source> Iterator for Severable<S> {
    type Item = S::Item;

    fn next(&mut self) -> Option<Self::Item> {
        if self.cut.load(Ordering::Relaxed) {
            return None;
        }

        self.source.next()
    }
}

impl<S: Source> Source for Severable<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.source.current_span_len()
    }

    fn channels(&self) -> ChannelCount {
        self.source.channels()
    }

    fn sample_rate(&self) -> SampleRate {
        self.source.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.source.total_duration()
    }
}

struct Playback {
    player: Player,
    cut: Arc<AtomicBool>,
}

impl Playing for Playback {
    fn set_level(&self, level: f32) {
        self.player.set_volume(level);
    }

    fn stop(&self) {
        self.cut.store(true, Ordering::Relaxed);
        self.player.stop();
    }

    fn busy(&self) -> bool {
        !self.player.empty()
    }

    fn hold(&self, held: bool) {
        if held {
            self.player.pause();
        } else {
            self.player.play();
        }
    }
}

struct Voice {
    clip: Clip,
    stream: bool,
    looping: Cell<bool>,
    level: Cell<f32>,
    playing: RefCell<Option<Box<dyn Playing>>>,
    speaker: Rc<Speaker>,
    claims: Rc<Cell<i32>>,
}

impl AudioSource for Voice {
    fn is_playing(&self) -> bool {
        self.playing.borrow().as_ref().is_some_and(|playing| playing.busy())
    }

    fn is_stopped(&self) -> bool {
        !self.is_playing()
    }

    fn play(&self) {
        if self.stream && self.is_playing() {
            return;
        }

        self.stop();
        *self.playing.borrow_mut() = self.speaker.start(&self.clip, self.looping.get(), self.level.get());
    }

    fn set_loop(&self, looping: bool) {
        self.looping.set(looping);
    }

    fn set_volume(&self, volume: f32) {
        let level = audible(volume);

        self.level.set(level);

        if let Some(playing) = self.playing.borrow().as_ref() {
            playing.set_level(level);
        }
    }

    fn stop(&self) {
        if let Some(playing) = self.playing.borrow_mut().take() {
            playing.stop();
        }
    }

    fn priority(&self) -> i32 {
        if self.stream { STREAM_PRIORITY } else { BUFFER_PRIORITY }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.stop();
        self.claims.set(self.claims.get() - 1);
    }
}

pub(super) struct Pool {
    files: Rc<RefCell<FileIndex>>,
    ledger: SharedLedger,
    stash: SharedStash,
    speaker: Rc<Speaker>,
    buffers: Rc<Cell<i32>>,
    streams: Rc<Cell<i32>>,
}

impl Pool {
    pub(super) fn new(files: Rc<RefCell<FileIndex>>, ledger: SharedLedger, stash: SharedStash, speaker: Rc<Speaker>) -> Self {
        Self { files, ledger, stash, speaker, buffers: Rc::new(Cell::new(0)), streams: Rc::new(Cell::new(0)) }
    }

    fn name(path: &[u8]) -> String {
        let base = path.rsplit(|byte| *byte == b'/').next().unwrap_or(path);

        String::from_utf8_lossy(base).into_owned()
    }

    fn read(&self, path: &[u8]) -> Option<(String, Vec<u8>)> {
        let name = Self::name(path);
        let source = self.files.borrow().get(name.as_str()).cloned()?;

        if !source.in_memory() {
            let mut ledger = self.ledger.borrow_mut();

            ledger.witness(&source.path);
            ledger.note(&name, &source.path);
        }

        let bytes = self.stash.borrow_mut().read(&source, &self.files.borrow()).map(|bytes| bytes.to_vec()).inspect_err(|error| warn!("emu: {name} could not be read: {error}")).ok()?;

        Some((name, bytes))
    }

    fn claim(&mut self, clip: Clip, stream: bool) -> Option<Rc<dyn AudioSource>> {
        let (claims, limit) = if stream { (&self.streams, STREAM_VOICES) } else { (&self.buffers, BUFFER_VOICES) };

        if claims.get() >= limit {
            return None;
        }

        claims.set(claims.get() + 1);

        let voice = Rc::new(Voice {
            clip,
            stream,
            looping: Cell::new(false),
            level: Cell::new(1.0),
            playing: RefCell::new(None),
            speaker: Rc::clone(&self.speaker),
            claims: Rc::clone(claims),
        });

        let mut voices = self.speaker.voices.borrow_mut();

        voices.retain(|held| held.strong_count() > 0);
        voices.push(Rc::downgrade(&voice));
        drop(voices);

        Some(voice)
    }
}

impl AudioHost for Pool {
    fn resume_all(&mut self) {
        self.speaker.hold(false);
    }

    fn active_sources(&mut self) -> i32 {
        self.speaker.voices.borrow().iter().filter_map(Weak::upgrade).filter(|voice| voice.is_playing()).count() as i32
    }

    fn source_capacity(&mut self) -> i32 {
        BUFFER_VOICES + STREAM_VOICES
    }

    fn new_buffer_source(&mut self, data: &Rc<dyn SoundData>) -> Option<Rc<dyn AudioSource>> {
        let data = data.as_any().downcast_ref::<EffectData>()?;
        let clip = Clip::Effect { name: data.name.clone(), effect: data.effect.clone() };

        self.claim(clip, false)
    }

    fn new_stream_source(&mut self, path: &[u8], _source_type: i32) -> Option<Rc<dyn AudioSource>> {
        let (name, bytes) = self.read(path)?;

        self.claim(Clip::Track { name, bytes: Arc::from(bytes) }, true)
    }

    fn file_exists(&mut self, path: &[u8]) -> bool {
        self.files.borrow().contains_key(Self::name(path).as_str())
    }

    fn files_dir(&mut self) -> Vec<u8> {
        FILES_DIR.to_vec()
    }

    fn remove_file(&mut self, path: &[u8]) -> bool {
        debug!("emu: the game asked to delete {}, which is left in place", String::from_utf8_lossy(path));

        false
    }

    fn load_sound_data(&mut self, path: &[u8]) -> Option<Rc<dyn SoundData>> {
        let (name, bytes) = self.read(path)?;
        let Some(effect) = parse_caf(&bytes) else {
            warn!("emu: {name} is not a readable caf");

            return None;
        };

        Some(Rc::new(EffectData { name, effect }))
    }
}

fn parse_caf(bytes: &[u8]) -> Option<Effect> {
    let mut at = CAF_HEADER;
    let mut format: Option<(u32, u32, u32)> = None;

    while let Some(header) = bytes.get(at..at + CHUNK_HEADER) {
        let kind = header.get(..4)?;
        let size = i64::from_be_bytes(header.get(4..)?.try_into().ok()?);
        let body = at + CHUNK_HEADER;

        if kind == DESCRIPTION {
            let rate = f64::from_be_bytes(bytes.get(body..body + 8)?.try_into().ok()?);
            let flags = u32::from_be_bytes(bytes.get(body + 12..body + 16)?.try_into().ok()?);
            let channels = u32::from_be_bytes(bytes.get(body + 24..body + 28)?.try_into().ok()?);

            format = Some((rate as u32, flags, channels));
        }

        if kind == SAMPLES {
            let (rate, flags, channels) = format?;
            let end = if size < 0 { bytes.len() } else { (body + size as usize).min(bytes.len()) };
            let pcm = bytes.get(body + EDIT_COUNT..end)?;
            let samples: Vec<f32> = pcm
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&word| {
                    let sample = if flags & LITTLE_ENDIAN != 0 { i16::from_le_bytes(word) } else { i16::from_be_bytes(word) };

                    f32::from(sample) / f32::from(i16::MAX)
                })
                .collect();

            return Some(Effect { channels: channels as u16, rate, samples: Arc::from(samples) });
        }

        at = body.checked_add(usize::try_from(size).ok()?)?;
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scrubbed(samples: &[f32], channels: u16, from: Duration, looped: bool) -> (Scrubbed, Arc<Dial>) {
        let effect = Effect { channels, rate: 10, samples: Arc::from(samples) };
        let feed = Feed::open(&Clip::Effect { name: "ramp".to_owned(), effect }).unwrap();
        let dial = Arc::new(Dial::new(feed.pace(), from, looped));

        (Scrubbed { feed, dial: Arc::clone(&dial) }, dial)
    }

    // The game's looping voices start over at their first sample with nothing in between.
    #[test]
    fn a_looped_sound_starts_over_at_its_first_sample() {
        let (source, dial) = scrubbed(&[0.1, 0.2, 0.3], 1, Duration::ZERO, true);
        let heard: Vec<f32> = source.take(7).collect();

        assert_eq!(heard, [0.1, 0.2, 0.3, 0.1, 0.2, 0.3, 0.1]);
        assert_eq!(dial.position(), Duration::from_millis(100));
        assert!(!dial.ended.load(Ordering::Relaxed));
    }

    #[test]
    fn a_single_sound_ends_and_says_so() {
        let (mut source, dial) = scrubbed(&[0.1, 0.2, 0.3], 1, Duration::ZERO, false);

        assert_eq!(source.by_ref().count(), 3);
        assert!(dial.ended.load(Ordering::Relaxed));
        assert_eq!(dial.position(), Duration::from_millis(300));
    }

    // The button can be pressed mid-track, and the end has to follow whatever it says by then.
    #[test]
    fn the_loop_switch_is_read_when_the_sound_ends() {
        let (mut source, dial) = scrubbed(&[0.1, 0.2], 1, Duration::ZERO, false);

        assert_eq!(source.next(), Some(0.1));

        dial.looped.store(true, Ordering::Relaxed);

        assert_eq!(source.by_ref().take(3).collect::<Vec<_>>(), [0.2, 0.1, 0.2]);

        dial.looped.store(false, Ordering::Relaxed);

        assert_eq!(source.next(), None);
    }

    // A seek waits for the audio thread, and until it is taken the bar shows where it will land.
    #[test]
    fn a_seek_lands_on_a_whole_frame_and_reports_itself_meanwhile() {
        let stereo = [0.0, 0.0, 0.1, 0.1, 0.2, 0.2, 0.3, 0.3];
        let (mut source, dial) = scrubbed(&stereo, 2, Duration::from_millis(200), false);

        assert_eq!(dial.position(), Duration::from_millis(200));
        assert_eq!((source.next(), source.next()), (Some(0.2), Some(0.2)));
        assert_eq!(dial.position(), Duration::from_millis(300));

        dial.sought.store(nanos(Duration::from_millis(100)), Ordering::Relaxed);

        assert_eq!(dial.position(), Duration::from_millis(100));
        assert_eq!(source.next(), Some(0.1));

        dial.sought.store(nanos(Duration::from_secs(60)), Ordering::Relaxed);

        assert_eq!(source.next(), None);
        assert!(dial.ended.load(Ordering::Relaxed));
    }

    #[test]
    fn a_cut_sound_goes_quiet_at_once() {
        let (mut source, dial) = scrubbed(&[0.1, 0.2, 0.3], 1, Duration::ZERO, true);

        assert_eq!(source.next(), Some(0.1));

        dial.cut.store(true, Ordering::Relaxed);

        assert_eq!(source.next(), None);
    }

    #[test]
    fn the_quietest_levels_are_silence_and_nothing_is_louder_than_full() {
        assert_eq!([0.0005, 0.25, 1.0, 1.5].map(audible), [0.0, 0.25, 1.0, 1.0]);
    }
}
