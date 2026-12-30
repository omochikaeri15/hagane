use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use image::ImageFormat;
use js_sys::{Array, ArrayBuffer, Promise, Uint8Array};
use tracing::{error, warn};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{DedicatedWorkerGlobalScope, MessageEvent};

use codex::graphics::rig::{Animation, Rig};
use foundry::common::job::ProgressCounter;
use foundry::domains::cat::animation as cat_animation;
use foundry::domains::enemy::animation as enemy_animation;
use foundry::systems::animation::export::shoot::{Marks, Shoot, Showcase};
use foundry::systems::animation::export::{BoundsOutcome, EncoderMessage, EncoderStatus, ExportFormat, ExportMode, Feed, FrameTiming, ShowcaseLengths, encoding, find_bounds, process};
use foundry::systems::animation::{Loop, MotionSet, Role};
use foundry::{Lazy, Loader, Vault};

use crate::domains::studio::zipped;
use crate::film::{self, Clip};
use crate::platform::Bytes;
use crate::platform::export::{Event, Job, Reel, Subject, Take};

pub(crate) const NAME: &str = "export";
pub(crate) const GAME: &str = "game";
pub(crate) const BOOT: &str = include_str!("exporter/boot.js");
const UNREADABLE: &str = "The export could not be read by the worker";
const NO_RIG: &str = "The unit's sprite could not be loaded";
const NO_LOOP: &str = "No loop found within limits";
const NO_ANIMATION: &str = "This animation could not be loaded";
const UNENCODED: &str = "The frames could not be encoded";
const SEARCH_STEP: usize = 5;
const BREATH_EVERY: i32 = 4;

type Listener = Closure<dyn FnMut(MessageEvent)>;

thread_local! {
    static SCOPE: RefCell<Option<DedicatedWorkerGlobalScope>> = const { RefCell::new(None) };
    static ONMESSAGE: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

struct Pack(HashMap<Box<str>, Bytes>);

impl Loader for Pack {
    fn load(&self, name: &str) -> Option<Arc<[u8]>> {
        self.0.get(name).cloned()
    }
}

struct Stage {
    vault: Vault,
    set: MotionSet,
    rig: Rig,
    animation: Option<Animation>,
    looping: Loop,
    offset: Option<usize>,
    chosen: Option<usize>,
}

impl Stage {
    fn build(reel: &Reel) -> Result<Self, String> {
        let vault = Vault::with_priority(&reel.priority);
        let names: Vec<Box<str>> = reel.files.iter().map(|(name, _)| name.clone()).collect();

        vault.vfs.create(Lazy { key: GAME, names, withheld: Vec::new() }).map_err(|err| err.to_string())?;
        vault.vfs.install(Arc::new(Pack(reel.files.iter().cloned().collect())) as Arc<dyn Loader>);

        let set = match &reel.subject {
            Subject::Cat(cat, form) => cat_animation::motions(cat, *form as usize, &vault.vfs),
            Subject::Enemy(enemy) => enemy_animation::motions(enemy, &vault.vfs),
        };
        let chosen = reel.motion.map(|at| at as usize);
        let motion = chosen.and_then(|at| set.motions.get(at));
        let rigging = motion.or_else(|| set.motions.first()).map(|motion| &motion.rig).ok_or_else(|| NO_RIG.to_owned())?;
        let read = |source: &foundry::Source| vault.vfs.read(&source.path).map_err(|err| format!("{NO_RIG}: {err}"));
        let rig = Rig::parse(read(&rigging.png)?, read(&rigging.cut)?, read(&rigging.model)?).map_err(|err| format!("{NO_RIG}: {err}"))?;
        let animation = motion.and_then(|motion| motion.file.as_ref()).and_then(|source| vault.vfs.read(&source.path).ok()).and_then(|bytes| Animation::parse(&bytes).ok());
        let looping = motion.map_or(Loop::Frames, |motion| motion.looping);

        Ok(Self { vault, set, rig, animation, looping, offset: reel.offset.map(|row| row as usize), chosen })
    }

    fn role(&self, role: Role) -> Option<(Animation, Loop)> {
        let motion = self.set.motions.iter().find(|motion| motion.role == Some(role))?;
        let bytes = self.vault.vfs.read(&motion.file.as_ref()?.path).ok()?;

        Animation::parse(&bytes).ok().map(|anim| (anim, motion.looping))
    }

    fn showcase(&self) -> Showcase {
        Showcase { walk: self.role(Role::Walk), idle: self.role(Role::Idle), attack: self.role(Role::Attack), kb: self.role(Role::Knockback) }
    }
}

fn post(event: &Event, attachment: Option<&ArrayBuffer>) {
    let Ok(bytes) = postcard::to_stdvec(event) else {
        error!("An export event could not be encoded");

        return;
    };
    let buffer = Uint8Array::from(&bytes[..]).buffer();
    let (message, moved): (wasm_bindgen::JsValue, Array) = match attachment {
        Some(attachment) => (Array::of2(&buffer, attachment).into(), Array::of2(&buffer, attachment)),
        None => (buffer.clone().into(), Array::of1(&buffer)),
    };

    SCOPE.with(|slot| {
        if let Some(scope) = slot.borrow().as_ref()
            && let Err(err) = scope.post_message_with_transfer(&message, &moved)
        {
            error!("An export event could not be posted: {:?}", err);
        }
    });
}

fn deliver(name: String, mime: &str, bytes: &[u8]) {
    let payload = Uint8Array::from(bytes).buffer();

    post(&Event::Done { name, mime: mime.to_owned(), bytes: Bytes::from(Vec::new()) }, Some(&payload));
}

async fn pause(millis: i32) {
    let Some(scope) = SCOPE.with(|slot| slot.borrow().clone()) else {
        return;
    };
    let promise = Promise::new(&mut |resolve, _| {
        if let Err(err) = scope.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, millis) {
            warn!("The export worker could not wait: {:?}", err);
        }
    });
    let _ = JsFuture::from(promise).await;
}

