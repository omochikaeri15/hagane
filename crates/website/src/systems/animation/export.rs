use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use futures_channel::oneshot;
use serde::{Deserialize, Serialize};
use tracing::warn;

use codex::graphics::rig::Animation;
use foundry::domains::settings::Settings;
use foundry::systems::animation::export::{ExportFormat, ExportMode, ExportRequest, FrameTiming, ShowcaseLengths, process};
use foundry::systems::animation::{Loop, MotionSet, Role, name_prefix};
use foundry::systems::combat::Bodies;
use foundry::Vfs;

use crate::platform::export::{Event, Job, Reel, Subject, Take};
use crate::platform::Platform;
use crate::systems::context;
use crate::widget::drawer;
use crate::widget::{Popup, Toggle};

use super::{Held, Motions, Recipe, Region, ViewerState, file_name, offset_of, remember_settings, state};

const TITLE: &str = "Export Animation";
const AXES: [&str; 4] = ["X", "Y", "W", "H"];
const WIDTH: f32 = 320.0;
const KEPT_KEY: &str = "export";
const DEFAULT_CULL: i32 = 100;
const PERCENT_MIN: i32 = 0;
const PERCENT_MAX: i32 = 100;
const SHOWN_MS: u32 = 3000;
const FPS: i32 = 30;
const SMALLEST: f32 = 0.1;
const NOTHING_LOADED: &str = "Load an animation first";
const NOTHING_TO_MEASURE: &str = "Nothing to measure";
const OPAQUE_HINT: &str = "This video format requires a background";
const DESKTOP_FORMATS: [ExportFormat; 6] = [ExportFormat::Gif, ExportFormat::WebP, ExportFormat::Avif, ExportFormat::Jxl, ExportFormat::Png, ExportFormat::Zip];
const PHONE_FORMATS: [ExportFormat; 6] = [ExportFormat::Gif, ExportFormat::WebP, ExportFormat::Zip, ExportFormat::Png, ExportFormat::Jxl, ExportFormat::Avif];

type Key = (String, Option<usize>);

#[derive(Clone, PartialEq, Serialize, Deserialize, Default)]
struct Kept {
    format: Option<String>,
    quality: Option<i32>,
    compression: Option<i32>,
    background: bool,
    debug: bool,
}

#[derive(Clone, PartialEq)]
enum Outcome {
    Completed,
    Terminated,
    Failed(String),
}

#[derive(Clone, PartialEq)]
enum Phase {
    Running,
    Done(Outcome),
}

#[derive(Clone, PartialEq)]
struct Run {
    id: u32,
    phase: Phase,
    rendered: u32,
    encoded: u32,
    total: u32,
}

#[derive(Clone, PartialEq)]
enum Found {
    Done,
    Terminated,
    Error(String),
}

#[derive(Clone, PartialEq)]
enum Hunt {
    Running,
    Done(Found),
}

#[derive(Clone, PartialEq)]
struct Search {
    id: u32,
    phase: Hunt,
    frames: u32,
}

#[derive(Clone, PartialEq)]
struct Form {
    frame_start: i32,
    frame_end: i32,
    min_frame: i32,
    max_frame: i32,
    frame_start_str: String,
    frame_end_str: String,
    mode: ExportMode,
    loop_supported: bool,
    loopable: bool,
    showcasable: bool,
    loop_tolerance: i32,
    loop_tolerance_str: String,
    loop_min: i32,
    loop_min_str: String,
    loop_max: Option<i32>,
    loop_max_str: String,
    cull_percent: i32,
    cull_percent_str: String,
    showcase_str: [String; 4],
    showcase_len: [i32; 4],
    detected: [i32; 3],
    zoom: f32,
    region: [f32; 4],
    region_str: [String; 4],
    file_name: String,
    name_prefix: String,
    format: ExportFormat,
    quality_percent: i32,
    quality_percent_str: String,
    compression_percent: i32,
    compression_percent_str: String,
    background: bool,
    user_bg_preference: bool,
    debug: bool,
    synced_key: Option<Key>,
    ranged: bool,
    scanned_showcase: Option<String>,
}

const WALK: usize = 0;
const IDLE: usize = 1;
const ATTACK: usize = 2;
const KB: usize = 3;
const ROLES: [Role; 4] = [Role::Walk, Role::Idle, Role::Attack, Role::Knockback];
const ROLE_LABELS: [&str; 4] = ["Walk", "Idle", "Attack", "Knockback"];

impl Default for Form {
    fn default() -> Self {
        Self {
            frame_start: 0,
            frame_end: 0,
            min_frame: 0,
            max_frame: 100,
            frame_start_str: String::new(),
            frame_end_str: String::new(),
            mode: ExportMode::Manual,
            loop_supported: false,
            loopable: true,
            showcasable: false,
            loop_tolerance: 30,
            loop_tolerance_str: String::new(),
            loop_min: 15,
            loop_min_str: String::new(),
            loop_max: None,
            loop_max_str: String::new(),
            cull_percent: DEFAULT_CULL,
            cull_percent_str: String::new(),
            showcase_str: Default::default(),
            showcase_len: [115, 115, 0, 60],
            detected: [115, 115, 0],
            zoom: 1.0,
            region: [0.0; 4],
            region_str: Default::default(),
            file_name: String::new(),
            name_prefix: String::new(),
            format: ExportFormat::WebP,
            quality_percent: 80,
            quality_percent_str: String::new(),
            compression_percent: 30,
            compression_percent_str: String::new(),
            background: false,
            user_bg_preference: false,
            debug: false,
            synced_key: None,
            ranged: false,
            scanned_showcase: None,
        }
    }
}

fn forced_opaque(format: &ExportFormat) -> bool {
    matches!(format, ExportFormat::Mp4 | ExportFormat::Mkv | ExportFormat::Webm)
}

