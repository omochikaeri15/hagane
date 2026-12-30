use std::cell::RefCell;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use emulator::runtime::BattleOptions;
use foundry::Vfs;
use foundry::common::job::JobOutcome;
use foundry::domains::sandbox::purpose::Reason;
use foundry::domains::sandbox::replay as tape;
use foundry::domains::sandbox::snag::{Kind, Snag};
use foundry::domains::settings::{ReplaySource, SavedBcvName};
use tracing::{error, info, trace, warn};

use crate::app::timing::{self, Span};

use super::diagnostics::Diagnostics;
use super::driver::{Driver, Label};
use super::assets::{DiskAssets, FileIndex, SheetCache};
use super::input::TouchQueue;
use super::keys::Action;
use super::sink::Frame;
use super::soundtrack::GAME_FPS;

const BLACK_FROM: i32 = 0xb;
pub(super) const CLOSED_FRAME: i32 = 0xc;
const LAST_FRAME: i32 = 0x18;
const SAVE_PATIENCE: Duration = Duration::from_secs(5);
const FRAME_TIME: Duration = STEP_TIME;
pub(crate) const STEP_TIME: Duration = Duration::from_nanos(1_000_000_000 / GAME_FPS as u64);
const HALF_STEP: Duration = Duration::from_nanos(500_000_000 / GAME_FPS as u64);
const MOST_STEPS: u32 = 4;
const PRESENT_PATIENCE: Duration = Duration::from_secs(2);
const LATE_TICK: Duration = Duration::from_millis(250);
const SLOW_STEP: Duration = Duration::from_millis(100);

pub(super) struct Opened {
    pub(super) save: tape::Save,
    pub(super) frames: Vec<Vec<tape::Cue>>,
    pub(super) faults: Vec<tape::Forgiven>,
    pub(super) index: FileIndex,
}