pub(crate) fn run(scope: DedicatedWorkerGlobalScope) {
    console_error_panic_hook::set_once();

    let listener = Listener::new(received);

    scope.set_onmessage(Some(listener.as_ref().unchecked_ref()));
    ONMESSAGE.with(|slot| *slot.borrow_mut() = Some(listener));
    SCOPE.with(|slot| *slot.borrow_mut() = Some(scope));
    post(&Event::Ready, None);
}

fn received(event: MessageEvent) {
    let job = event.data().dyn_into::<ArrayBuffer>().ok().and_then(|buffer| postcard::from_bytes::<Job>(&Uint8Array::new(&buffer).to_vec()).ok());

    match job {
        Some(job) => spawn_local(async move {
            if let Err(reason) = perform(job).await {
                error!("An export job failed: {reason}");
                post(&Event::Failed(reason), None);
            }
        }),
        None => post(&Event::Failed(UNREADABLE.to_owned()), None),
    }
}

async fn perform(job: Job) -> Result<(), String> {
    match job {
        Job::Export(take) => export(*take).await,
        Job::Loop { reel, tolerance, least, most } => {
            let stage = Stage::build(&reel)?;
            let animation = stage.animation.as_ref().ok_or_else(|| NO_ANIMATION.to_owned())?;
            let cycle = stage.rig.calculate_cycle(animation, tolerance, Some(least), most, |frame| {
                if frame.is_multiple_of(SEARCH_STEP) {
                    post(&Event::Searching(frame as u32), None);
                }

                true
            });

            post(&cycle.map_or_else(|| Event::Lost(NO_LOOP.to_owned()), |cycle| Event::Looped(cycle.start, cycle.end - 1)), None);

            Ok(())
        }
        Job::Bounds { reel, cull, lengths, range } => {
            let stage = Stage::build(&reel)?;
            let staged: Vec<(Animation, Loop, i32, i32)> = lengths.map_or_else(Vec::new, |lengths| {
                [(Role::Walk, lengths.walk), (Role::Idle, lengths.idle), (Role::Attack, lengths.attack), (Role::Knockback, lengths.kb)]
                    .into_iter()
                    .filter(|(_, length)| *length > 0)
                    .filter_map(|(role, length)| {
                        let (anim, looping) = stage.role(role)?;
                        let first = looping.first(&anim);

                        Some((anim, looping, first, first + length - 1))
                    })
                    .collect()
            });
            let motions: Vec<(&Animation, Loop, i32, i32)> = match lengths {
                Some(_) => staged.iter().map(|(anim, looping, from, to)| (anim, *looping, *from, *to)).collect(),
                None => stage.animation.iter().map(|anim| (anim, stage.looping, range.0, range.1)).collect(),
            };
            let outcome = find_bounds::search(&stage.rig, &motions, cull, stage.offset, &ProgressCounter::default(), &AtomicBool::new(false));

            post(
                &Event::Bounded(match outcome {
                    BoundsOutcome::Found(bounds) => Some([bounds.min_x, bounds.min_y, bounds.width(), bounds.height()]),
                    BoundsOutcome::Empty | BoundsOutcome::Aborted => None,
                }),
                None,
            );

            Ok(())
        }
    }
}