fn percentage(input: &str, empty: i32) -> Option<(i32, String)> {
    let trimmed = input.trim();

    if trimmed.is_empty() {
        return Some((empty, String::new()));
    }

    let parsed = trimmed.parse::<i32>().ok()?;

    (PERCENT_MIN..=PERCENT_MAX).contains(&parsed).then(|| (parsed, trimmed.to_owned()))
}

fn typed(percent: i32, empty: i32) -> String {
    if percent == empty { String::new() } else { percent.to_string() }
}

fn typable(value: &str, negative: bool, decimal: bool) -> bool {
    let mut dotted = false;

    value.chars().enumerate().all(|(index, glyph)| match glyph {
        '0'..='9' => true,
        '-' => negative && index == 0,
        '.' if decimal && !dotted => {
            dotted = true;
            true
        }
        _ => false,
    })
}

fn mode_label(mode: &ExportMode) -> &'static str {
    match mode {
        ExportMode::Manual => "Manual",
        ExportMode::Loop => "Loop",
        ExportMode::Showcase => "Showcase",
    }
}

fn format_label(format: &ExportFormat) -> &'static str {
    match format {
        ExportFormat::Gif => "GIF",
        ExportFormat::WebP => "WebP",
        ExportFormat::Avif => "AVIF",
        ExportFormat::Jxl => "JXL",
        ExportFormat::Png => "PNG",
        ExportFormat::Mp4 => "MP4",
        ExportFormat::Mkv => "MKV",
        ExportFormat::Webm => "WebM",
        ExportFormat::Zip => "ZIP",
    }
}

fn formats(phone: bool, films: bool) -> Vec<ExportFormat> {
    let listed = if phone { PHONE_FORMATS } else { DESKTOP_FORMATS };
    let mut held: Vec<ExportFormat> = listed.to_vec();

    if films {
        let at = if phone { held.len() } else { held.len() - 1 };

        held.insert(at, ExportFormat::Mp4);
    }

    held
}

impl Form {
    fn offered(&self) -> Vec<ExportMode> {
        [ExportMode::Manual, ExportMode::Loop, ExportMode::Showcase]
            .into_iter()
            .filter(|mode| match mode {
                ExportMode::Manual => true,
                ExportMode::Loop => self.loopable,
                ExportMode::Showcase => self.showcasable,
            })
            .collect()
    }

    fn with_settings(settings: &Settings, kept: Kept, listed: &[ExportFormat], previous: &Form) -> Self {
        let format = kept.format.as_deref().and_then(|label| listed.iter().find(|format| format_label(format) == label)).cloned().unwrap_or(ExportFormat::WebP);
        let animation = &settings.animation;

        Self {
            cull_percent: animation.bounds_cull,
            cull_percent_str: typed(animation.bounds_cull, DEFAULT_CULL),
            showcase_len: [animation.default_showcase_walk, animation.default_showcase_idle, 0, animation.default_showcase_kb],
            detected: [animation.default_showcase_walk, animation.default_showcase_idle, 0],
            mode: previous.mode.clone(),
            background: forced_opaque(&format) || kept.background,
            user_bg_preference: kept.background,
            debug: kept.debug,
            quality_percent: kept.quality.unwrap_or(80),
            quality_percent_str: kept.quality.map_or_else(String::new, |value| value.to_string()),
            compression_percent: kept.compression.unwrap_or(30),
            compression_percent_str: kept.compression.map_or_else(String::new, |value| value.to_string()),
            format,
            synced_key: previous.synced_key.clone(),
            ..Self::default()
        }
    }

    fn request(&self) -> ExportRequest {
        ExportRequest {
            timing: FrameTiming { mode: self.mode.clone(), frame_start: self.frame_start, frame_end: self.frame_end },
            showcase: self.lengths(),
            file_name: (!self.file_name.trim().is_empty()).then(|| self.file_name.clone()),
            name_prefix: self.name_prefix.clone(),
            format: self.format.clone(),
            quality_percent: self.quality_percent as u32,
            compression_percent: self.compression_percent as u32,
            fps: FPS as u32,
            width: self.region[2].round() as u32,
            height: self.region[3].round() as u32,
            background: self.background,
        }
    }

    fn lengths(&self) -> ShowcaseLengths {
        ShowcaseLengths { walk: self.showcase_len[WALK], idle: self.showcase_len[IDLE], attack: self.showcase_len[ATTACK], kb: self.showcase_len[KB] }
    }

    fn set_region(&mut self, region: Region) {
        self.region = [region.x, region.y, region.w, region.h];
        self.region_str = [region.x.to_string(), region.y.to_string(), region.w.to_string(), region.h.to_string()];
        self.zoom = 1.0;
    }

    fn clear_region(&mut self) {
        self.region = [0.0; 4];
        self.region_str = Default::default();
        self.zoom = 1.0;
    }

    fn camera(&self, open: bool) -> Option<Region> {
        (open && self.framed()).then(|| Region { x: self.region[0], y: self.region[1], w: self.region[2], h: self.region[3] })
    }

    fn framed(&self) -> bool {
        self.region[2] > SMALLEST && self.region[3] > SMALLEST
    }

    fn shown_range(&self) -> (i32, i32) {
        match self.mode {
            ExportMode::Showcase => {
                let total: i32 = self.showcase_len.iter().sum();

                (0, if total > 0 { total - 1 } else { 0 })
            }
            _ => (self.frame_start, self.frame_end),
        }
    }

