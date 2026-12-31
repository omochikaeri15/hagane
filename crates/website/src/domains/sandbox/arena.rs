use std::rc::Rc;
use std::sync::Arc;

use dioxus::html::geometry::WheelDelta;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt;
use tracing::{debug, warn};

use foundry::domains::sandbox::keybind::Bind;
use foundry::domains::sandbox::replay::Rack;
use foundry::domains::sandbox::snag::Snag;
use foundry::domains::settings::SavedBcvName;
use foundry::systems::combat::Bodies;

use crate::systems::host::{Action, Bounds, Canvas, Diagnostics, Phase, Touch};
use crate::platform::Platform;
use crate::platform::battle::{BattleCommand, BattleEvent, Filmed, Filming, Pick, Recorded, ShelfCommand, Standing};
use crate::systems::{context, menu, turn};
use crate::widget::{drawer, tip};

use super::state::{self, Device, Volume};

const CANVAS_ID: &str = "battle-canvas";
const TOUCH: &str = "touch";
const SPEED_UP_ITEM: i32 = 0;
const CAT_CPU_ITEM: i32 = 3;
const SNIPER_ITEM: i32 = 5;
const WHEEL_NOTCH_PIXELS: f32 = 100.0;
const WHEEL_NOTCH_LINES: f32 = 3.0;
const PAGE_LINES: f32 = 10.0;
const SPREAD_PER_LINE: f32 = 28.0;
const RESTART_WINDOW_MS: f64 = 400.0;
const NOTICE_MS: u32 = 2000;
const CUT_MS: u32 = 3000;
const ENDED_MS: u32 = 2000;
const SETTLED_MS: u32 = 3000;
const LEAVE_HOLD_MS: u32 = 2000;
const LEAVE_HINT: &str = "Hold to Exit";
const BUNDLE_NAME: &str = "Replay.bcv";
const SAVING_STAGE: &str = "Saving";
const BUNDLE_MIME: &str = "application/octet-stream";
const DONE_LABEL: &str = "Done";
const EXPORTING_STAGE: &str = "Exporting";
const UPLOADING_STAGE: &str = "Uploading";
const RENDERING_STAGE: &str = "Rendering";
const SOUNDING_STAGE: &str = "Adding Sound";
const ABORTING_LABEL: &str = "Aborting...";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Video {
    Idle,
    Running,
    Aborting,
    Done,
    Failed,
    Terminated,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Work {
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Status {
    pub(crate) label: String,
    pub(crate) ratio: f32,
}

impl Status {
    fn at(ratio: f32, label: String) -> Self {
        Self { ratio, label }
    }

    fn progress(stage: &str, ratio: f32) -> Self {
        let ratio = ratio.clamp(0.0, 1.0);

        Self::at(ratio, format!("{stage} | {}%", (ratio * 100.0) as i32))
    }
}
const SPACE: &str = " ";
const SPACE_NAME: &str = "Space";

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Battle {
    pub(crate) standing: Signal<Standing>,
    pub(crate) failure: Signal<Option<String>>,
    pub(crate) snag: Signal<Option<Snag>>,
    pub(crate) refused: Signal<Option<Snag>>,
    pub(crate) warming: Signal<Option<(usize, usize)>>,
    pub(crate) notice: Signal<Option<String>>,
    pub(crate) diagnostics: Signal<Option<Diagnostics>>,
    pub(crate) diagnosing: Signal<bool>,
    pub(crate) latest: Signal<Option<Rc<Recorded>>>,
    pub(crate) picked: Signal<Pick>,
    pub(crate) folder: Signal<Option<String>>,
    pub(crate) shown: Signal<Option<Rc<Recorded>>>,
    pub(crate) rack: Signal<Rc<Rack>>,
    pub(crate) landed: Signal<Option<(u32, String)>>,
    pub(crate) saving: Signal<Work>,
    pub(crate) exporting: Signal<Work>,
    pub(crate) uploading: Signal<Work>,
    pub(crate) video: Signal<Video>,
    pub(crate) job: Signal<Option<Status>>,
    pub(crate) foreign: Signal<Option<String>>,
    pub(crate) cut: Signal<bool>,
    pub(crate) launching: Signal<bool>,
    turning: Signal<Option<bool>>,
    notice_round: Signal<u32>,
    cut_round: Signal<u32>,
    export_round: Signal<u32>,
    export_name: Signal<String>,
    save_round: Signal<u32>,
    shelf_round: Signal<u32>,
    upload_round: Signal<u32>,
    video_round: Signal<u32>,
    job_round: Signal<u32>,
}

fn hold<T: Clone + 'static>(platform: &Platform, mut slot: Signal<T>, mut round: Signal<u32>, shown: T, resting: T, millis: u32) {
    let next = *round.peek() + 1;

    round.set(next);
    slot.set(shown);

    let sleeper = platform.clone();

    spawn(async move {
        sleeper.host().sleep(millis).await;

        if *round.peek() == next {
            slot.set(resting);
        }
    });
}

impl Battle {
    pub(crate) fn launch(self) {
        let mut launching = self.launching;

        launching.set(true);
    }

    fn launched(self) {
        let mut launching = self.launching;

        if *launching.peek() {
            launching.set(false);
        }
    }

    pub(crate) fn notify(self, platform: &Platform, text: String) {
        hold(platform, self.notice, self.notice_round, Some(text), None, NOTICE_MS);
    }

    fn progress(self, stage: &str, ratio: f32) {
        let (mut job, mut round) = (self.job, self.job_round);

        let next = *round.peek() + 1;

        round.set(next);
        job.set(Some(Status::progress(stage, ratio)));
    }

    fn settle(self, platform: &Platform, slot: Signal<Work>, round: Signal<u32>, outcome: Result<(), String>) {
        let (ended, status) = match outcome {
            Ok(()) => (Work::Done, Status::at(1.0, DONE_LABEL.to_owned())),
            Err(reason) => (Work::Failed, Status::at(1.0, format!("Failed | {reason}"))),
        };

        hold(platform, slot, round, ended, Work::Idle, ENDED_MS);
        hold(platform, self.job, self.job_round, Some(status), None, SETTLED_MS);
    }

    pub(crate) fn export(self, platform: &Platform, pick: Pick, name: String) {
        let (mut exporting, mut round, mut named) = (self.exporting, self.export_round, self.export_name);
        let next = *round.peek() + 1;

        round.set(next);
        named.set(name);
        exporting.set(Work::Running);
        self.progress(EXPORTING_STAGE, 0.0);
        platform.host().battle(BattleCommand::Export(pick));
    }

    pub(crate) fn upload(self, platform: &Platform, name: String, folder: String, bytes: Vec<u8>) {
        let (mut uploading, mut round) = (self.uploading, self.upload_round);
        let next = *round.peek() + 1;

        round.set(next);
        uploading.set(Work::Running);
        self.progress(UPLOADING_STAGE, 0.0);
        platform.host().battle(BattleCommand::Upload { name, folder, bytes });
    }

    pub(crate) fn save(self, platform: &Platform, naming: SavedBcvName, folder: String) {
        let (mut saving, mut round) = (self.saving, self.save_round);
        let next = *round.peek() + 1;

        round.set(next);
        saving.set(Work::Running);
        self.progress(SAVING_STAGE, 0.0);
        platform.host().battle(BattleCommand::Shelf(ShelfCommand::Save { naming, folder }));
    }

    pub(crate) fn shelve(self, platform: &Platform, command: ShelfCommand) {
        platform.host().battle(BattleCommand::Shelf(command));
    }

    pub(crate) fn pick(self, platform: &Platform, pick: Pick) {
        let (mut picked, mut shown) = (self.picked, self.shown);

        if *picked.peek() == pick {
            return;
        }

        picked.set(pick);
        shown.set(None);

        if let Pick::Stored(id) = pick {
            platform.host().battle(BattleCommand::Inspect(id));
        }
    }

    pub(crate) fn viewed(self) -> Option<Rc<Recorded>> {
        if (self.folder)().is_some() {
            return None;
        }

        match (self.picked)() {
            Pick::Latest => (self.latest)(),
            Pick::Stored(_) => (self.shown)(),
        }
    }

    fn shelved(self, platform: &Platform, rack: Rack, landed: Option<String>, refused: Option<String>) {
        let (mut held, mut noted, mut round, mut picked, mut shown) = (self.rack, self.landed, self.shelf_round, self.picked, self.shown);

        if *self.saving.peek() == Work::Running {
            self.settle(platform, self.saving, self.save_round, refused.clone().map_or(Ok(()), Err));
        } else if let Some(reason) = &refused {
            debug!("The replay library refused a change: {reason}");
        }

        let current = *picked.peek();

        if let Pick::Stored(id) = current
            && rack.held(id).is_none()
        {
            picked.set(Pick::Latest);
            shown.set(None);
        }

        let next = round.peek().wrapping_add(1);

        round.set(next);
        held.set(Rc::new(rack));
        noted.set(landed.map(|path| (next, path)));
    }

    pub(crate) fn unreadable(self, platform: &Platform, reason: String) {
        warn!("A replay could not be read for uploading: {reason}");
        self.settle(platform, self.uploading, self.upload_round, Err(reason));
    }

    pub(crate) fn delete(self, platform: &Platform) {
        platform.host().battle(BattleCommand::DeleteLatest);
    }

    pub(crate) fn film(self, platform: &Platform, filming: Filming) {
        let (mut video, mut round) = (self.video, self.video_round);
        let next = *round.peek() + 1;

        round.set(next);
        video.set(Video::Running);
        self.progress(RENDERING_STAGE, 0.0);
        platform.host().battle(BattleCommand::ExportVideo(Box::new(filming)));
    }

    pub(crate) fn abort_film(self, platform: &Platform) {
        let (mut video, mut job) = (self.video, self.job);
        let ratio = job.peek().as_ref().map_or(0.0, |status| status.ratio);

        video.set(Video::Aborting);
        job.set(Some(Status::at(ratio, ABORTING_LABEL.to_owned())));
        platform.host().battle(BattleCommand::AbortVideo);
    }

    fn filming(self, stage: &str, ratio: f32) {
        if *self.video.peek() == Video::Running {
            self.progress(stage, ratio);
        }
    }

    fn filmed(self, platform: &Platform, filmed: Filmed) {
        let ended = match filmed {
            Filmed::Done => {
                hold(platform, self.job, self.job_round, Some(Status::at(1.0, DONE_LABEL.to_owned())), None, SETTLED_MS);
                Video::Done
            }
            Filmed::Failed(reason) => {
                hold(platform, self.job, self.job_round, Some(Status::at(1.0, format!("Failed | {reason}"))), None, SETTLED_MS);
                Video::Failed
            }
            Filmed::Aborted => {
                let (mut job, mut round) = (self.job, self.job_round);
                let next = *round.peek() + 1;

                round.set(next);
                job.set(None);
                Video::Terminated
            }
        };

        hold(platform, self.video, self.video_round, ended, Video::Idle, ENDED_MS);
    }
}

pub(crate) fn provide(platform: &Platform) -> Battle {
    let battle = use_context_provider(|| Battle {
        standing: Signal::new(Standing { phase: Phase::Idle, covered: false, surfaced: false, watching: false, purpose: None, snagged: false }),
        failure: Signal::new(None),
        snag: Signal::new(None),
        refused: Signal::new(None),
        warming: Signal::new(None),
        notice: Signal::new(None),
        diagnostics: Signal::new(None),
        diagnosing: Signal::new(false),
        latest: Signal::new(None),
        picked: Signal::new(Pick::Latest),
        folder: Signal::new(None),
        shown: Signal::new(None),
        rack: Signal::new(Rc::new(Rack::default())),
        landed: Signal::new(None),
        saving: Signal::new(Work::Idle),
        exporting: Signal::new(Work::Idle),
        uploading: Signal::new(Work::Idle),
        video: Signal::new(Video::Idle),
        job: Signal::new(None),
        foreign: Signal::new(None),
        cut: Signal::new(false),
        launching: Signal::new(false),
        turning: Signal::new(None),
        notice_round: Signal::new(0),
        cut_round: Signal::new(0),
        export_round: Signal::new(0),
        export_name: Signal::new(String::new()),
        save_round: Signal::new(0),
        shelf_round: Signal::new(0),
        upload_round: Signal::new(0),
        video_round: Signal::new(0),
        job_round: Signal::new(0),
    });
    let sandbox = state::state();
    let turn = turn::turn();
    let platform = platform.clone();

    use_drop(move || {
        turn.hold(None);
    });
    use_hook(move || {
        let (sender, mut events) = unbounded::<BattleEvent>();

        platform.host().battle_watch(Box::new(move |event| {
            if sender.unbounded_send(event).is_err() {
                debug!("A battle event arrived after the sandbox page was gone");
            }
        }));

        spawn(async move {
            let mut battle = battle;

            while let Some(event) = events.next().await {
                match event {
                    BattleEvent::Standing(standing) => {
                        if standing.phase != Phase::Faulted && battle.failure.peek().is_some() {
                            battle.failure.set(None);
                        }

                        if standing.phase == Phase::Idle {
                            battle.warming.set(None);
                            battle.diagnostics.set(None);
                            battle.diagnosing.set(false);
                        }

                        if standing.phase != Phase::Covering {
                            battle.launched();
                        }

                        let entering = battle.standing.peek().phase != standing.phase;

                        match standing.phase {
                            Phase::Loading if entering => {
                                turn.hold(Some(sandbox.peek().battle_orientation));
                            }
                            Phase::Leaving if entering => {
                                if turn.hold(None) {
                                    let (width, height) = turn.extent();

                                    battle.turning.set(Some(width > height));
                                } else {
                                    platform.host().battle(BattleCommand::Turned(false));
                                }
                            }
                            Phase::Idle => {
                                turn.hold(None);
                                battle.turning.set(None);
                            }
                            _ => {}
                        }

                        battle.standing.set(standing);
                    }
                    BattleEvent::Failure(text) => battle.failure.set(Some(text)),
                    BattleEvent::Snag(snag) => {
                        battle.refused.set(None);
                        battle.snag.set(Some(*snag));
                    }
                    BattleEvent::Options(options) => state::apply(&platform, sandbox, |next| {
                        next.music_volume = options.music;
                        next.effects_volume = options.effects;
                        next.two_rows = options.two_rows;
                        next.vibrate = options.vibrate;
                    }),
                    BattleEvent::Diagnostics(probe) => battle.diagnostics.set(Some(probe)),
                    BattleEvent::Latest(found) => battle.latest.set(found.map(|recorded| Rc::new(*recorded))),
                    BattleEvent::Inspected(id, found) => {
                        if *battle.picked.peek() == Pick::Stored(id) {
                            battle.shown.set(found.map(|recorded| Rc::new(*recorded)));
                        }
                    }
                    BattleEvent::Shelf(shelved) => battle.shelved(&platform, shelved.rack, shelved.landed, shelved.refused),
                    BattleEvent::Exporting(share) => battle.progress(EXPORTING_STAGE, share),
                    BattleEvent::Exported(exported) => {
                        let named = battle.export_name.peek().clone();
                        let outcome = exported.map(|bytes| platform.host().download(if named.is_empty() { BUNDLE_NAME } else { &named }, BUNDLE_MIME, Arc::from(bytes)));

                        if let Err(reason) = &outcome {
                            warn!("The latest battle could not be exported: {reason}");
                        }

                        battle.settle(&platform, battle.exporting, battle.export_round, outcome);
                    }
                    BattleEvent::Uploading(share) => battle.progress(UPLOADING_STAGE, share),
                    BattleEvent::Uploaded(uploaded) => battle.settle(&platform, battle.uploading, battle.upload_round, uploaded),
                    BattleEvent::Foreign(version) => {
                        battle.launched();
                        battle.foreign.set(Some(version));
                    }
                    BattleEvent::Rejected(reason) => {
                        battle.launched();
                        battle.refused.set(Some(Snag::unopened(reason)));
                    }
                    BattleEvent::Cut => hold(&platform, battle.cut, battle.cut_round, true, false, CUT_MS),
                    BattleEvent::Warming { done, total } => battle.warming.set((done < total).then_some((done, total))),
                    BattleEvent::Rendering(share) => battle.filming(RENDERING_STAGE, share),
                    BattleEvent::Sounding(share) => battle.filming(SOUNDING_STAGE, share),
                    BattleEvent::Filmed(filmed) => battle.filmed(&platform, filmed),
                    BattleEvent::Frame(_) | BattleEvent::Sheets(..) | BattleEvent::Audio(_) | BattleEvent::Rolled(_) => {}
                }
            }
        });
    });

    battle
}

pub(crate) fn battle() -> Battle {
    use_context::<Battle>()
}

fn key_name(key: &Key) -> Option<String> {
    match key {
        Key::Character(typed) if typed == SPACE => Some(SPACE_NAME.to_owned()),
        Key::Character(typed) => Some(typed.to_lowercase()),
        Key::Unidentified => None,
        named => Some(format!("{named:?}")),
    }
}

#[component]
pub(crate) fn Arena() -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let tables = context::shared();
    let sandbox = state::state();
    let battle = battle();
    let mut size = use_signal(|| (0f32, 0f32));
    let mut fingers: Signal<[Option<i32>; 2]> = use_signal(|| [None, None]);
    let mut pressing: Signal<Vec<Action>> = use_signal(Vec::new);
    let mut leaving: Signal<Option<(i32, u32)>> = use_signal(|| None);
    let mut leave_round = use_signal(|| 0u32);
    let mut tapped: Signal<Option<f64>> = use_signal(|| None);
    let drawers = drawer::drawers();
    let turn = turn::turn();
    let mut turning = battle.turning;
    let detacher = platform.clone();

    use_drop(move || detacher.host().battle_canvas(""));

    let display = platform.clone();

    use_effect(move || {
        let held = sandbox.read();

        display.host().battle_display(held.render_scale(), held.padded());
    });

    let devicer = platform.clone();

    use_effect(move || {
        let held = sandbox.read();

        devicer.host().battle(BattleCommand::Phone(held.device == Device::Phone));
        devicer.host().battle(BattleCommand::Volumes(Volume::nearest(held.music_volume).percent(), Volume::nearest(held.effects_volume).percent()));
        devicer.host().battle(BattleCommand::Lag(held.lag));
    });

    let standing = (battle.standing)();
    let idle = standing.phase == Phase::Idle;
    let mut layer: Signal<Option<MountedEvent>> = use_signal(|| None);
    let tips = tip::tips();
    let unmenu = menu::dismissal();

    use_effect(move || {
        let phase = (battle.standing)().phase;

        if phase != Phase::Covering {
            return;
        }

        tips.dismiss();
        unmenu.call(());

        if let Some(mounted) = layer.peek().clone() {
            spawn(async move {
                let _ = mounted.set_focus(true).await;
            });
        }
    });

    use_effect(move || {
        let (mut fingers, mut leaving) = (fingers, leaving);

        if (battle.standing)().phase != Phase::Idle {
            return;
        }

        if fingers.peek().iter().any(Option::is_some) {
            fingers.set([None, None]);
        }

        if leaving.peek().is_some() {
            leaving.set(None);
        }
    });

    let live = standing.phase == Phase::Running && !standing.covered;
    let watching = standing.watching && standing.phase == Phase::Running;
    let held = sandbox.read();
    let canvas = Canvas { surfaced: standing.surfaced, scale: held.render_scale(), padded: held.padded() };

    drop(held);

    let (width, height) = size();
    let bounds = Bounds { width, height };
    let ratio = platform.host().pixel_ratio();
    let locate = move |x: f64, y: f64| -> Option<(i32, i32)> {
        let (x, y) = canvas.unpad(x as f32, y as f32, bounds);

        ((0.0..=bounds.width).contains(&x) && (0.0..=bounds.height).contains(&y)).then(|| ((x * ratio).round() as i32, (y * ratio).round() as i32))
    };
    let clamp = move |x: f64, y: f64| -> (i32, i32) {
        let (x, y) = canvas.unpad(x as f32, y as f32, bounds);

        ((x.clamp(0.0, bounds.width) * ratio).round() as i32, (y.clamp(0.0, bounds.height) * ratio).round() as i32)
    };
    let mut stay = move |pointer: i32| {
        if leaving.peek().is_some_and(|(held, _)| held == pointer) {
            leaving.set(None);
        }
    };
    let mut lift = move |pointer: i32| -> Option<Touch> {
        stay(pointer);

        let mut held = fingers.write();
        let slot = held.iter().position(|finger| *finger == Some(pointer))?;

        held[slot] = None;

        Some(if slot == 0 { Touch::Released } else { Touch::SecondReleased })
    };
    let toucher = platform.clone();
    let touch = move |touch: Touch| toucher.host().battle(BattleCommand::Touches(vec![touch]));
    let touch_down = touch.clone();
    let touch_move = touch.clone();
    let touch_up = touch.clone();
    let touch_cancel = touch.clone();
    let touch_lost = touch.clone();
    let capturer = platform.clone();
    let leaver = platform.clone();
    let keyer = platform.clone();
    let mut key = move |key: &Key, pressed_now: bool, repeat: bool| {
        let Some(name) = key_name(key) else {
            return;
        };
        let Some(bind) = settings.read().sandbox.keys.bound(&name) else {
            return;
        };
        let action = match bind {
            Bind::Slot(slot) => Action::Slot(i32::from(slot)),
            Bind::SpeedUp => Action::Item(SPEED_UP_ITEM),
            Bind::CatCpu => Action::Item(CAT_CPU_ITEM),
            Bind::Sniper => Action::Item(SNIPER_ITEM),
            Bind::Worker => Action::Worker,
            Bind::Cannon => Action::Cannon,
            Bind::ZoomOut => Action::ZoomOut,
            Bind::ZoomIn => Action::ZoomIn,
            Bind::Left => Action::PanLeft,
            Bind::Right => Action::PanRight,
            Bind::Pause => Action::Pause,
            Bind::Diagnostics => {
                if pressed_now && !repeat {
                    let on = !*battle.diagnosing.peek();
                    let mut battle = battle;

                    battle.diagnosing.set(on);
                    keyer.host().battle(BattleCommand::Diagnose(on));
                }

                return;
            }
            Bind::Quality => {
                if pressed_now && !repeat {
                    state::apply(&keyer, sandbox, |next| next.cycle_quality());
                    battle.notify(&keyer, format!("Image Quality {}%", sandbox.peek().quality()));
                }

                return;
            }
            Bind::Collision => {
                if pressed_now && !repeat {
                    let watching = battle.standing.peek().watching;

                    state::apply(&keyer, sandbox, |next| {
                        if watching {
                            next.replay_collision = !next.replay_collision;
                        } else {
                            next.show_collision = !next.show_collision;
                        }
                    });

                    let shown = if watching { sandbox.peek().replay_collision } else { sandbox.peek().show_collision };

                    keyer.host().battle(BattleCommand::Collision(shown.then(|| settings.peek().animation.combat_look(tables.peek().as_ref().map_or_else(Bodies::default, |globals| globals.0.bodies())))));
                    battle.notify(&keyer, if shown { "Collision On".to_owned() } else { "Collision Off".to_owned() });
                }

                return;
            }
            Bind::Restart => {
                if pressed_now && !repeat {
                    let now = keyer.host().now();
                    let doubled = tapped.take().is_some_and(|at| now - at <= RESTART_WINDOW_MS);

                    if doubled {
                        keyer.host().battle(BattleCommand::Restart);
                    } else {
                        tapped.set(Some(now));
                    }
                }

                return;
            }
        };

        if pressed_now && repeat {
            return;
        }

        let mut held = pressing.write();

        if !pressed_now {
            held.retain(|kept| *kept != action);
        } else if !held.contains(&action) {
            held.push(action);
        }

        drop(held);
        keyer.host().battle(BattleCommand::Key(action, pressed_now));
    };
    let mut key_down = key.clone();
    let unfocuser = platform.clone();
    let attacher = platform.clone();
    let sizer = platform.clone();

    rsx! {
        div {
            class: match (idle, standing.surfaced) {
                (true, _) => "battle-layer idle",
                (false, true) => "battle-layer surfaced",
                (false, false) => "battle-layer",
            },
            tabindex: "0",
            onpointerdown: move |event| drawers.claim(event.data().pointer_id()),
            onmounted: move |event| {
                let platform = sizer.clone();

                layer.set(Some(event.clone()));

                spawn(async move {
                    if let Ok(rect) = event.data().get_client_rect().await {
                        let area = turn.area(rect.origin.x, rect.origin.y, rect.size.width, rect.size.height);

                        let ratio = platform.host().pixel_ratio();

                        size.set((area.width as f32, area.height as f32));
                        platform.host().battle(BattleCommand::Resize((area.width as f32 * ratio).round(), (area.height as f32 * ratio).round()));
                    }
                });
            },
            onresize: move |event| {
                if let Ok(box_size) = event.data().get_content_box_size() {
                    let ratio = platform.host().pixel_ratio();

                    size.set((box_size.width as f32, box_size.height as f32));
                    platform.host().battle(BattleCommand::Resize((box_size.width as f32 * ratio).round(), (box_size.height as f32 * ratio).round()));

                    if *turning.peek() == Some(box_size.width > box_size.height) {
                        turning.set(None);
                        platform.host().battle(BattleCommand::Turned(true));
                    }
                }
            },
            onkeydown: move |event| {
                event.prevent_default();
                key_down(&event.data().key(), true, event.data().is_auto_repeating());
            },
            onkeyup: move |event| {
                event.prevent_default();
                key(&event.data().key(), false, false);
            },
            onfocusout: move |_| {
                let held: Vec<Action> = pressing.write().drain(..).collect();

                for action in held {
                    unfocuser.host().battle(BattleCommand::Key(action, false));
                }

                let pointers: Vec<i32> = fingers.peek().iter().flatten().copied().collect();
                let lifted: Vec<Touch> = pointers.into_iter().filter_map(lift).collect();

                if !lifted.is_empty() {
                    unfocuser.host().battle(BattleCommand::Touches(lifted));
                }
            },
            canvas {
                id: CANVAS_ID,
                class: "battle-canvas",
                onmounted: move |_| attacher.host().battle_canvas(CANVAS_ID),
                oncontextmenu: move |event| event.prevent_default(),
                onpointerdown: move |event| {
                    let data = event.data();

                    if !live || data.trigger_button() != Some(MouseButton::Primary) {
                        return;
                    }

                    if watching && data.pointer_type() == TOUCH && leaving.peek().is_none() {
                        let pointer = data.pointer_id();
                        let round = *leave_round.peek() + 1;
                        let leaver = leaver.clone();

                        leave_round.set(round);
                        leaving.set(Some((pointer, round)));
                        battle.notify(&leaver, LEAVE_HINT.to_owned());

                        spawn(async move {
                            leaver.host().sleep(LEAVE_HOLD_MS).await;

                            if *leaving.peek() == Some((pointer, round)) {
                                leaving.set(None);
                                leaver.host().battle(BattleCommand::Stop);
                            }
                        });
                    }

                    let pointer = data.pointer_id();
                    let slot = match *fingers.peek() {
                        [None, _] => 0,
                        [Some(_), None] if data.pointer_type() == TOUCH => 1,
                        _ => return,
                    };
                    let point = data.element_coordinates();
                    let Some((x, y)) = locate(point.x, point.y) else {
                        return;
                    };

                    fingers.write()[slot] = Some(pointer);
                    capturer.host().capture_pointer(CANVAS_ID, pointer);
                    touch_down(if slot == 0 { Touch::Pressed { x, y } } else { Touch::SecondPressed { x, y } });
                },
                onpointermove: move |event| {
                    let data = event.data();
                    let point = data.element_coordinates();
                    let pointer = data.pointer_id();
                    let held = *fingers.peek();

                    if held[0] == Some(pointer) {
                        let (x, y) = clamp(point.x, point.y);

                        touch_move(Touch::Moved { x, y });
                    } else if held[1] == Some(pointer) {
                        let (x, y) = clamp(point.x, point.y);

                        touch_move(Touch::SecondMoved { x, y });
                    } else if held[0].is_none()
                        && data.pointer_type() != TOUCH
                        && live
                        && let Some((x, y)) = locate(point.x, point.y)
                    {
                        touch_move(Touch::Moved { x, y });
                    }
                },
                onpointerup: move |event| {
                    if let Some(lifted) = lift(event.data().pointer_id()) {
                        touch_up(lifted);
                    }
                },
                onpointercancel: move |event| {
                    if let Some(lifted) = lift(event.data().pointer_id()) {
                        touch_cancel(lifted);
                    }
                },
                onlostpointercapture: move |event| {
                    if let Some(lifted) = lift(event.data().pointer_id()) {
                        touch_lost(lifted);
                    }
                },
                onwheel: move |event| {
                    event.prevent_default();

                    if !live {
                        return;
                    }

                    let lines = match event.data().delta() {
                        WheelDelta::Pixels(vector) => -(vector.y as f32) / WHEEL_NOTCH_PIXELS,
                        WheelDelta::Lines(vector) => -(vector.y as f32) / WHEEL_NOTCH_LINES,
                        WheelDelta::Pages(vector) => -(vector.y as f32) * PAGE_LINES,
                    };

                    touch(Touch::Pinched { spread: (lines * SPREAD_PER_LINE) as i32 });
                },
            }
        }
    }
}