fn mime(format: &ExportFormat) -> &'static str {
    match format {
        ExportFormat::Gif => "image/gif",
        ExportFormat::WebP => "image/webp",
        ExportFormat::Avif => "image/avif",
        ExportFormat::Jxl => "image/jxl",
        ExportFormat::Png => "image/png",
        ExportFormat::Mp4 => film::MIME,
        ExportFormat::Mkv => "video/x-matroska",
        ExportFormat::Webm => "video/webm",
        ExportFormat::Zip => "application/zip",
    }
}

async fn export(take: Take) -> Result<(), String> {
    let stage = Stage::build(&take.reel)?;
    let Take { request, region, zoom, marks, .. } = take;
    let video = request.format == ExportFormat::Mp4;
    let (width, height) = match video {
        true => ((request.width.max(2)) & !1, (request.height.max(2)) & !1),
        false => (request.width.max(1), request.height.max(1)),
    };
    let request = foundry::systems::animation::export::ExportRequest { width, height, ..request };
    let config = process::build_config(&request);
    let timing = FrameTiming { frame_start: config.start_frame, frame_end: config.end_frame, ..request.timing.clone() };
    let showcase = (timing.mode == ExportMode::Showcase).then(|| stage.showcase());
    let combat = stage.chosen.and_then(|at| stage.set.motions.get(at)).and_then(|motion| motion.combat.clone());
    let shoot = Shoot {
        rig: &stage.rig,
        animation: stage.animation.as_ref(),
        looping: stage.looping,
        showcase: showcase.as_ref(),
        offset: stage.offset,
        timing: &timing,
        lengths: ShowcaseLengths { ..request.showcase },
        region,
        zoom,
        width,
        height,
        background: request.background || video,
        marks: marks.as_ref().map(|show| Marks { show, targets: take.reel.targets, combat: combat.as_ref() }),
    };
    let total = shoot.length();
    let reach = shoot.reach();
    let delay = 1000 / request.fps.max(1);
    let name = config.output_path.file_name().map_or_else(|| config.base_name.clone(), |name| name.to_string_lossy().into_owned());
    let bytes = match request.format {
        ExportFormat::Mp4 => {
            let mut clip = Clip::open(width, height, request.quality_percent, request.compression_percent).await?;
            let row = width as usize * 4;

            for progress in 0..total {
                let upright: Vec<u8> = shoot.frame(progress, reach).chunks_exact(row).rev().flatten().copied().collect();

                clip.add(&upright)?;
                post(&Event::Rendered(progress as u32 + 1), None);

                while clip.crowded() {
                    pause(1).await;
                }

                if progress % BREATH_EVERY == 0 {
                    pause(0).await;
                }
            }

            let bytes = clip.finish().await?;

            post(&Event::Encoded(total as u32), None);
            bytes
        }
        ExportFormat::Zip => {
            let step = if config.start_frame <= config.end_frame { 1 } else { -1 };
            let mut files: Vec<(Box<str>, Vec<u8>)> = Vec::with_capacity(total as usize);

            for progress in 0..total {
                let image = encoding::prepare_image(shoot.frame(progress, reach), width, height, shoot.background);
                let mut held = Cursor::new(Vec::new());

                image.write_to(&mut held, ImageFormat::Png).map_err(|err| format!("{UNENCODED}: {err}"))?;
                files.push((format!("{}.{}f.png", config.base_name, config.start_frame + progress * step).into_boxed_str(), held.into_inner()));
                post(&Event::Rendered(progress as u32 + 1), None);
                post(&Event::Encoded(progress as u32 + 1), None);
            }

            zipped(&files)
        }
        _ => {
            let mut progress = 0;
            let feed = Feed::Pull(Box::new(|| {
                if progress >= total {
                    return None;
                }

                let pixels = shoot.frame(progress, reach);

                progress += 1;
                post(&Event::Rendered(progress as u32), None);

                Some(EncoderMessage::Frame(pixels, width, height, delay))
            }));
            let emit = |status: EncoderStatus| {
                if let EncoderStatus::Progress(done) = status {
                    post(&Event::Encoded(done), None);
                }
            };

            encoding::encode(&config, feed, &emit, &AtomicBool::new(false)).ok_or_else(|| UNENCODED.to_owned())?
        }
    };

    deliver(name, mime(&request.format), &bytes);

    Ok(())
}