    fn name_hint(&self) -> String {
        let (start, end) = self.shown_range();
        let range = if start == end { format!("{start}f") } else { format!("{start}f~{end}f") };
        let prefix = match self.mode {
            ExportMode::Showcase => self.name_prefix.split('.').next().map_or_else(|| "unit.showcase".to_owned(), |first| format!("{first}.showcase")),
            _ => self.name_prefix.clone(),
        };

        if prefix.is_empty() { "animation".to_owned() } else { format!("{prefix}.{range}") }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Exports {
    form: Signal<Form>,
    job: Signal<Option<Run>>,
    looping: Signal<Option<Search>>,
    bounding: Signal<Option<Search>>,
    open: Signal<bool>,
    picking: Signal<bool>,
}

pub(super) fn provide() -> Exports {
    use_context_provider(|| Exports {
        form: Signal::new(Form::default()),
        job: Signal::new(None),
        looping: Signal::new(None),
        bounding: Signal::new(None),
        open: Signal::new(false),
        picking: Signal::new(false),
    })
}

pub(super) fn exports() -> Exports {
    use_context::<Exports>()
}

fn kept(platform: &Platform) -> Kept {
    platform.host().recall(KEPT_KEY).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default()
}

fn keep(platform: &Platform, change: impl FnOnce(&mut Kept)) {
    let mut held = kept(platform);

    change(&mut held);

    if let Ok(json) = serde_json::to_string(&held) {
        platform.host().remember(KEPT_KEY, &json);
    }
}

fn running(search: Option<&Search>) -> bool {
    search.is_some_and(|search| search.phase == Hunt::Running)
}

struct Shown<'a> {
    motions: &'a Motions,
    index: Option<usize>,
    anim: Option<&'a Animation>,
    vfs: Option<&'a Vfs>,
}

impl Shown<'_> {
    fn key(&self) -> Key {
        (self.motions.set.name.clone(), self.index)
    }

    fn set(&self) -> &MotionSet {
        &self.motions.set
    }

    fn anim(&self) -> Option<&Animation> {
        self.anim
    }

    fn looping(&self) -> Loop {
        self.index.and_then(|index| self.set().motions.get(index)).map_or(Loop::Frames, |motion| motion.looping)
    }
}

fn wanted(motions: &Motions, vfs: &Vfs) -> Vec<Box<str>> {
    let mut names: BTreeSet<Box<str>> = BTreeSet::new();

    for motion in &motions.set.motions {
        names.extend([&motion.rig.png, &motion.rig.cut, &motion.rig.model].into_iter().chain(motion.file.as_ref()).filter_map(file_name));
    }

    names.extend(motions.reads.iter().filter_map(|read| vfs.find(read.as_ref())).filter_map(|path| path.file_name().and_then(|name| name.to_str()).map(Box::from)));
    names.into_iter().collect()
}

struct Aim {
    targets: Bodies,
    motions: Motions,
    names: Option<Vec<Box<str>>>,
    index: Option<usize>,
    offset: Option<usize>,
}

async fn reel(platform: &Platform, aim: &Aim, priority: Vec<String>) -> Option<Reel> {
    let Aim { targets, motions, names, index, offset } = aim;
    let subject = match motions.recipe.as_ref()? {
        Recipe::Cat(cat, form) => Subject::Cat(Box::new((**cat).clone()), *form as u32),
        Recipe::Enemy(enemy) => Subject::Enemy(Box::new((**enemy).clone())),
    };
    let files = platform.host().fetch(names.clone()?, Box::new(|_| {})).await.inspect_err(|fault| warn!("The files of an export could not be fetched: {fault}")).ok()?;

    Some(Reel { subject, priority, files, motion: index.map(|at| at as u32), offset: offset.map(|row| row as u32), targets: *targets })
}

impl Exports {
    fn busy(self) -> bool {
        self.job.peek().as_ref().is_some_and(|run| run.phase == Phase::Running)
    }

    fn fade<T: Clone + PartialEq + 'static>(self, platform: &Platform, mut slot: Signal<Option<T>>) {
        let shown = slot.peek().clone();
        let waiting = platform.host().sleep(SHOWN_MS);

