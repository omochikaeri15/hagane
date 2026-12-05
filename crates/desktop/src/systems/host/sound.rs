use std::any::Any;
use std::cell::{Cell, RefCell};
use std::io::Cursor;
use std::num::NonZero;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use emulator::engine::{AudioHost, AudioSource, SoundData};
use rodio::buffer::SamplesBuffer;
use rodio::mixer::Mixer;
use rodio::{ChannelCount, Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, SampleRate, Source};
use tracing::{debug, warn};

use super::assets::{FileIndex, SharedLedger, SharedStash};
#[cfg(target_os = "linux")]
use super::server_audio::ServerLink;

const BUFFER_VOICES: i32 = 24;
const STREAM_VOICES: i32 = 2;
const BUFFER_PRIORITY: i32 = 0;
const STREAM_PRIORITY: i32 = -1;
const FILES_DIR: &[u8] = b"files";
const QUIETEST: f32 = 0.001;
const CAF_HEADER: usize = 8;
const CHUNK_HEADER: usize = 12;
const DESCRIPTION: &[u8; 4] = b"desc";
const SAMPLES: &[u8; 4] = b"data";
const LITTLE_ENDIAN: u32 = 2;
const EDIT_COUNT: usize = 4;
const CAF_MAGIC: &[u8; 4] = b"caff";
const AUDITION_LEVEL: f32 = 1.0;

#[derive(Clone)]
pub(super) struct Effect {
    pub(super) channels: u16,
    pub(super) rate: u32,
    pub(super) samples: Arc<[f32]>,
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
pub(super) enum Clip {
    Effect { name: String, effect: Effect },
    Track { name: String, bytes: Arc<[u8]> },
}

pub(super) trait Playing {
    fn set_level(&self, level: f32);
    fn stop(&self);
    fn busy(&self) -> bool;
    fn hold(&self, held: bool);
}

pub(super) trait Backend {
    fn start(&self, clip: &Clip, looped: bool, level: f32) -> Option<Box<dyn Playing>>;
}

struct Shared {
    output: Option<Output>,
}

pub struct SharedOutput(Rc<Shared>);

impl SharedOutput {
    pub fn open() -> Self {
        Self(Rc::new(Shared { output: Output::open() }))
    }

    pub fn share(&self) -> Self {
        Self(Rc::clone(&self.0))
    }

    pub fn silent() -> Self {
        Self(Rc::new(Shared { output: None }))
    }
}

enum Output {
    #[cfg(target_os = "linux")]
    Server(ServerLink),
    Device(MixerDeviceSink),
}

impl Output {
    fn open() -> Option<Self> {
        #[cfg(target_os = "linux")]
        if let Some(link) = ServerLink::open() {
            return Some(Self::Server(link));
        }

        DeviceSinkBuilder::open_default_sink()
            .inspect_err(|error| warn!("emu: no audio output: {error}"))
            .ok()
            .map(Self::Device)
    }

    fn mixer(&self) -> &Mixer {
        match self {
            #[cfg(target_os = "linux")]
            Self::Server(link) => link.mixer(),
            Self::Device(sink) => sink.mixer(),
        }
    }
}

pub struct Speaker(pub SharedOutput);

#[derive(Default)]
pub struct Audition {
    speaker: Option<Speaker>,
    playing: Option<Box<dyn Playing>>,
}

impl Audition {
    pub fn play(&mut self, name: &str, bytes: Vec<u8>) -> bool {
        self.stop();

        let clip = match bytes.starts_with(CAF_MAGIC) {
            true => parse_caf(&bytes).map(|effect| Clip::Effect { name: name.to_owned(), effect }),
            false => Some(Clip::Track { name: name.to_owned(), bytes: Arc::from(bytes) }),
        };

        let Some(clip) = clip else {
            warn!("Sound preview could not read {name}");

            return false;
        };

        let speaker = self.speaker.get_or_insert_with(|| Speaker(SharedOutput::open()));

        self.playing = speaker.start(&clip, false, AUDITION_LEVEL);
        self.playing.is_some()
    }

    pub fn stop(&mut self) {
        if let Some(playing) = self.playing.take() {
            playing.stop();
        }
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

impl Backend for Speaker {
    fn start(&self, clip: &Clip, looped: bool, level: f32) -> Option<Box<dyn Playing>> {
        let mixer = self.0.0.output.as_ref()?.mixer();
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

struct Voice {
    clip: Clip,
    stream: bool,
    looping: Cell<bool>,
    level: Cell<f32>,
    playing: RefCell<Option<Box<dyn Playing>>>,
    backend: Rc<dyn Backend>,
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
        *self.playing.borrow_mut() = self.backend.start(&self.clip, self.looping.get(), self.level.get());
    }

    fn set_loop(&self, looping: bool) {
        self.looping.set(looping);
    }

    fn set_volume(&self, volume: f32) {
        let level = if volume > QUIETEST { volume.min(1.0) } else { 0.0 };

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

#[derive(Default)]
pub(super) struct Choir(Rc<RefCell<Vec<Weak<Voice>>>>);

impl Choir {
    pub(super) fn share(&self) -> Self {
        Self(Rc::clone(&self.0))
    }

    pub(super) fn hold(&self, held: bool) {
        for voice in self.0.borrow().iter().filter_map(Weak::upgrade) {
            if let Some(playing) = voice.playing.borrow().as_ref() {
                playing.hold(held);
            }
        }
    }
}

pub struct Pool {
    files: Rc<RefCell<FileIndex>>,
    ledger: SharedLedger,
    stash: SharedStash,
    backend: Rc<dyn Backend>,
    buffers: Rc<Cell<i32>>,
    streams: Rc<Cell<i32>>,
    choir: Choir,
}

impl Pool {
    pub(super) fn new(files: Rc<RefCell<FileIndex>>, ledger: SharedLedger, stash: SharedStash, backend: Rc<dyn Backend>, choir: Choir) -> Self {
        Self {
            files,
            ledger,
            stash,
            backend,
            buffers: Rc::new(Cell::new(0)),
            streams: Rc::new(Cell::new(0)),
            choir,
        }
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

        let bytes = self
            .stash
            .borrow_mut()
            .read(&source, &self.files.borrow())
            .map(|bytes| bytes.to_vec())
            .inspect_err(|error| warn!("emu: {name} could not be read: {error}"))
            .ok()?;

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
            backend: Rc::clone(&self.backend),
            claims: Rc::clone(claims),
        });

        let mut voices = self.choir.0.borrow_mut();

        voices.retain(|held| held.strong_count() > 0);
        voices.push(Rc::downgrade(&voice));
        drop(voices);

        Some(voice)
    }
}

impl AudioHost for Pool {
    fn resume_all(&mut self) {}

    fn active_sources(&mut self) -> i32 {
        self.choir.0.borrow().iter().filter_map(Weak::upgrade).filter(|voice| voice.is_playing()).count() as i32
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

pub(super) fn parse_caf(bytes: &[u8]) -> Option<Effect> {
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
                    let sample = if flags & LITTLE_ENDIAN != 0 {
                        i16::from_le_bytes(word)
                    } else {
                        i16::from_be_bytes(word)
                    };

                    f32::from(sample) / f32::from(i16::MAX)
                })
                .collect();

            return Some(Effect {
                channels: channels as u16,
                rate,
                samples: Arc::from(samples),
            });
        }

        at = body.checked_add(usize::try_from(size).ok()?)?;
    }

    None
}