pub(super) fn open(reel: &Reel) -> Result<Opened, String> {
    match reel {
        Reel::Latest => {
            let dir = tape::latest().ok_or("there is no state folder holding the latest battle")?;

            Ok(Opened {
                save: tape::read_save(&dir)?,
                frames: tape::read_input(&dir)?,
                faults: tape::read_faults(&dir),
                index: tape::index(&dir).map_err(|error| format!("the replay's asset list could not be read: {error}"))?,
            })
        }
        Reel::Bundle(bundle) => {
            let opened = tape::Bundle::open(bundle)?;

            Ok(Opened { save: opened.save()?, frames: opened.input()?, faults: opened.faults(), index: opened.index() })
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lag {
    CatchUp,
    #[default]
    Slowdown,
}

impl Lag {
    pub(crate) const ALL: [Self; 2] = [Self::CatchUp, Self::Slowdown];

    fn most_steps(self) -> u32 {
        match self {
            Self::CatchUp => MOST_STEPS,
            Self::Slowdown => 1,
        }
    }
}

impl fmt::Display for Lag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::CatchUp => "Catch-up",
            Self::Slowdown => "Slowdown",
        })
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Reel {
    Latest,
    Bundle(PathBuf),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Guard {
    Unmodded,
    Mod(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Idle,
    Covering,
    Loading,
    Waiting,
    Running,
    Faulted,
    Closing,
    Saving,
    Leaving,
}

struct Saver {
    done: Arc<AtomicBool>,
    began: Instant,
}

impl Saver {
    fn busy(&self) -> bool {
        !self.done.load(Ordering::Acquire)
    }
}

pub struct Session {
    driver: Driver,
    frame: Rc<RefCell<Frame>>,
    phase: Phase,
    sweep: i32,
    started: Instant,
    entered: bool,
    frozen: usize,
    discard: bool,
    due: Option<Instant>,
    lag: Lag,
    failure: Option<String>,
    stale: bool,
    again: bool,
    reel: Option<(Reel, ReplaySource)>,
    recording: bool,
    auto_save: Option<SavedBcvName>,
    saver: Option<Saver>,
    cut: bool,
    ticked: Instant,
    guard: Option<Guard>,
    purpose: Option<Reason>,
    snag: Option<Snag>,
    vetting: bool,
    live: bool,
    resuming: bool,
}

impl Session {
    pub fn new() -> Self {
        let driver = Driver::new();
        let frame = Rc::clone(driver.frame());

        Self {
            driver,
            frame,
            phase: Phase::Idle,
            sweep: 0,
            stale: false,
            again: false,
            started: Instant::now(),
            entered: false,
            frozen: 0,
            discard: false,
            due: None,
            lag: Lag::default(),
            failure: None,
            reel: None,
            recording: true,
            auto_save: None,
            saver: None,
            cut: false,
            ticked: Instant::now(),
            guard: None,
            purpose: None,
            snag: None,
            vetting: false,
            live: false,
            resuming: false,
        }
    }

    pub fn set_lag(&mut self, lag: Lag) {
        self.lag = lag;
    }

    pub fn set_auto_save(&mut self, naming: Option<SavedBcvName>) {
        self.auto_save = naming;
    }

    fn start_saving(&mut self) -> bool {
        let Some(naming) = self.auto_save else {
            return false;
        };

        if !self.driver.finish_recording() {
            return false;
        }

        let Some(latest) = tape::latest() else {
            return false;
        };
        let out = tape::saved_bundle(&tape::library(), naming, &latest);
        let done = Arc::new(AtomicBool::new(false));
        let landed = Arc::clone(&done);
        let spawned = thread::Builder::new().name("replay_auto_save".to_owned()).spawn(move || {
            if matches!(tape::pack(&latest, &out, |_| {}, &AtomicBool::new(false)), JobOutcome::Completed) {
                info!("The battle was saved to {}", out.display());
            }

            landed.store(true, Ordering::Release);
        });

        match spawned {
            Ok(_) => {
                self.saver = Some(Saver { done, began: Instant::now() });

                true
            }
            Err(err) => {
                error!("The auto-save thread could not be started: {err}");

                false
            }
        }
    }

    pub fn set_recording(&mut self, recording: bool) {
        self.recording = recording;
    }

    pub fn frame(&self) -> &Rc<RefCell<Frame>> {
        &self.frame
    }

    pub fn sheets(&self) -> &Rc<RefCell<SheetCache>> {
        self.driver.sheets()
    }

    pub fn touches(&self) -> &TouchQueue {
        self.driver.touches()
    }

    pub fn surfaced(&self) -> bool {
        matches!(self.phase, Phase::Loading | Phase::Waiting | Phase::Running | Phase::Faulted | Phase::Closing | Phase::Saving)
    }

    pub fn covered(&self) -> bool {
        match self.phase {
            Phase::Idle | Phase::Faulted => false,
            Phase::Running => self.driver.fading(),
            Phase::Waiting | Phase::Closing | Phase::Saving => true,
            Phase::Covering | Phase::Loading | Phase::Leaving => {
                (BLACK_FROM..=CLOSED_FRAME).contains(&self.sweep)
            }
        }
    }

    pub fn running(&self) -> bool {
        self.phase != Phase::Idle
    }

    fn in_transition(&self) -> bool {
        matches!(
            self.phase,
            Phase::Covering | Phase::Loading | Phase::Waiting | Phase::Closing | Phase::Saving | Phase::Leaving
        )
    }

    pub fn watching(&self) -> bool {
        self.driver.watching()
    }

    pub fn aspect(&self) -> Option<f32> {
        self.driver.watching().then(|| self.driver.frame_aspect()).filter(|aspect| *aspect > 0.0)
    }

    pub fn watch(&mut self, reel: Reel, source: ReplaySource) {
        if self.in_transition() {
            return;
        }

        self.begin();
        self.reel = Some((reel, source));
        self.guard = None;
    }

    pub fn guard(&mut self, guard: Option<Guard>) {
        self.guard = guard;
    }

    pub fn purpose(&self) -> Option<Reason> {
        self.purpose
    }

    pub fn snag(&self) -> Option<&Snag> {
        self.snag.as_ref()
    }

    pub fn proceed(&mut self) {
        if self.phase != Phase::Waiting {
            return;
        }

        if self.snag.as_ref().is_some_and(Snag::fatal) {
            return;
        }

        if let Some(snag) = self.snag.take() {
            self.driver.overlook(snag.error);
            self.resuming = true;
        }

        self.purpose = None;
        self.phase = Phase::Loading;
    }

    pub fn abandon(&mut self) {
        if self.phase != Phase::Waiting {
            return;
        }

        self.dismiss();
        self.phase = Phase::Leaving;
        self.sweep = CLOSED_FRAME;
        self.started = Instant::now();
    }

    pub fn halt(&mut self) {
        if self.phase != Phase::Waiting {
            return;
        }

        self.dismiss();
        self.rest();
    }

    fn dismiss(&mut self) {
        if self.snag.take().is_some() {
            self.wrap_up();
            self.driver.end_playback();
        }

        self.purpose = None;
        self.discard = true;
    }

    pub fn begin(&mut self) {
        if self.in_transition() {
            return;
        }

        self.reel = None;

        self.phase = Phase::Covering;
        self.sweep = 0;
        self.started = Instant::now();
        self.ticked = Instant::now();
        self.entered = false;
        self.failure = None;
        self.snag = None;
        self.vetting = false;
        self.live = false;
        self.resuming = false;
        self.driver.strict();
    }

    pub fn unwatch(&mut self) {
        self.driver.unwatch();
    }

    pub fn forget_assets(&mut self) {
        if self.phase == Phase::Idle {
            self.driver.forget_assets();
        } else {
            self.stale = true;
        }
    }

    pub fn equip(&mut self, setup: emulator::runtime::Setup) {
        self.driver.set_setup(setup);
    }

    pub fn label(&mut self, label: Label) {
        self.driver.label(label);
    }

    pub fn keepsakes(&mut self, files: Vec<(Box<str>, PathBuf)>) {
        self.driver.add_keepsakes(files);
    }

    pub fn set_collision(&mut self, look: Option<foundry::domains::settings::CombatLook>) {
        self.driver.set_collision(look);
    }

    pub fn configure(&mut self, options: BattleOptions) {
        self.driver.set_options(options);
    }

    pub fn take_options(&mut self) -> Option<BattleOptions> {
        self.driver.take_options()
    }

    pub fn set_phone(&mut self, phone: bool) {
        self.driver.set_phone(phone);
    }

    pub fn retune(&mut self, music: i32, effects: i32) {
        self.driver.set_volumes(music, effects);
    }

    pub fn faulted(&self) -> bool {
        self.phase == Phase::Faulted
    }

    pub fn resume(&mut self) {
        if self.phase != Phase::Faulted {
            return;
        }

        self.driver.forgive();
        self.failure = None;
        self.entered = true;
        self.phase = Phase::Running;
        self.due = None;
    }

    pub fn terminate(&mut self) {
        if !matches!(self.phase, Phase::Faulted | Phase::Running) {
            return;
        }

        if self.phase == Phase::Running {
            self.entered = false;
            self.driver.silence();
            self.frozen = self.frame.borrow().quads.len();
        }

        self.phase = Phase::Closing;
        self.discard = true;
        self.sweep = 0;
        self.started = Instant::now();
    }

    pub fn diagnose(&self) -> Option<Diagnostics> {
        matches!(self.phase, Phase::Running | Phase::Faulted).then(|| self.driver.diagnose())
    }

    pub fn take_cut(&mut self) -> bool {
        std::mem::take(&mut self.cut)
    }

    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    pub fn set_density(&mut self, density: f32) {
        self.driver.set_density(density);
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.driver.resize(width, height);
    }

    pub fn tick(&mut self, vfs: &Vfs, settled: bool) {
        let elapsed = self.started.elapsed().div_duration_f32(FRAME_TIME) as i32;
        let gap = self.ticked.elapsed();

        self.ticked = Instant::now();

        if gap >= LATE_TICK && self.phase != Phase::Idle {
            trace!(phase = ?self.phase, ms = gap.as_millis(), "emu: the sandbox tick arrived late");
        }

        match self.phase {
            Phase::Idle | Phase::Waiting | Phase::Faulted => (),
            Phase::Closing => {
                self.sweep = elapsed.min(CLOSED_FRAME);
                self.frame.borrow_mut().quads.truncate(self.frozen);
                self.driver.draw_curtain_over(self.sweep);

                if self.sweep >= CLOSED_FRAME {
                    self.phase = match (self.start_saving(), self.again) {
                        (true, _) => Phase::Saving,
                        (false, true) => Phase::Loading,
                        (false, false) => Phase::Leaving,
                    };

                    if self.driver.watching() {
                        self.driver.end_playback();
                        self.driver.draw_curtain(self.sweep);
                    }
                    self.started = Instant::now();

                    if self.phase == Phase::Loading {
                        self.await_curtain();
                    }
                }
            }
            Phase::Running => self.pace(gap),
            Phase::Covering => {
                self.sweep = elapsed.min(CLOSED_FRAME);

                if self.sweep >= CLOSED_FRAME {
                    self.phase = Phase::Loading;
                }

                self.driver.draw_curtain(self.sweep);

                if self.phase == Phase::Loading {
                    self.started = Instant::now();
                    self.await_curtain();
                }
            }
            Phase::Saving => {
                self.sweep = CLOSED_FRAME;
                self.driver.draw_curtain(self.sweep);

                if self.saver.as_ref().is_some_and(|saver| saver.busy() && saver.began.elapsed() < SAVE_PATIENCE) {
                    return;
                }

                self.phase = if self.again { Phase::Loading } else { Phase::Leaving };
                self.started = Instant::now();

                if self.phase == Phase::Loading {
                    self.await_curtain();
                }
            }
            Phase::Loading => {
                if self.saver.as_ref().is_some_and(Saver::busy) {
                    return;
                }

                let waited = self.started.elapsed();

                if !self.frame.borrow().presented.shown.load(Ordering::Acquire) {
                    if waited < PRESENT_PATIENCE {
                        return;
                    }

                    warn!(ms = waited.as_millis(), "emu: the closed curtain never reached the screen; loading the battle anyway");
                }

                if self.guard == Some(Guard::Unmodded) {
                    self.guard = None;
                    self.purpose = Some(Reason::Unmodded);
                    self.phase = Phase::Waiting;

                    return;
                }

                trace!(waited_ms = waited.as_millis(), "emu: loading the battle behind the closed curtain");

                let loading = Instant::now();
                if !std::mem::take(&mut self.resuming)
                    && let Err(reason) = self.prepare(vfs, settled)
                {
                    self.snag = Some(Snag::unopened(reason));
                    self.phase = Phase::Waiting;

                    return;
                }

                let loaded = if self.vetting { self.vet() } else { self.load().map(|()| None) };

                match loaded {
                    Ok(purpose) => self.purpose = purpose,
                    Err(reason) => {
                        let kind = if self.driver.lenient() || self.driver.spent() { Kind::Failed } else { Kind::Stalled };
                        let error = match kind {
                            Kind::Stalled => reason,
                            Kind::Failed | Kind::Unopened => self.driver.tally(reason),
                        };

                        self.snag = Some(Snag { kind, error, missing: self.driver.misses(), staged: Some(self.driver.staged()), replay: self.driver.watching() });
                        self.phase = Phase::Waiting;

                        return;
                    }
                }

                self.wrap_up();

                trace!(entered = self.entered, ms = loading.elapsed().as_millis(), failure = ?self.failure, "emu: battle load finished");

                if self.purpose.is_some() {
                    self.phase = Phase::Waiting;
                } else if self.entered {
                    self.phase = Phase::Running;
                    self.due = None;
                    self.ticked = Instant::now();
                } else {
                    self.phase = Phase::Leaving;
                    self.started = Instant::now();
                    self.driver.end_playback();
                    self.driver.draw_curtain(self.sweep);
                }
            }
            Phase::Leaving => {
                self.sweep = CLOSED_FRAME + 1 + elapsed;

                if self.sweep > LAST_FRAME {
                    self.rest();

                    return;
                }

                self.driver.draw_curtain(self.sweep);
            }
        }
    }

    pub fn key(&mut self, action: Action, pressed: bool) {
        if self.phase == Phase::Running {
            self.driver.key(action, pressed);
        }
    }

    pub fn restart(&mut self) {
        if self.phase != Phase::Running || self.driver.watching() {
            return;
        }

        self.again = true;
        self.entered = false;
        self.driver.silence();
        self.frozen = self.frame.borrow().quads.len();
        self.phase = Phase::Closing;
        self.sweep = 0;
        self.started = Instant::now();
    }

    fn rest(&mut self) {
        self.phase = Phase::Idle;
        self.driver.release_curtain();
        self.frame.borrow_mut().clear();

        if self.discard {
            self.discard = false;
            self.failure = None;
        }

        self.driver.renew();

        if std::mem::take(&mut self.stale) {
            self.driver.forget_assets();
        }
    }

    fn await_curtain(&mut self) {
        self.frame.borrow().presented.shown.store(false, Ordering::Release);
    }

    fn pace(&mut self, gap: Duration) {
        timing::tick();

        let now = Instant::now();
        let Some(mut due) = self.due.or_else(|| (gap >= HALF_STEP).then_some(now)) else {
            return;
        };
        let most = self.lag.most_steps();
        let mut steps = 0;

        while steps < most && self.phase == Phase::Running && now + HALF_STEP >= due {
            self.step();
            due += STEP_TIME;
            steps += 1;
        }

        let behind = now + HALF_STEP >= due;

        if behind && self.phase == Phase::Running && self.lag == Lag::CatchUp {
            trace!(steps, "emu: the sandbox fell too far behind and let the missed frames go");
        }

        self.due = Some(if behind { now + STEP_TIME } else { due });
    }

    fn step(&mut self) {
        let began = Instant::now();
        let advanced = self.driver.advance();
        let spent = began.elapsed();

        timing::record(Span::Step, spent);

        if spent >= SLOW_STEP {
            trace!(ms = spent.as_millis(), in_battle = self.driver.in_battle(), fading = self.driver.fading(), "emu: slow battle frame");
        }

        if let Err(reason) = advanced {
            if self.driver.watching() {
                if self.driver.forgive_scripted() {
                    return;
                }

                warn!("emu: the replay was terminated by a fault: {reason}");
                self.cut = true;
                self.terminate();
                self.discard = false;

                return;
            }

            self.failure = Some(reason);
            self.phase = Phase::Faulted;
            self.entered = false;
            self.driver.silence();
            self.driver.dim();
            self.frozen = self.frame.borrow().quads.len();

            return;
        }

        if self.driver.exit_requested() || self.driver.reel_finished() {
            self.cut |= self.driver.reel_finished() && self.driver.cut();
            self.terminate();

            return;
        }

        if self.entered && !self.driver.in_battle() {
            self.entered = false;
            self.driver.silence();
            self.phase = if self.start_saving() { Phase::Saving } else { Phase::Leaving };
            self.sweep = CLOSED_FRAME;
            self.driver.end_playback();
            self.started = Instant::now();
            self.driver.draw_curtain(self.sweep);
        }
    }

    fn cue(&mut self, reel: &Reel, source: ReplaySource, vfs: &Vfs, settled: bool) -> Result<(), String> {
        let opened = open(reel)?;
        let index = match source {
            ReplaySource::Bcv => opened.index,
            ReplaySource::Vfs => DiskAssets::index(vfs),
            ReplaySource::Hybrid => {
                let mut index: FileIndex = DiskAssets::index(vfs).into_iter().filter(|(name, _)| tape::unit_file(name).is_some()).collect();

                index.extend(opened.index);
                index
            }
        };

        self.driver.arm_playback(&opened.save, opened.frames, opened.faults, index, source != ReplaySource::Vfs);

        if source == ReplaySource::Vfs {
            self.driver.stock(vfs, settled);
        }

        Ok(())
    }

    fn prepare(&mut self, vfs: &Vfs, settled: bool) -> Result<(), String> {
        if std::mem::take(&mut self.again) {
            self.driver.renew();
            self.driver.strict();
        }

        self.driver.count_sheets();
        self.vetting = false;
        self.live = false;

        let Some((reel, source)) = self.reel.take() else {
            let mount = match self.guard.take() {
                Some(Guard::Mod(mount)) => Some(mount),
                Some(Guard::Unmodded) | None => None,
            };

            self.driver.watch_mod(mount.as_deref().and_then(|mount| vfs.root(mount)));

            let mark = Instant::now();

            self.driver.reindex(vfs);

            let reindexed = mark.elapsed();
            let mark = Instant::now();

            self.driver.stock(vfs, settled);

            let stocked = mark.elapsed();
            let mark = Instant::now();

            if self.recording {
                self.driver.arm_recording();
            }

            trace!(reindex_ms = reindexed.as_millis(), cache_ms = stocked.as_millis(), recording_ms = mark.elapsed().as_millis(), "emu: battle load prepared");

            self.vetting = mount.is_some();
            self.live = true;

            return Ok(());
        };

        self.cue(&reel, source, vfs, settled).inspect_err(|reason| warn!("emu: the replay could not be loaded: {reason}"))?;
        self.driver.draw_curtain(self.sweep);

        Ok(())
    }

    fn wrap_up(&mut self) {
        if std::mem::take(&mut self.live) {
            self.driver.watch_mod(None);
            self.driver.stamp_deck();
            self.driver.keep_assets();
        }

        self.driver.prune_sheets();
    }

    fn load(&mut self) -> Result<(), String> {
        self.driver.boot()?;
        self.driver.enter_battle()?;
        self.entered = true;

        Ok(())
    }

    fn vet(&mut self) -> Result<Option<Reason>, String> {
        if self.vetting {
            self.driver.boot()?;

            if !self.driver.touched_mod() {
                if !self.trial() {
                    return Ok(Some(Reason::Unused));
                }

                if self.recording {
                    self.driver.arm_recording();
                }
            }

            self.vetting = false;
        }

        self.load().map(|()| None)
    }

    fn trial(&mut self) -> bool {
        self.driver.mute(true);

        if let Err(reason) = self.driver.enter_battle() {
            trace!("emu: the trial load stopped early: {reason}");
        }

        let touched = self.driver.touched_mod();

        self.driver.renew();
        self.driver.mute(false);
        self.driver.draw_curtain(self.sweep);

        touched
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.in_transition() {
            warn!("emu: session dropped mid-transition");
        }
    }
}