        spawn_forever(async move {
            waiting.await;

            if *slot.peek() == shown {
                slot.set(None);
            }
        });
    }

    fn sync(self, platform: &Platform, shown: &Shown<'_>, settings: &Settings, listed: &[ExportFormat]) {
        let mut form = self.form;
        let key = shown.key();

        if form.peek().synced_key.as_ref() == Some(&key) && (form.peek().ranged || shown.anim().is_none()) {
            return self.scan(shown, settings);
        }

        let mut held = form.peek().clone();
        let unit_changed = held.synced_key.as_ref().is_none_or(|(name, _)| *name != key.0);

        held.synced_key = Some(key);
        held.ranged = shown.anim().is_some();

        if unit_changed {
            held = Form::with_settings(settings, kept(platform), listed, &held);
        }

        let looping = shown.looping();

        held.loop_supported = looping.native(shown.anim());
        held.loopable = shown.index.and_then(|index| shown.set().motions.get(index)).and_then(|motion| motion.role).is_none_or(Role::loops);
        held.showcasable = shown.set().motions.iter().any(|motion| motion.role.is_some() && motion.file.is_some());

        let unsupported = (held.mode == ExportMode::Loop && !(held.loop_supported && held.loopable)) || (held.mode == ExportMode::Showcase && !held.showcasable);

        if unsupported {
            held.mode = ExportMode::Manual;
            held.frame_start = 0;
            held.frame_end = 0;
            held.frame_start_str.clear();
            held.frame_end_str.clear();
        }

        if held.mode != ExportMode::Showcase {
            let (min, max) = shown.anim().map_or((0, 0), |anim| (looping.first(anim), looping.declared(anim) - 1));

            held.min_frame = min;
            held.max_frame = max;
            held.frame_start = min;
            held.frame_end = max;
            held.frame_start_str.clear();
            held.frame_end_str.clear();
        }

        let slug = shown.index.and_then(|index| shown.set().motions.get(index)).map_or_else(|| "anim".to_owned(), |motion| motion.slug());

        held.name_prefix = name_prefix(&shown.set().name, &slug);
        form.set(held);
        self.scan(shown, settings);
    }

    fn scan(self, shown: &Shown<'_>, settings: &Settings) {
        let mut form = self.form;

        if form.peek().mode != ExportMode::Showcase || form.peek().scanned_showcase.as_deref() == Some(shown.set().name.as_str()) {
            return;
        }

        let Some(vfs) = shown.vfs else {
            return;
        };
        let parse = |role: Role| -> Option<(Animation, Loop)> {
            let motion = shown.set().motions.iter().find(|motion| motion.role == Some(role))?;
            let bytes = vfs.read(&motion.file.as_ref()?.path).ok()?;

            Animation::parse(&bytes).ok().map(|anim| (anim, motion.looping))
        };
        let mut held = form.peek().clone();
        let defaults = [settings.animation.default_showcase_walk, settings.animation.default_showcase_idle];

        held.scanned_showcase = Some(shown.set().name.clone());

        for (at, role) in ROLES.into_iter().enumerate() {
            if !shown.set().motions.iter().any(|motion| motion.role == Some(role) && motion.file.is_some()) {
                held.showcase_len[at] = 0;
            }
        }

        if let Some((attack, looping)) = parse(Role::Attack) {
            let total = looping.frames(&attack) - looping.first(&attack);

            held.detected[ATTACK] = total;

            if held.showcase_str[ATTACK].is_empty() {
                held.showcase_len[ATTACK] = total;
            }
        }

        for (at, role) in [(WALK, Role::Walk), (IDLE, Role::Idle)] {
            if let Some((anim, looping)) = parse(role) {
                let length = if looping.frames(&anim) - looping.first(&anim) <= 2 { 0 } else { defaults[at] };

                held.detected[at] = length;

                if held.showcase_str[at].is_empty() || held.showcase_len[at] == defaults[at] {
                    held.showcase_len[at] = length;
                }
            }
        }

        form.set(held);
    }

    fn begin(self, platform: &Platform, aim: Aim, settings: Signal<Settings>) {
        let (mut form, mut job) = (self.form, self.job);

        let live = job.peek().clone().filter(|run| run.phase == Phase::Running);

        if let Some(run) = live {
            platform.host().abort_export(run.id);
            job.set(Some(Run { phase: Phase::Done(Outcome::Terminated), ..run }));

            return self.fade(platform, job);
        }

        if form.peek().synced_key.is_none() || !form.peek().framed() {
            return;
        }

        form.with_mut(|form| {
            form.region[2] = form.region[2].round();
            form.region[3] = form.region[3].round();
        });

        let held = form.peek().clone();
        let request = held.request();
        let config = process::build_config(&request);
        let total = ((config.end_frame - config.start_frame).abs() + 1) as u32;
        let marks = held.debug.then(|| settings.peek().animation.clone());
        let priority = settings.peek().scanner_config(None).language_priority;
        let platform = platform.clone();
        let exports = self;

        job.set(Some(Run { id: 0, phase: Phase::Running, rendered: 0, encoded: 0, total }));
        spawn_forever(async move {
            let Some(reel) = reel(&platform, &aim, priority).await else {
                job.set(Some(Run { id: 0, phase: Phase::Done(Outcome::Failed(NOTHING_LOADED.to_owned())), rendered: 0, encoded: 0, total }));

                return exports.fade(&platform, job);
            };

            if !job.peek().as_ref().is_some_and(|run| run.phase == Phase::Running) {
                return;
            }

            let take = Take { reel, request, region: (held.region[0], held.region[1]), zoom: held.zoom, marks };
            let (sender, ended) = oneshot::channel::<Event>();
            let sender = RefCell::new(Some(sender));
            let watch = Rc::new(move |event: Event| {
                let mut job = job;

                match event {
                    Event::Rendered(done) => job.with_mut(|held| {
                        if let Some(run) = held.as_mut().filter(|run| run.phase == Phase::Running) {
                            run.rendered = done;
                        }
                    }),
                    Event::Encoded(done) => job.with_mut(|held| {
                        if let Some(run) = held.as_mut().filter(|run| run.phase == Phase::Running) {
                            run.encoded = done;
                        }
                    }),
                    ending if ending.ends() => {
                        if let Some(sender) = sender.borrow_mut().take() {
                            let _ = sender.send(ending);
                        }
                    }
                    _ => {}
                }
            });

            match platform.host().export(Job::Export(Box::new(take)), watch) {
                Ok(id) => job.with_mut(|held| {
                    if let Some(run) = held.as_mut() {
                        run.id = id;
                    }
                }),
                Err(fault) => {
                    warn!("An export could not be started: {fault}");
                    job.set(Some(Run { id: 0, phase: Phase::Done(Outcome::Failed(fault.to_string())), rendered: 0, encoded: 0, total }));

                    return exports.fade(&platform, job);
                }
            }

            let Ok(ending) = ended.await else {
                return;
            };
            let Some(run) = job.peek().clone().filter(|run| run.phase == Phase::Running) else {
                return;
            };
            let outcome = match ending {
                Event::Done { name, mime, bytes } => {
                    platform.host().download(&name, &mime, bytes);

                    Outcome::Completed
                }
                Event::Failed(reason) | Event::Lost(reason) => Outcome::Failed(reason),
                _ => Outcome::Failed(NOTHING_LOADED.to_owned()),
            };

            job.set(Some(Run { phase: Phase::Done(outcome), ..run }));
            exports.fade(&platform, job);
        });
    }

    fn search(self, platform: &Platform, mut slot: Signal<Option<Search>>, aim: Aim, settings: Signal<Settings>, plan: impl FnOnce(Reel) -> Job + 'static) {
        if self.busy() {
            return;
        }

        let live = slot.peek().clone().filter(|search| search.phase == Hunt::Running);

        if let Some(search) = live {
            platform.host().abort_export(search.id);
            slot.set(Some(Search { phase: Hunt::Done(Found::Terminated), ..search }));

            return self.fade(platform, slot);
        }

        let Some(key) = self.form.peek().synced_key.clone() else {
            return;
        };
        let priority = settings.peek().scanner_config(None).language_priority;
        let platform = platform.clone();
        let exports = self;
        let form = self.form;

        slot.set(Some(Search { id: 0, phase: Hunt::Running, frames: 0 }));
        spawn_forever(async move {
            let settled = |found: Found| Some(Search { id: 0, phase: Hunt::Done(found), frames: 0 });
            let Some(reel) = reel(&platform, &aim, priority).await else {
                slot.set(settled(Found::Error(NOTHING_LOADED.to_owned())));

                return exports.fade(&platform, slot);
            };

            if !running(slot.peek().as_ref()) {
                return;
            }

            let (sender, ended) = oneshot::channel::<Event>();
            let sender = RefCell::new(Some(sender));
            let watch = Rc::new(move |event: Event| {
                let mut slot = slot;

                match event {
                    Event::Searching(frames) => slot.with_mut(|held| {
                        if let Some(search) = held.as_mut().filter(|search| search.phase == Hunt::Running) {
                            search.frames = frames;
                        }
                    }),
                    ending if ending.ends() => {
                        if let Some(sender) = sender.borrow_mut().take() {
                            let _ = sender.send(ending);
                        }
                    }
                    _ => {}
                }
            });

            match platform.host().export(plan(reel), watch) {
                Ok(id) => slot.with_mut(|held| {
                    if let Some(search) = held.as_mut() {
                        search.id = id;
                    }
                }),
                Err(fault) => {
                    warn!("A search could not be started: {fault}");
                    slot.set(settled(Found::Error(fault.to_string())));

                    return exports.fade(&platform, slot);
                }
            }

            let Ok(ending) = ended.await else {
                return;
            };
            let Some(search) = slot.peek().clone().filter(|search| search.phase == Hunt::Running) else {
                return;
            };
            let mut form = form;
            let applies = form.peek().synced_key.as_ref() == Some(&key);
            let found = match ending {
                Event::Looped(start, end) => {
                    if applies {
                        form.with_mut(|form| {
                            form.frame_start = start;
                            form.frame_end = end;
                            form.frame_start_str = start.to_string();
                            form.frame_end_str = end.to_string();
                        });
                    }

                    Found::Done
                }
                Event::Bounded(Some([x, y, w, h])) => {
                    if applies {
                        form.with_mut(|form| form.set_region(Region { x, y, w, h }));
                    }

                    Found::Done
                }
                Event::Bounded(None) => {
                    if applies {
                        form.with_mut(Form::clear_region);
                    }

                    Found::Error(NOTHING_TO_MEASURE.to_owned())
                }
                Event::Lost(reason) | Event::Failed(reason) => Found::Error(reason),
                _ => Found::Error(NOTHING_TO_MEASURE.to_owned()),
            };

            slot.set(Some(Search { phase: Hunt::Done(found), ..search }));
            exports.fade(&platform, slot);
        });
    }
}

fn face(search: Option<&Search>, idle: &'static str, abort: &'static str, terminated: &'static str, locked: bool) -> (&'static str, &'static str, bool) {
    match search.map(|search| &search.phase) {
        Some(Hunt::Running) => (abort, "btn btn-danger export-wide", true),
        Some(Hunt::Done(Found::Terminated)) => (terminated, "btn btn-danger export-wide", !locked),
        _ => (idle, "btn btn-neutral export-wide", !locked),
    }
}

fn told(search: &Search, ended: &'static str) -> String {
    match &search.phase {
        Hunt::Running => format!("Searching | {} frames", search.frames),
        Hunt::Done(Found::Done) => "Done".to_owned(),
        Hunt::Done(Found::Terminated) => ended.to_owned(),
        Hunt::Done(Found::Error(message)) => message.clone(),
    }
}

fn status(job: Option<&Run>, looping: Option<&Search>, bounding: Option<&Search>) -> (f32, String) {
    if let Some(search) = bounding.filter(|search| search.phase == Hunt::Running) {
        return (1.0, told(search, "Bounds Terminated!"));
    }

    if let Some(search) = looping.filter(|search| search.phase == Hunt::Running) {
        return (1.0, told(search, "Loop Terminated!"));
    }

    if let Some(run) = job {
        let ratio = |value: u32| (value as f32 / run.total.max(1) as f32).min(1.0);

        return match &run.phase {
            Phase::Running if run.rendered < run.total => (ratio(run.rendered), format!("Rendering | {}f/{}f ({}%)", run.rendered, run.total, (ratio(run.rendered) * 100.0) as i32)),
            Phase::Running => (ratio(run.encoded), format!("Encoding | {}f/{}f ({}%)", run.encoded, run.total, (ratio(run.encoded) * 100.0) as i32)),
            Phase::Done(Outcome::Completed) => (1.0, "Done".to_owned()),
            Phase::Done(Outcome::Terminated) => (1.0, "Ready".to_owned()),
            Phase::Done(Outcome::Failed(reason)) => (1.0, reason.clone()),
        };
    }

    if let Some(search) = looping {
        return (1.0, told(search, "Loop Terminated!"));
    }

    if let Some(search) = bounding {
        return (1.0, told(search, "Bounds Terminated!"));
    }

    (1.0, "Ready".to_owned())
}

#[component]
fn Field(label: &'static str, children: Element) -> Element {
    rsx! {
        div { class: "export-field",
            span { class: "export-label", "{label}" }
            {children}
        }
    }
}

#[component]
pub(super) fn Exporter(motions: Memo<Motions>, loaded: Memo<Held>) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let tables = context::shared();
    let mut viewer: ViewerState = state();
    let exports = exports();
    let (mut form, mut open, mut picking) = (exports.form, exports.open, exports.picking);
    let phone = (drawer::drawers().compact)();
    let listed = use_memo({
        let platform = platform.clone();

        move || formats(phone, platform.host().films())
    });
    let chosen = use_memo(move || motions.read().chosen((viewer.selected_label)().as_deref()));
    let syncer = platform.clone();

    use_effect(move || {
        let (held, index, playing, tables) = (motions.read(), chosen(), loaded.read(), tables.read());
        let vfs = tables.as_ref().map(|globals| &globals.0.vault().vfs);
        let _ = form.read().mode.clone();

        if held.recipe.is_none() {
            return;
        }

        exports.sync(&syncer, &Shown { motions: &held, index, anim: playing.0.anim.as_deref(), vfs }, &settings.peek(), &listed.read());
    });

    use_effect(move || {
        let (selecting, region) = ((viewer.selecting)(), (viewer.region)());

        if !*picking.peek() || selecting || motions.read().recipe.is_none() {
            return;
        }

        if let Some(region) = region {
            form.with_mut(|form| form.set_region(region));
        }

        picking.set(false);
        open.set(true);
    });

    use_effect(move || {
        let wanted = form.read().camera(open());

        if motions.read().recipe.is_some() && !picking() && *viewer.region.peek() != wanted {
            viewer.region.set(wanted);
        }
    });

    let (sparer, idler) = (platform.clone(), platform.clone());

    use_effect(move || sparer.host().spare_export(open() && motions.read().recipe.is_some()));
    use_drop(move || idler.host().spare_export(false));

    if motions.read().recipe.is_none() {
        return rsx! {};
    }

    let held = form();
    let (job, looping, bounding) = ((exports.job)(), (exports.looping)(), (exports.bounding)());
    let locked = job.as_ref().is_some_and(|run| run.phase == Phase::Running);
    let (loop_active, bounds_active) = (running(looping.as_ref()), running(bounding.as_ref()));
    let offered = held.offered();
    let (loop_label, loop_class, loop_enabled) = face(looping.as_ref(), "Find Loop", "Abort Loop", "Loop Terminated!", locked);
    let (bounds_label, bounds_class, bounds_enabled) = face(bounding.as_ref(), "Use Bounds", "Abort Bounds", "Terminated!", locked);
    let (ratio, told) = status(job.as_ref(), looping.as_ref(), bounding.as_ref());
    let valid = held.framed();
    let (export_label, export_class, export_enabled) = match job.as_ref().map(|run| &run.phase) {
        Some(Phase::Running) => ("Abort Export", "btn btn-danger export-wide", true),
        Some(Phase::Done(Outcome::Terminated)) => ("Export Terminated!", "btn btn-danger export-wide", valid && !loop_active && !bounds_active),
        _ if valid => ("Begin Export", "btn btn-primary export-wide", !loop_active && !bounds_active),
        _ => ("No Camera Set", "btn btn-neutral export-wide", false),
    };
    let opaque = forced_opaque(&held.format);
    let aimed = move || Aim { targets: tables.peek().as_ref().map_or_else(Bodies::default, |globals| globals.0.bodies()), motions: motions.peek().clone(), names: tables.peek().as_ref().map(|globals| wanted(&motions.peek(), &globals.0.vault().vfs)), index: *chosen.peek(), offset: offset_of(loaded.peek().0.rig.as_deref(), *viewer.placement.peek()) };
    let kb_hint = settings.read().animation.default_showcase_kb;
    let hints = [held.detected[WALK], held.detected[IDLE], held.detected[ATTACK], kb_hint];
    let (looper, bounder, starter, culler, rememberer) = (platform.clone(), platform.clone(), platform.clone(), platform.clone(), platform.clone());
    let (qualifier, compressor, backer, debugger) = (platform.clone(), platform.clone(), platform.clone(), platform.clone());

    rsx! {
        Popup { title: TITLE, open, width: WIDTH, class: "export-popup",
            div { class: "export-body",
                div { class: "export-scroll scroll",
                    div { class: "section",
                        div { class: "section-title", "Input" }
                        div { class: "rule" }
                        Field { label: "Mode",
                            select { class: "combo export-combo", value: "{mode_label(&held.mode)}",
                                onchange: move |event: FormEvent| {
                                    let picked = [ExportMode::Manual, ExportMode::Loop, ExportMode::Showcase].into_iter().find(|mode| mode_label(mode) == event.value()).unwrap_or(ExportMode::Manual);

                                    form.with_mut(|form| {
                                        if picked == ExportMode::Showcase {
                                            form.showcase_str = Default::default();
                                        }

                                        form.mode = picked;
                                    });
                                },
                                for mode in offered.iter() {
                                    option { key: "{mode_label(mode)}", selected: *mode == held.mode, "{mode_label(mode)}" }
                                }
                            }
                        }
                        if held.mode != ExportMode::Showcase {
                            Field { label: "Frames",
                                input { class: "input export-small", r#type: "text", inputmode: "numeric", placeholder: "{held.min_frame}", value: "{held.frame_start_str}",
                                    oninput: move |event: FormEvent| form.with_mut(|form| {
                                        let value = event.value();

                                        if value.trim().is_empty() {
                                            form.frame_start = form.min_frame;
                                        } else if let Ok(parsed) = value.trim().parse::<i32>() {
                                            form.frame_start = parsed;
                                        }

                                        form.frame_start_str = value;
                                    }),
                                }
                                span { class: "export-tilde", "~" }
                                input { class: "input export-small", r#type: "text", inputmode: "numeric", placeholder: "{held.max_frame}", value: "{held.frame_end_str}",
                                    oninput: move |event: FormEvent| form.with_mut(|form| {
                                        let value = event.value();

                                        if value.trim().is_empty() {
                                            form.frame_end = form.max_frame;
                                        } else if let Ok(parsed) = value.trim().parse::<i32>() {
                                            form.frame_end = parsed;
                                        }

                                        form.frame_end_str = value;
                                    }),
                                }
                            }
                        }
                        if held.mode == ExportMode::Loop {
                            Field { label: "Tolerance",
                                input { class: "input export-small", r#type: "text", inputmode: "numeric", placeholder: "30", value: "{held.loop_tolerance_str}",
                                    oninput: move |event: FormEvent| form.with_mut(|form| {
                                        let value = event.value();

                                        if typable(&value, false, false) {
                                            if let Ok(parsed) = value.parse::<i32>() {
                                                form.loop_tolerance = parsed;
                                            }

                                            form.loop_tolerance_str = value;
                                        }
                                    }),
                                }
                            }
                            Field { label: "Min Frames",
                                input { class: "input export-small", r#type: "text", inputmode: "numeric", placeholder: "15", value: "{held.loop_min_str}",
                                    oninput: move |event: FormEvent| form.with_mut(|form| {
                                        let value = event.value();

                                        if let Ok(parsed) = value.parse::<i32>() {
                                            form.loop_min = parsed;
                                        }

                                        form.loop_min_str = value;
                                    }),
                                }
                            }
                            Field { label: "Max Frames",
                                input { class: "input export-small", r#type: "text", inputmode: "numeric", placeholder: "None", value: "{held.loop_max_str}",
                                    oninput: move |event: FormEvent| form.with_mut(|form| {
                                        let value = event.value();

                                        form.loop_max = value.parse::<i32>().ok();
                                        form.loop_max_str = value;
                                    }),
                                }
                            }
                            button { class: "{loop_class}", disabled: !loop_enabled,
                                onclick: move |_| {
                                    let held = form.peek().clone();
                                    let (tolerance, least, most) = (held.loop_tolerance as f32, held.loop_min, held.loop_max);

                                    exports.search(&looper, exports.looping, aimed(), settings, move |reel| Job::Loop { reel, tolerance, least, most });
                                },
                                "{loop_label}"
                            }
                        }
                        if held.mode == ExportMode::Showcase {
                            for (at, label) in ROLE_LABELS.into_iter().enumerate() {
                                Field { key: "{label}", label,
                                    input { class: "input export-small", r#type: "text", inputmode: "numeric", placeholder: "{hints[at]}", value: "{held.showcase_str[at]}",
                                        oninput: move |event: FormEvent| form.with_mut(|form| {
                                            let value = event.value();
                                            let parsed = if value.trim().is_empty() { Some(hints[at]) } else { value.parse::<i32>().ok() };

                                            if let Some(parsed) = parsed {
                                                form.showcase_len[at] = parsed;
                                            }

                                            form.showcase_str[at] = value;
                                        }),
                                    }
                                }
                            }
                        }
                    }
                    div { class: "section",
                        div { class: "section-title", "Camera" }
                        div { class: "rule" }
                        div { class: "export-field",
                            span { "Auto-Bounds Cull Faint %" }
                            input { class: "input export-small", r#type: "text", inputmode: "numeric", placeholder: "{DEFAULT_CULL}", value: "{held.cull_percent_str}",
                                oninput: move |event: FormEvent| {
                                    let Some((percent, text)) = percentage(&event.value(), DEFAULT_CULL) else {
                                        return;
                                    };
                                    let mut settings = settings;

                                    form.with_mut(|form| {
                                        form.cull_percent = percent;
                                        form.cull_percent_str = text;
                                    });
                                    settings.write().animation.bounds_cull = percent;
                                    remember_settings(&culler, &settings.read());
                                },
                            }
                        }
                        div { class: "export-row",
                            button { class: "btn btn-neutral export-wide", disabled: locked || bounds_active,
                                onclick: move |_| {
                                    picking.set(true);
                                    open.set(false);
                                    viewer.region.set(None);
                                    viewer.selection.set(None);
                                    viewer.selecting.set(true);
                                },
                                "Set Camera"
                            }
                            button { class: "{bounds_class}", disabled: !bounds_enabled,
                                onclick: move |_| {
                                    let held = form.peek().clone();
                                    let cull = held.cull_percent as f32 / 100.0;
                                    let lengths = (held.mode == ExportMode::Showcase).then(|| held.lengths());
                                    let range = (held.frame_start, held.frame_end);

                                    exports.search(&bounder, exports.bounding, aimed(), settings, move |reel| Job::Bounds { reel, cull, lengths, range });
                                },
                                "{bounds_label}"
                            }
                        }
                        div { class: "export-axes",
                            for (which, label) in AXES.into_iter().enumerate() {
                                span { class: "export-axis-label", "{label}" }
                                input { class: "input export-axis-input", r#type: "text", inputmode: "decimal", placeholder: "0", value: "{held.region_str[which]}",
                                    oninput: move |event: FormEvent| form.with_mut(|form| {
                                        let value = event.value();

                                        if !typable(&value, which < 2, true) {
                                            return;
                                        }

                                        if value.trim().is_empty() {
                                            form.region[which] = 0.0;
                                        } else if let Ok(parsed) = value.parse::<f32>() {
                                            form.region[which] = parsed;
                                        }

                                        form.region_str[which] = value;
                                    }),
                                }
                            }
                        }
                    }
                    div { class: "section",
                        div { class: "section-title", "Output" }
                        div { class: "rule" }
                        Field { label: "Name",
                            input { class: "input export-name", r#type: "text", placeholder: "{held.name_hint()}", value: "{held.file_name}",
                                oninput: move |event: FormEvent| form.with_mut(|form| form.file_name = event.value()),
                            }
                        }
                        Field { label: "Format",
                            select { class: "combo export-combo", value: "{format_label(&held.format)}",
                                onchange: move |event: FormEvent| {
                                    let Some(picked) = listed.peek().iter().find(|format| format_label(format) == event.value()).cloned() else {
                                        return;
                                    };
                                    let label = format_label(&picked);

                                    form.with_mut(|form| {
                                        form.background = forced_opaque(&picked) || form.user_bg_preference;
                                        form.format = picked;
                                    });
                                    keep(&rememberer, |kept| kept.format = Some(label.to_owned()));
                                },
                                for format in listed.read().iter() {
                                    option { key: "{format_label(format)}", selected: *format == held.format, "{format_label(format)}" }
                                }
                            }
                        }
                        Field { label: "Quality %",
                            input { class: "input export-small", r#type: "text", inputmode: "numeric", placeholder: "80", value: "{held.quality_percent_str}",
                                oninput: move |event: FormEvent| {
                                    let Some((percent, text)) = percentage(&event.value(), PERCENT_MAX) else {
                                        return;
                                    };

                                    keep(&qualifier, |kept| kept.quality = (!text.is_empty()).then_some(percent));
                                    form.with_mut(|form| {
                                        form.quality_percent = percent;
                                        form.quality_percent_str = text;
                                    });
                                },
                            }
                        }
                        Field { label: "Compress %",
                            input { class: "input export-small", r#type: "text", inputmode: "numeric", placeholder: "30", value: "{held.compression_percent_str}",
                                oninput: move |event: FormEvent| {
                                    let Some((percent, text)) = percentage(&event.value(), PERCENT_MIN) else {
                                        return;
                                    };

                                    keep(&compressor, |kept| kept.compression = (!text.is_empty()).then_some(percent));
                                    form.with_mut(|form| {
                                        form.compression_percent = percent;
                                        form.compression_percent_str = text;
                                    });
                                },
                            }
                        }
                        Toggle { value: held.background || opaque, label: "Background", hint: opaque.then(|| OPAQUE_HINT.to_owned()),
                            onchange: move |enabled: bool| {
                                if forced_opaque(&form.peek().format) {
                                    return;
                                }

                                form.with_mut(|form| {
                                    form.background = enabled;
                                    form.user_bg_preference = enabled;
                                });
                                keep(&backer, |kept| kept.background = enabled);
                            },
                        }
                        Toggle { value: held.debug, label: "Include Debug",
                            onchange: move |enabled: bool| {
                                form.with_mut(|form| form.debug = enabled);
                                keep(&debugger, |kept| kept.debug = enabled);
                            },
                        }
                    }
                }
                div { class: "rule" }
                div { class: "export-footer",
                    button { class: "{export_class}", disabled: !export_enabled,
                        onclick: move |_| exports.begin(&starter, aimed(), settings),
                        "{export_label}"
                    }
                    div { class: "export-status", "{told}" }
                    div { class: "progress", div { style: "width: {ratio * 100.0}%;" } }
                }
            }
        }
    }
}

impl Exports {
    pub(super) fn show(mut self) {
        self.open.set(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a desktop browser lists what the desktop app lists, a phone what the mobile app lists, and MP4 only where the browser can encode it
    #[test]
    fn formats_follow_the_app_the_layout_copies() {
        let labels = |phone: bool, films: bool| formats(phone, films).iter().map(format_label).collect::<Vec<_>>();

        assert_eq!(labels(false, false), ["GIF", "WebP", "AVIF", "JXL", "PNG", "ZIP"]);
        assert_eq!(labels(false, true), ["GIF", "WebP", "AVIF", "JXL", "PNG", "MP4", "ZIP"]);
        assert_eq!(labels(true, false), ["GIF", "WebP", "ZIP", "PNG", "JXL", "AVIF"]);
        assert_eq!(labels(true, true), ["GIF", "WebP", "ZIP", "PNG", "JXL", "AVIF", "MP4"]);
    }

    #[test]
    fn the_name_hint_and_status_read_as_they_do_on_the_apps() {
        let manual = Form { name_prefix: "044_f.attack".to_owned(), frame_start: 0, frame_end: 39, ..Form::default() };
        let showcase = Form { mode: ExportMode::Showcase, showcase_len: [10, 10, 5, 5], ..manual.clone() };
        let run = Run { id: 1, phase: Phase::Running, rendered: 20, encoded: 0, total: 40 };

        assert_eq!(manual.name_hint(), "044_f.attack.0f~39f");
        assert_eq!(showcase.name_hint(), "044_f.showcase.0f~29f");
        assert_eq!(Form::default().name_hint(), "animation");
        assert_eq!(status(Some(&run), None, None), (0.5, "Rendering | 20f/40f (50%)".to_owned()));
        assert_eq!(status(Some(&Run { rendered: 40, encoded: 10, ..run }), None, None).1, "Encoding | 10f/40f (25%)");
        assert_eq!(status(None, None, None).1, "Ready");
        assert!(!manual.framed() && Form { region: [0.0, 0.0, 12.0, 9.0], ..manual }.framed());
    }

    // a video format has no transparency, so its background cannot be turned off
    #[test]
    fn a_video_format_forces_the_background() {
        assert!(forced_opaque(&ExportFormat::Mp4) && !forced_opaque(&ExportFormat::Gif));
        assert_eq!(percentage("", 80), Some((80, String::new())));
        assert_eq!(percentage("101", 80), None);
        assert!(typable("-12.5", true, true) && !typable("-12.5", false, true) && !typable("1.2.3", true, true));
    }
}
