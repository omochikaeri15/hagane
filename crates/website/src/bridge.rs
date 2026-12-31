use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::{Asset, AssetOptions, asset, manganis};
use futures_channel::oneshot;
use image::RgbaImage;
use js_sys::{Array, ArrayBuffer, Function, Object, Promise, Reflect, Uint8Array};
use tracing::{debug, error, info, warn};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, BlobPropertyBag, Cache, ErrorEvent, Headers, HtmlAnchorElement, HtmlAudioElement, HtmlInputElement, HtmlScriptElement, MessageEvent, RegistrationOptions, Response, ResponseInit, Storage, Url, Worker, WorkerOptions, WorkerType,
};

use codex::graphics::rig::{Opaque, SpriteCut, SpriteSheet};
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::settings::ScannerConfig;
use foundry::domains::stage::scanner::StageBundle;

use crate::systems::host::Phase as BattlePhase;
use crate::platform::battle::{BattleCommand, BattleEvent, BattleWatch};
use crate::platform::edit::{BcuCommand, EditCommand, EditState};
use crate::platform::export::{Event as ExportEvent, Job as ExportJob};
use crate::platform::studio::{StudioCommand, StudioShelf};
use crate::platform::mods::{ModCommand, ModState};
use crate::platform::{LOGGING_KEY, LOGGING_ON};
use crate::platform::{Bytes, Chosen, Fault, Fetched, Host, Kept, Listing, Pending, Phase, Picked, Picture, Playhead, Prepared, Progress, Report, RigParts, Script, Surface, Tune, Watch};

use crate::battle::{self, Screen, SharedScreen};
use crate::crash;
use crate::film;
use crate::protocol::{self, Answer, Call, HELLO, PictureKind, Reply, Request, RigWire};
use crate::{exporter, viewer, worker};

struct Waiting {
    reply: oneshot::Sender<Reply>,
    report: Option<Report>,
}

type Calls = Rc<RefCell<HashMap<u32, Waiting>>>;

struct Link {
    worker: RefCell<Worker>,
    handlers: RefCell<Option<(Function, Function)>>,
    restarts: Cell<u32>,
    ready: Cell<bool>,
    outbox: RefCell<Vec<(ArrayBuffer, Option<JsValue>)>>,
    broken: RefCell<Option<String>>,
    watch: RefCell<Option<Watch>>,
    phase: RefCell<Option<Phase>>,
    screen: SharedScreen,
    battle_watch: RefCell<Option<BattleWatch>>,
    outdated: Cell<bool>,
    outdated_watch: RefCell<Option<Box<dyn Fn()>>>,
    standing: Cell<BattlePhase>,
    next: Cell<u32>,
    painting: Cell<bool>,
}

impl Link {
    fn post(&self, buffer: ArrayBuffer, attachment: Option<JsValue>) -> Result<(), Fault> {
        if let Some(reason) = self.broken.borrow().as_ref() {
            return Err(Fault(reason.clone()));
        }

        if !self.ready.get() {
            self.outbox.borrow_mut().push((buffer, attachment));
            return Ok(());
        }

        self.hand(&buffer, attachment.as_ref()).map_err(|err| Fault(format!("the request could not be posted: {}", describe(err))))
    }

    fn hand(&self, buffer: &ArrayBuffer, attachment: Option<&JsValue>) -> Result<(), JsValue> {
        let message: JsValue = attachment.map_or_else(|| buffer.clone().into(), |attachment| Array::of2(buffer, attachment).into());

        self.worker.borrow().post_message_with_transfer(&message, &Array::of1(buffer))
    }

    fn flush(&self) {
        self.ready.set(true);

        for (buffer, attachment) in self.outbox.borrow_mut().drain(..) {
            if let Err(err) = self.hand(&buffer, attachment.as_ref()) {
                error!("A queued request could not be posted to the data worker: {:?}", err);
            }
        }
    }
}

type FullscreenWatch = Rc<RefCell<Option<Box<dyn Fn(bool)>>>>;
type AngleWatch = Rc<RefCell<Option<Box<dyn Fn(u16)>>>>;

pub(crate) struct WebHost {
    link: Option<Rc<Link>>,
    calls: Calls,
    chosen: Rc<RefCell<HashMap<u32, web_sys::File>>>,
    choices: Rc<Cell<u32>>,
    listeners: Vec<Closure<dyn FnMut(JsValue)>>,
    fullscreen: FullscreenWatch,
    angle: AngleWatch,
}

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

fn fullscreen_now() -> bool {
    document().and_then(|document| document.fullscreen_element()).is_some()
}

fn field(target: &JsValue, name: &str) -> Option<JsValue> {
    Reflect::get(target, &JsValue::from_str(name)).ok().filter(|value| !value.is_undefined() && !value.is_null())
}

fn screen_orientation() -> Option<JsValue> {
    let window: JsValue = web_sys::window()?.into();

    field(&window, "screen").and_then(|screen| field(&screen, "orientation"))
}

fn angle_now() -> u16 {
    let modern = screen_orientation().and_then(|orientation| field(&orientation, "angle")).and_then(|angle| angle.as_f64());
    let legacy = || web_sys::window().and_then(|window| field(&window.into(), "orientation")).and_then(|angle| angle.as_f64());
    let angle = modern.or_else(legacy).unwrap_or(0.0);

    (angle.round() as i32).rem_euclid(360) as u16
}

impl WebHost {
    pub(crate) fn spawn() -> Self {
        let calls: Calls = Rc::new(RefCell::new(HashMap::new()));
        let mut host = Self { link: None, calls: Rc::clone(&calls), chosen: Rc::default(), choices: Rc::default(), listeners: Vec::new(), fullscreen: Rc::default(), angle: Rc::default() };
        let on_fullscreen = {
            let watch = Rc::clone(&host.fullscreen);

            Closure::<dyn FnMut(JsValue)>::new(move |_: JsValue| {
                if let Some(watch) = watch.borrow().as_ref() {
                    watch(fullscreen_now());
                }
            })
        };

        if let Some(document) = document()
            && let Err(err) = document.add_event_listener_with_callback(FULLSCREEN_CHANGE, on_fullscreen.as_ref().unchecked_ref())
        {
            warn!("The fullscreen toggle cannot follow the browser: {:?}", err);
        }

        host.listeners.push(on_fullscreen);

        let on_angle = {
            let watch = Rc::clone(&host.angle);

            Closure::<dyn FnMut(JsValue)>::new(move |_: JsValue| {
                if let Some(watch) = watch.borrow().as_ref() {
                    watch(angle_now());
                }
            })
        };
        let listened = match screen_orientation() {
            Some(orientation) => Reflect::get(&orientation, &JsValue::from_str(ADD_LISTENER))
                .ok()
                .and_then(|add| add.dyn_into::<Function>().ok())
                .map(|add| add.call2(&orientation, &JsValue::from_str(ORIENTATION_CHANGE), on_angle.as_ref().unchecked_ref())),
            None => web_sys::window().map(|window| window.add_event_listener_with_callback(LEGACY_ORIENTATION_CHANGE, on_angle.as_ref().unchecked_ref()).map(|()| JsValue::UNDEFINED)),
        };

        if !matches!(listened, Some(Ok(_))) {
            warn!("Portrait orientation cannot follow the screen turning over: {:?}", listened);
        }

        host.listeners.push(on_angle);

        register_worker();

        if let Some(fonts) = web_sys::window().and_then(|window| window.document()).map(|document| document.fonts()) {
            let loading = Closure::<dyn FnMut(JsValue)>::new(|_| info!("Fonts started loading"));
            let done = Closure::<dyn FnMut(JsValue)>::new(|_| info!("Fonts finished loading"));

            fonts.set_onloading(Some(loading.as_ref().unchecked_ref()));
            fonts.set_onloadingdone(Some(done.as_ref().unchecked_ref()));
            host.listeners.push(loading);
            host.listeners.push(done);
        }

        match engine() {
            Ok((worker, backlog)) => {
                let link = Rc::new(Link {
                    worker: RefCell::new(worker),
                    handlers: RefCell::new(None),
                    restarts: Cell::new(0),
                    ready: Cell::new(false),
                    outbox: RefCell::new(Vec::new()),
                    broken: RefCell::new(None),
                    watch: RefCell::new(None),
                    phase: RefCell::new(None),
                    screen: Rc::new(RefCell::new(Screen::default())),
                    battle_watch: RefCell::new(None),
                    outdated: Cell::new(false),
                    outdated_watch: RefCell::new(None),
                    standing: Cell::new(BattlePhase::Idle),
                    next: Cell::new(HELLO + 1),
                    painting: Cell::new(false),
                });
                let on_message = {
                    let (calls, link) = (Rc::clone(&calls), Rc::clone(&link));

                    Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
                        if let Ok(event) = event.dyn_into::<MessageEvent>() {
                            received(&calls, &link, &event.data());
                        }
                    })
                };
                let on_error = {
                    let (calls, link) = (Rc::clone(&calls), Rc::clone(&link));

                    Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| failed(&calls, &link, event))
                };

                let on_leave = {
                    let link = Rc::clone(&link);

                    Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
                        let kept = Reflect::get(&event, &JsValue::from_str(PERSISTED)).ok().and_then(|value| value.as_bool()).unwrap_or(false);

                        if !kept {
                            link.worker.borrow().terminate();
                        }
                    })
                };
                let handlers: (Function, Function) = (on_message.as_ref().unchecked_ref::<Function>().clone(), on_error.as_ref().unchecked_ref::<Function>().clone());

                link.worker.borrow().set_onmessage(Some(&handlers.0));
                link.worker.borrow().set_onerror(Some(&handlers.1));
                *link.handlers.borrow_mut() = Some(handlers);

                for data in &backlog {
                    received(&calls, &link, data);
                }

                if let Some(window) = web_sys::window()
                    && let Err(err) = window.add_event_listener_with_callback(PAGE_HIDE, on_leave.as_ref().unchecked_ref())
                {
                    warn!("The data worker will outlive the page: {:?}", err);
                }

                host.link = Some(link);
                host.listeners.push(on_message);
                host.listeners.push(on_error);
                host.listeners.push(on_leave);
            }
            Err(err) => error!("The data worker could not be started: {:?}", err),
        }

        host
    }

    fn tell(&self, request: Request, unencodable: &str) -> Result<(), Fault> {
        let Some(link) = &self.link else {
            return Ok(());
        };
        let id = link.next.get();

        link.next.set(id.wrapping_add(1).max(HELLO + 1));

        protocol::encode(&Call { id, request }).ok_or_else(|| Fault(unencodable.to_owned())).and_then(|bytes| link.post(Uint8Array::from(&bytes[..]).buffer(), None))
    }

    fn call(&self, request: Request, report: Option<Report>) -> Pending<Result<Reply, Fault>> {
        self.call_with(request, report, None)
    }

    fn call_with(&self, request: Request, report: Option<Report>, attachment: Option<JsValue>) -> Pending<Result<Reply, Fault>> {
        let Some(link) = &self.link else {
            return Box::pin(async { Err(Fault("the data worker is not running".to_owned())) });
        };
        let id = link.next.get();
        let (sender, receiver) = oneshot::channel();

        link.next.set(id.wrapping_add(1).max(HELLO + 1));
        self.calls.borrow_mut().insert(id, Waiting { reply: sender, report });

        let posted = protocol::encode(&Call { id, request })
            .ok_or_else(|| Fault("the request could not be encoded".to_owned()))
            .and_then(|bytes| link.post(Uint8Array::from(&bytes[..]).buffer(), attachment));

        if let Err(fault) = posted {
            self.calls.borrow_mut().remove(&id);

            return Box::pin(async move { Err(fault) });
        }

        Box::pin(async move { receiver.await.map_err(|_| Fault("the data worker went away".to_owned())) })
    }
}

fn restart(link: &Link) -> Result<(), JsValue> {
    let worker = start()?;
    let handlers = link.handlers.borrow();
    let (on_message, on_error) = handlers.as_ref().ok_or_else(|| JsValue::from_str("the data worker has no listeners to carry over"))?;

    worker.set_onmessage(Some(on_message));
    worker.set_onerror(Some(on_error));

    let failed = link.worker.replace(worker);

    failed.set_onmessage(None);
    failed.set_onerror(None);
    failed.terminate();
    link.restarts.set(link.restarts.get() + 1);

    Ok(())
}

fn failed(calls: &Calls, link: &Link, event: JsValue) {
    let reason = event.dyn_ref::<ErrorEvent>().map_or_else(
        || "the data worker failed to start".to_owned(),
        |event| format!("the data worker failed: {} ({}:{})", event.message(), event.filename(), event.lineno()),
    );

    if !link.ready.get() && link.restarts.get() < RESTARTS {
        match restart(link) {
            Ok(()) => {
                warn!("{reason}, starting it again");
                return;
            }
            Err(err) => error!("The data worker could not be started again: {}", describe(err)),
        }
    }

    error!("{reason}");
    *link.broken.borrow_mut() = Some(reason.clone());
    link.outbox.borrow_mut().clear();

    for (_, waiting) in calls.borrow_mut().drain() {
        let _ = waiting.reply.send(Reply::Failed(reason.clone()));
    }
}

fn received(calls: &Calls, link: &Link, data: &JsValue) {
    if let Some(line) = data.as_string() {
        crash::note(&line);
        return;
    }

    let (data, attachment) = match data.dyn_ref::<Array>() {
        Some(parts) => (parts.get(0), Some(parts.get(1))),
        None => (data.clone(), None),
    };
    let bytes = Uint8Array::new(&data).to_vec();
    let Some(answer) = protocol::decode::<Answer>(&bytes) else {
        warn!("A message from the data worker could not be decoded");
        return;
    };

    if answer.id == HELLO {
        match answer.reply {
            Reply::Ready => {
                info!(ms = since_load() as u32, "The data worker is listening");
                link.flush();
            }
            Reply::Outdated => {
                link.outdated.set(true);

                if let Some(watch) = link.outdated_watch.borrow().as_ref() {
                    watch();
                }
            }
            Reply::Phase { label, done, total, note } => {
                let phase = Phase { label, done, total, note };

                if let Some(watch) = link.watch.borrow().as_ref() {
                    watch(phase.clone());
                }

                *link.phase.borrow_mut() = Some(phase);
            }
            Reply::Battle(event) => {
                if let BattleEvent::Standing(standing) = &event {
                    link.standing.set(standing.phase);
                }

                match event {
                    BattleEvent::Rolled(rolled) => film::deliver(rolled),
                    BattleEvent::Frame(_) | BattleEvent::Sheets(..) | BattleEvent::Audio(_) => link.screen.borrow_mut().handle(event),
                    other => {
                        link.screen.borrow_mut().handle(other.clone());

                        if let Some(watch) = link.battle_watch.borrow().as_ref() {
                            watch(other);
                        }
                    }
                }
            }
            _ => {}
        }

        return;
    }

    if let Reply::Progress { done, total, scanning } = answer.reply {
        if let Some(report) = calls.borrow().get(&answer.id).and_then(|waiting| waiting.report.as_ref()) {
            report(Progress { done, total, scanning });
        }

        return;
    }

    if let (Reply::Mods(state), Some(bundle)) = (&answer.reply, attachment)
        && let Some(name) = &state.download
    {
        match bundle.dyn_into::<Blob>() {
            Ok(bundle) => deliver_blob(name, bundle),
            Err(_) => error!("The download of {name} did not arrive as a file"),
        }
    }

    if let Some(waiting) = calls.borrow_mut().remove(&answer.id) {
        let _ = waiting.reply.send(answer.reply);
    }
}

pub(crate) fn since_load() -> f64 {
    web_sys::window().and_then(|window| window.performance()).map_or(0.0, |performance| performance.now())
}

pub(crate) fn logging() -> bool {
    storage().and_then(|storage| storage.get_item(LOGGING_KEY).ok().flatten()).as_deref() == Some(LOGGING_ON)
}

fn early() -> Option<(Worker, Vec<JsValue>)> {
    let window: JsValue = web_sys::window()?.into();
    let held = field(&window, EARLY_ENGINE)?;

    if let Err(err) = Reflect::delete_property(window.unchecked_ref::<Object>(), &JsValue::from_str(EARLY_ENGINE)) {
        debug!("The early data worker stays on the window: {:?}", err);
    }

    let worker: Worker = field(&held, EARLY_WORKER)?.dyn_into().ok()?;

    if field(&held, EARLY_FAILED).is_some_and(|failed| failed.is_truthy()) {
        warn!("The data worker started by the page failed, starting another");
        worker.terminate();

        return None;
    }

    let events = field(&held, EARLY_EVENTS).and_then(|events| events.dyn_into::<Array>().ok()).map_or_else(Vec::new, |events| events.to_vec());

    Some((worker, events))
}

fn engine() -> Result<(Worker, Vec<JsValue>), JsValue> {
    early().map_or_else(|| start().map(|worker| (worker, Vec::new())), Ok)
}

fn start() -> Result<Worker, JsValue> {
    hired(if logging() { worker::LOGGED_NAME } else { worker::NAME })
}

fn glue() -> Result<String, JsValue> {
    let document = web_sys::window().and_then(|window| window.document()).ok_or_else(|| JsValue::from_str("no document"))?;
    let script: HtmlScriptElement = document
        .query_selector("script[type=module]")?
        .ok_or_else(|| JsValue::from_str("the page has no module script"))?
        .dyn_into()?;

    Ok(script.src())
}

fn staffed(source: &str, name: &str) -> Result<Worker, JsValue> {
    let worker_options = WorkerOptions::new();

    worker_options.set_type(WorkerType::Module);
    worker_options.set_name(name);

    Worker::new_with_options(source, &worker_options)
}

fn hired(name: &str) -> Result<Worker, JsValue> {
    staffed(&glue()?, name)
}

type Heard = Closure<dyn FnMut(MessageEvent)>;
type Broken = Closure<dyn FnMut(ErrorEvent)>;

struct Exporting {
    worker: Worker,
    message: Heard,
    error: Broken,
}

struct Spare {
    worker: Worker,
    ready: Rc<Cell<bool>>,
    message: Heard,
    error: Broken,
}

thread_local! {
    static EXPORTS: RefCell<HashMap<u32, Exporting>> = RefCell::new(HashMap::new());
    static EXPORT_ROUND: Cell<u32> = const { Cell::new(0) };
    static EXPORT_BOOT: RefCell<Option<String>> = const { RefCell::new(None) };
    static SPARE: RefCell<Option<Spare>> = const { RefCell::new(None) };
    static SPARING: Cell<bool> = const { Cell::new(false) };
}

const EXPORT_STOPPED: &str = "The export worker stopped";
const EXPORT_UNREAD: &str = "The export worker sent something unreadable";
const BOOT_TYPE: &str = "text/javascript";

fn shed(message: Heard, error: Broken) {
    wasm_bindgen_futures::spawn_local(async move { drop((message, error)) });
}

fn dismiss(id: u32) {
    let Some(held) = EXPORTS.with(|exports| exports.borrow_mut().remove(&id)) else {
        return;
    };

    held.worker.terminate();
    held.worker.set_onmessage(None);
    held.worker.set_onerror(None);
    shed(held.message, held.error);
}

fn booted() -> Result<Worker, JsValue> {
    EXPORT_BOOT.with(|held| {
        let mut held = held.borrow_mut();
        let boot = held.take().map_or_else(|| Url::create_object_url_with_blob(&blob(exporter::BOOT.as_bytes(), BOOT_TYPE)?), Ok)?;
        let worker = staffed(&boot, exporter::NAME);

        *held = Some(boot);
        worker
    })
}

fn enlisted() -> Result<Worker, JsValue> {
    let glue = JsValue::from_str(&glue()?);
    let worker = booted()?;

    if worker.post_message(&Array::of2(&glue, &wasm_bindgen::module())).is_err() {
        debug!("An export worker compiles its own module");
        worker.post_message(&Array::of2(&glue, &JsValue::NULL)).inspect_err(|_| worker.terminate())?;
    }

    Ok(worker)
}

fn rest() {
    let Some(spare) = SPARE.with(|held| held.borrow_mut().take()) else {
        return;
    };

    spare.worker.terminate();
    spare.worker.set_onmessage(None);
    spare.worker.set_onerror(None);
    shed(spare.message, spare.error);
}

fn spare() {
    if SPARE.with(|held| held.borrow().is_some()) {
        return;
    }

    let Ok(worker) = enlisted().map_err(describe).inspect_err(|fault| warn!("A spare export worker could not be started: {fault}")) else {
        return;
    };
    let ready = Rc::new(Cell::new(false));
    let heard = Rc::clone(&ready);
    let message = Heard::new(move |event: MessageEvent| {
        if matches!(told(event.data()), Some(ExportEvent::Ready)) {
            heard.set(true);
        }
    });
    let error = Broken::new(move |event: ErrorEvent| {
        warn!("A spare export worker failed: {}", event.message());
        rest();
    });

    worker.set_onmessage(Some(message.as_ref().unchecked_ref()));
    worker.set_onerror(Some(error.as_ref().unchecked_ref()));
    SPARE.with(|held| *held.borrow_mut() = Some(Spare { worker, ready, message, error }));
}

fn spared() -> Option<(Worker, bool)> {
    let Spare { worker, ready, message, error } = SPARE.with(|held| held.borrow_mut().take())?;

    worker.set_onmessage(None);
    worker.set_onerror(None);
    shed(message, error);

    Some((worker, ready.get()))
}

fn handed(worker: &Worker, packed: &[u8]) -> Result<(), Fault> {
    let buffer = Uint8Array::from(packed).buffer();

    worker.post_message_with_transfer(&buffer, &Array::of1(&buffer)).map_err(describe)
}

fn told(data: JsValue) -> Option<ExportEvent> {
    let (head, attachment) = match Array::is_array(&data) {
        true => {
            let parts: Array = data.unchecked_into();

            (parts.get(0), Some(parts.get(1)))
        }
        false => (data, None),
    };
    let buffer: ArrayBuffer = head.dyn_into().ok()?;
    let mut event = postcard::from_bytes::<ExportEvent>(&Uint8Array::new(&buffer).to_vec()).ok()?;

    if let (ExportEvent::Done { bytes, .. }, Some(payload)) = (&mut event, attachment.and_then(|held| held.dyn_into::<ArrayBuffer>().ok())) {
        *bytes = Bytes::from(Uint8Array::new(&payload).to_vec());
    }

    Some(event)
}

fn exporting(job: &ExportJob, watch: Rc<dyn Fn(ExportEvent)>) -> Result<u32, Fault> {
    let packed = postcard::to_stdvec(job).map_err(|err| Fault(format!("the export could not be packed: {err}")))?;
    let (worker, ready) = spared().map_or_else(|| enlisted().map(|worker| (worker, false)).map_err(describe), Ok)?;

    if ready {
        handed(&worker, &packed).inspect_err(|_| worker.terminate())?;
    }

    let id = EXPORT_ROUND.with(|round| {
        round.set(round.get().wrapping_add(1));
        round.get()
    });
    let (sender, heard) = (worker.clone(), Rc::clone(&watch));
    let waiting = RefCell::new((!ready).then_some(packed));
    let message = Heard::new(move |event: MessageEvent| {
        let Some(event) = told(event.data()) else {
            warn!("{EXPORT_UNREAD}");
            dismiss(id);

            return heard(ExportEvent::Failed(EXPORT_UNREAD.to_owned()));
        };

        if matches!(event, ExportEvent::Ready) {
            let Some(packed) = waiting.borrow_mut().take() else {
                return;
            };

            if let Err(fault) = handed(&sender, &packed) {
                warn!("An export could not be handed to its worker: {fault}");
                dismiss(id);
                heard(ExportEvent::Failed(fault.0));
            }

            return;
        }

        if event.ends() {
            dismiss(id);
        }

        heard(event);
    });
    let error = Broken::new(move |event: ErrorEvent| {
        warn!("An export worker failed: {}", event.message());
        dismiss(id);
        watch(ExportEvent::Failed(EXPORT_STOPPED.to_owned()));
    });

    worker.set_onmessage(Some(message.as_ref().unchecked_ref()));
    worker.set_onerror(Some(error.as_ref().unchecked_ref()));
    EXPORTS.with(|exports| exports.borrow_mut().insert(id, Exporting { worker, message, error }));

    if SPARING.with(Cell::get) {
        spare();
    }

    Ok(id)
}

pub(crate) const EARLY_ENGINE: &str = "haganeEngine";
const FINE_POINTER: &str = "(hover: hover) and (pointer: fine)";
const EARLY_WORKER: &str = "worker";
const EARLY_EVENTS: &str = "events";
const EARLY_FAILED: &str = "failed";
const PAGE_HIDE: &str = "pagehide";
const RESTARTS: u32 = 2;
const FONT_BACKOFF_MS: [i32; 3] = [500, 1_500, 4_000];
const FULLSCREEN_CHANGE: &str = "fullscreenchange";
const ORIENTATION_CHANGE: &str = "change";
const LEGACY_ORIENTATION_CHANGE: &str = "orientationchange";
const ADD_LISTENER: &str = "addEventListener";
const PERSISTED: &str = "persisted";
const SERVICE_WORKER: Asset = asset!("/assets/sw.js", AssetOptions::builder().with_hash_suffix(false));
const IMAGE_CACHE: &str = "hagane-images";
const IMAGE_ROOT: &str = "/images/";
const DOWNLOADS_ROOT: &str = "/images/downloads/";
const WIDTH_HEADER: &str = "X-Width";
const HEIGHT_HEADER: &str = "X-Height";

fn describe(err: JsValue) -> Fault {
    match err.dyn_ref::<js_sys::Error>() {
        Some(error) => Fault(format!("{}: {}", String::from(error.name()), String::from(error.message()))),
        None => Fault(err.as_string().unwrap_or_else(|| format!("{err:?}"))),
    }
}

pub(crate) async fn pause(millis: i32) {
    let promise = Promise::new(&mut |resolve: Function, _reject: Function| {
        let scheduled = web_sys::window().map(|window| window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, millis));

        if !matches!(scheduled, Some(Ok(_))) {
            let _ = resolve.call0(&JsValue::NULL);
        }
    });

    let _ = JsFuture::from(promise).await;
}

async fn font_once(url: &str) -> Result<Bytes, Fault> {
    let window = web_sys::window().ok_or_else(|| Fault("no window".to_owned()))?;
    let response: Response = JsFuture::from(window.fetch_with_str(url)).await.map_err(describe)?.dyn_into().map_err(describe)?;

    if !response.ok() {
        return Err(Fault(format!("[{}] {url}", response.status())));
    }

    let buffer = JsFuture::from(response.array_buffer().map_err(describe)?).await.map_err(describe)?;

    Ok(Arc::from(Uint8Array::new(&buffer).to_vec()))
}

fn blob(bytes: &[u8], mime: &str) -> Result<Blob, JsValue> {
    let parts = Array::of1(&Uint8Array::from(bytes));
    let options = BlobPropertyBag::new();

    options.set_type(mime);
    Blob::new_with_u8_array_sequence_and_options(&parts, &options)
}

thread_local! {
    static TRACK: RefCell<Option<(HtmlAudioElement, String)>> = const { RefCell::new(None) };
}

fn hush() {
    if let Some((player, url)) = TRACK.with(|held| held.borrow_mut().take()) {
        let _ = player.pause();
        let _ = Url::revoke_object_url(&url);
    }
}

thread_local! {
    static SONG: RefCell<Option<(HtmlAudioElement, String)>> = const { RefCell::new(None) };
}

fn silence() {
    if let Some((player, url)) = SONG.with(|held| held.borrow_mut().take()) {
        let _ = player.pause();
        let _ = Url::revoke_object_url(&url);
    }
}

async fn tuned(command: Tune) -> Result<(), JsValue> {
    if let Tune::Load(bytes, mime) = &command {
        silence();

        let url = Url::create_object_url_with_blob(&blob(bytes, mime)?)?;
        let player = HtmlAudioElement::new_with_src(&url).inspect_err(|_| {
            let _ = Url::revoke_object_url(&url);
        })?;

        SONG.with(|held| *held.borrow_mut() = Some((player, url)));

        return Ok(());
    }

    if matches!(command, Tune::Stop) {
        silence();

        return Ok(());
    }

    let Some(player) = SONG.with(|held| held.borrow().as_ref().map(|(player, _)| player.clone())) else {
        return Err(JsValue::from_str("no song is loaded"));
    };

    match command {
        Tune::Play => {
            JsFuture::from(player.play()?).await?;
        }
        Tune::Pause => player.pause()?,
        Tune::Seek(to) => player.set_current_time(to),
        Tune::Loop(looped) => player.set_loop(looped),
        Tune::Volume(level) => player.set_volume(f64::from(level.clamp(0.0, 1.0))),
        Tune::Load(..) | Tune::Stop => {}
    }

    Ok(())
}

async fn croon(bytes: Bytes, mime: String) -> Result<(), JsValue> {
    let url = Url::create_object_url_with_blob(&blob(&bytes, &mime)?)?;
    let player = HtmlAudioElement::new_with_src(&url).inspect_err(|_| {
        let _ = Url::revoke_object_url(&url);
    })?;

    player.set_loop(true);

    let playing = player.play();

    TRACK.with(|held| *held.borrow_mut() = Some((player, url)));

    JsFuture::from(playing?).await.map(|_| ())
}

const SAVE_TYPE: &str = "application/octet-stream";
const REVOKE_DELAY_MS: i32 = 60_000;

fn save(name: &str, _mime: &str, bytes: &[u8]) -> Result<(), JsValue> {
    save_blob(name, &blob(bytes, SAVE_TYPE)?)
}

fn save_blob(name: &str, blob: &Blob) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    let document = window.document().ok_or_else(|| JsValue::from_str("no document"))?;
    let body = document.body().ok_or_else(|| JsValue::from_str("no body"))?;
    let url = Url::create_object_url_with_blob(blob)?;
    let anchor: HtmlAnchorElement = document.create_element("a")?.dyn_into()?;

    anchor.set_href(&url);
    anchor.set_download(name);
    anchor.set_target("_self");
    anchor.set_rel("noopener");
    anchor.set_attribute("style", "display: none")?;
    body.append_child(&anchor)?;
    anchor.click();

    let cleanup = Closure::<dyn FnMut()>::once_into_js(move || {
        anchor.remove();
        let _ = Url::revoke_object_url(&url);
    });

    window.set_timeout_with_callback_and_timeout_and_arguments_0(cleanup.unchecked_ref(), REVOKE_DELAY_MS)?;

    Ok(())
}

async fn save_attachment(name: &str, bytes: &[u8]) -> Result<(), JsValue> {
    let mut payload = bytes.to_vec();

    attach(name, |init| Response::new_with_opt_u8_array_and_init(Some(&mut payload), init)).await
}

async fn attach(name: &str, respond: impl FnOnce(&ResponseInit) -> Result<Response, JsValue>) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    let document = window.document().ok_or_else(|| JsValue::from_str("no document"))?;
    let body = document.body().ok_or_else(|| JsValue::from_str("no body"))?;
    let caches = window.caches()?;
    let cache: Cache = JsFuture::from(caches.open(IMAGE_CACHE)).await?.dyn_into()?;
    let headers = Headers::new()?;

    headers.set("Content-Type", SAVE_TYPE)?;
    headers.set("Content-Disposition", &format!("attachment; filename=\"{}\"", name.replace('"', "")))?;
    headers.set("Cache-Control", "no-store")?;

    let init = ResponseInit::new();

    init.set_headers(&headers);

    let response = respond(&init)?;
    let path = format!("{DOWNLOADS_ROOT}{name}");

    JsFuture::from(cache.put_with_str(&path, &response)).await?;

    let frame = document.create_element("iframe")?;

    frame.set_attribute("style", "display: none")?;
    frame.set_attribute("src", &path)?;
    body.append_child(&frame)?;

    let cleanup = Closure::<dyn FnMut()>::once_into_js(move || frame.remove());

    window.set_timeout_with_callback_and_timeout_and_arguments_0(cleanup.unchecked_ref(), REVOKE_DELAY_MS)?;

    Ok(())
}

fn register_worker() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let container = window.navigator().service_worker();
    let options = RegistrationOptions::new();

    options.set_scope("/");

    let promise = container.register_with_options(&SERVICE_WORKER.to_string(), &options);

    wasm_bindgen_futures::spawn_local(async move {
        match JsFuture::from(promise).await {
            Ok(_) => info!("Image naming is available: the service worker controls the page"),
            Err(err) => info!("Images will carry generic names, the service worker could not be registered: {:?}", err),
        }
    });
}

fn controlled() -> bool {
    web_sys::window().is_some_and(|window| window.navigator().service_worker().controller().is_some())
}

thread_local! {
    static IMAGES: RefCell<Option<Cache>> = const { RefCell::new(None) };
}

async fn image_cache() -> Result<Cache, JsValue> {
    if let Some(held) = IMAGES.with(|slot| slot.borrow().clone()) {
        return Ok(held);
    }

    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    let opened: Cache = JsFuture::from(window.caches()?.open(IMAGE_CACHE)).await?.dyn_into()?;

    IMAGES.with(|slot| *slot.borrow_mut() = Some(opened.clone()));

    Ok(opened)
}

async fn kept_image(path: String) -> Result<Option<Kept>, JsValue> {
    let found = JsFuture::from(image_cache().await?.match_with_str(&path)).await?;

    if found.is_undefined() || found.is_null() {
        return Ok(None);
    }

    let headers = found.dyn_into::<Response>()?.headers();
    let size = |name: &str| headers.get(name).ok().flatten().and_then(|held| held.parse::<u32>().ok());

    Ok(size(WIDTH_HEADER).zip(size(HEIGHT_HEADER)).map(|(width, height)| Kept { url: path, width, height }))
}

async fn prune_images(keep: &str) -> Result<usize, JsValue> {
    let cache = image_cache().await?;
    let requests: Array = JsFuture::from(cache.keys()).await?.dyn_into()?;
    let mut dropped = 0;

    for request in requests.iter() {
        let request: web_sys::Request = request.dyn_into()?;
        let path = Url::new(&request.url())?.pathname();

        if path.starts_with(keep) || path.starts_with(DOWNLOADS_ROOT) {
            continue;
        }

        JsFuture::from(cache.delete_with_request(&request)).await?;
        dropped += 1;
    }

    Ok(dropped)
}

async fn store_image(folder: &str, name: &str, png: &[u8], size: (u32, u32)) -> Result<String, JsValue> {
    let cache = image_cache().await?;
    let headers = Headers::new()?;

    headers.set("Content-Type", "image/png")?;
    headers.set("Cache-Control", "no-store")?;
    headers.set(WIDTH_HEADER, &size.0.to_string())?;
    headers.set(HEIGHT_HEADER, &size.1.to_string())?;

    let init = ResponseInit::new();

    init.set_headers(&headers);

    let mut body = png.to_vec();
    let response = Response::new_with_opt_u8_array_and_init(Some(&mut body), &init)?;
    let path = format!("{IMAGE_ROOT}{folder}/{name}");

    JsFuture::from(cache.put_with_str(&path, &response)).await?;

    Ok(path)
}

fn clipboard() -> Option<JsValue> {
    let navigator = web_sys::window()?.navigator();
    let clipboard = Reflect::get(&navigator, &JsValue::from_str("clipboard")).ok()?;

    (!clipboard.is_undefined() && !clipboard.is_null()).then_some(clipboard)
}

pub(crate) fn storage() -> Option<Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn assemble(wire: RigWire) -> Option<RigParts> {
    let image = RgbaImage::from_raw(wire.width, wire.height, wire.rgba)?;
    let sheet = SpriteSheet {
        image_data: Some(Arc::new(image)),
        version: wire.version,
        image_name: wire.image_name,
        cuts: wire.cuts.into_iter().map(|(x, y, width, height, name)| SpriteCut { x, y, width, height, name }).collect(),
        opaque: wire.opaque.into_iter().map(|held| held.map(|(x, y, width, height)| Opaque { x, y, width, height })).collect(),
        hull: wire.hull,
    };

    Some(RigParts { sheet, model: wire.model })
}

fn unexpected(reply: Reply) -> Fault {
    match reply {
        Reply::Failed(reason) => Fault(reason),
        _ => Fault("the data worker answered with something else".to_owned()),
    }
}

impl Host for WebHost {
    fn recall(&self, key: &str) -> Option<String> {
        storage()?.get_item(key).ok().flatten()
    }

    fn remember(&self, key: &str, value: &str) {
        if let Some(storage) = storage() {
            let _ = storage.set_item(key, value);
        }
    }

    fn fine_pointer(&self) -> bool {
        web_sys::window().and_then(|window| window.match_media(FINE_POINTER).ok().flatten()).is_some_and(|query| query.matches())
    }

    fn pixel_ratio(&self) -> f32 {
        web_sys::window().map_or(1.0, |window| window.device_pixel_ratio() as f32).max(0.5)
    }

    fn frame(&self) -> Pending<f64> {
        let promise = Promise::new(&mut |resolve: Function, _reject: Function| {
            let scheduled = web_sys::window().map(|window| window.request_animation_frame(&resolve));

            if !matches!(scheduled, Some(Ok(_))) {
                let _ = resolve.call1(&JsValue::NULL, &JsValue::from_f64(0.0));
            }
        });

        Box::pin(async move { JsFuture::from(promise).await.ok().and_then(|value| value.as_f64()).unwrap_or(0.0) })
    }

    fn now(&self) -> f64 {
        since_load()
    }

    fn today(&self) -> (i32, u32, u32) {
        let held = js_sys::Date::new_0();

        (held.get_full_year() as i32, held.get_month() + 1, held.get_date())
    }

    fn font(&self, script: Script) -> Pending<Result<Bytes, Fault>> {
        let url = match script {
            Script::Latin => &crate::theme::LATIN,
            Script::LatinBold => &crate::theme::LATIN_BOLD,
            Script::Japanese => &crate::theme::NOTO_JP,
            Script::Korean => &crate::theme::NOTO_KR,
            Script::TraditionalChinese => &crate::theme::NOTO_TC,
            Script::Thai => &crate::theme::NOTO_TH,
            Script::Bold => &crate::theme::GAME_FONTS[crate::theme::BOLD_FONT],
            Script::Symbols => &crate::theme::GAME_FONTS[crate::theme::SYMBOL_FONT],
        }
        .to_string();

        Box::pin(async move {
            let mut waits = FONT_BACKOFF_MS.iter();

            loop {
                match font_once(&url).await {
                    Ok(bytes) => return Ok(bytes),
                    Err(fault) => {
                        let Some(&wait) = waits.next() else {
                            return Err(fault);
                        };

                        warn!("A font did not arrive, trying again in {wait} ms: {fault}");
                        pause(wait).await;
                    }
                }
            }
        })
    }

    fn download(&self, name: &str, mime: &str, bytes: Bytes) {
        deliver_file(name, mime, &bytes);
    }

    fn loop_track(&self, bytes: Bytes, mime: &str) -> Pending<bool> {
        hush();

        let mime = mime.to_owned();

        Box::pin(async move {
            let started = croon(bytes, mime).await.inspect_err(|err| warn!("The track could not be started: {}", describe(err.clone())));

            if started.is_err() {
                hush();
            }

            started.is_ok()
        })
    }

    fn hush_track(&self) {
        hush();
    }

    fn tune(&self, command: Tune) -> Pending<bool> {
        Box::pin(async move {
            let done = tuned(command).await.inspect_err(|err| warn!("The song player refused a command: {}", describe(err.clone())));

            done.is_ok()
        })
    }

    fn heard(&self) -> Option<Playhead> {
        SONG.with(|held| {
            held.borrow().as_ref().map(|(player, _)| {
                let length = player.duration();

                Playhead { at: player.current_time(), length: if length.is_finite() { length } else { 0.0 }, ended: player.ended() }
            })
        })
    }

    fn export(&self, job: ExportJob, watch: Rc<dyn Fn(ExportEvent)>) -> Result<u32, Fault> {
        exporting(&job, watch)
    }

    fn abort_export(&self, id: u32) {
        dismiss(id);
    }

    fn spare_export(&self, kept: bool) {
        SPARING.with(|sparing| sparing.set(kept));

        if kept {
            spare();
        } else {
            rest();
        }
    }

    fn films(&self) -> bool {
        film::films()
    }

    fn logged(&self) -> bool {
        crash::logged()
    }

    fn log(&self) -> Option<String> {
        crash::kept()
    }

    fn has_address_bar(&self) -> bool {
        true
    }

    fn can_copy(&self) -> bool {
        clipboard().is_some() && web_sys::window().is_some_and(|window| Reflect::has(&window, &JsValue::from_str("ClipboardItem")).unwrap_or(false))
    }

    fn copy_image(&self, png: Bytes) -> Pending<Result<(), Fault>> {
        Box::pin(async move {
            let clipboard = clipboard().ok_or_else(|| Fault("the clipboard is not available".to_owned()))?;
            let blob = blob(&png, "image/png").map_err(describe)?;
            let record = Object::new();

            Reflect::set(&record, &JsValue::from_str("image/png"), &blob).map_err(describe)?;

            let window = web_sys::window().ok_or_else(|| Fault("no window".to_owned()))?;
            let constructor: Function = Reflect::get(&window, &JsValue::from_str("ClipboardItem")).map_err(describe)?.dyn_into().map_err(describe)?;
            let item = Reflect::construct(&constructor, &Array::of1(&record)).map_err(describe)?;
            let write: Function = Reflect::get(&clipboard, &JsValue::from_str("write")).map_err(describe)?.dyn_into().map_err(describe)?;
            let promise: Promise = write.call1(&clipboard, &Array::of1(&item)).map_err(describe)?.dyn_into().map_err(describe)?;

            JsFuture::from(promise).await.map_err(describe)?;

            Ok(())
        })
    }

    fn copy_text(&self, text: String) -> Pending<Result<(), Fault>> {
        Box::pin(async move {
            let clipboard = clipboard().ok_or_else(|| Fault("the clipboard is not available".to_owned()))?;
            let write: Function = Reflect::get(&clipboard, &JsValue::from_str("writeText")).map_err(describe)?.dyn_into().map_err(describe)?;
            let promise: Promise = write.call1(&clipboard, &JsValue::from_str(&text)).map_err(describe)?.dyn_into().map_err(describe)?;

            JsFuture::from(promise).await.map_err(describe)?;

            Ok(())
        })
    }

    fn pick_file(&self, accept: &str, limit: u64) -> Pending<Result<Option<Picked>, Fault>> {
        let opened = open_picker(accept, false);

        Box::pin(async move {
            let (input, chosen) = opened?;
            let settled = JsFuture::from(chosen).await;

            input.remove();
            settled.map_err(describe)?;

            let Some(file) = input.files().and_then(|files| files.get(0)) else {
                return Ok(None);
            };
            let size = file.size() as u64;

            if size > limit {
                return Ok(Some(Picked { name: file.name(), size, bytes: None }));
            }

            let buffer = JsFuture::from(file.array_buffer()).await.map_err(describe)?;

            Ok(Some(Picked { name: file.name(), size, bytes: Some(Arc::from(Uint8Array::new(&buffer).to_vec())) }))
        })
    }

    fn pick_files(&self, accept: &str, limit: u64) -> Pending<Result<Vec<Picked>, Fault>> {
        let opened = open_picker(accept, true);

        Box::pin(async move {
            let (input, chosen) = opened?;
            let settled = JsFuture::from(chosen).await;

            input.remove();
            settled.map_err(describe)?;

            let Some(files) = input.files() else {
                return Ok(Vec::new());
            };
            let mut picked = Vec::with_capacity(files.length() as usize);

            for file in (0..files.length()).filter_map(|at| files.get(at)) {
                let size = file.size() as u64;

                if size > limit {
                    picked.push(Picked { name: file.name(), size, bytes: None });

                    continue;
                }

                let buffer = JsFuture::from(file.array_buffer()).await.map_err(describe)?;

                picked.push(Picked { name: file.name(), size, bytes: Some(Arc::from(Uint8Array::new(&buffer).to_vec())) });
            }

            Ok(picked)
        })
    }

    fn choose_file(&self, accept: &str) -> Pending<Result<Option<Chosen>, Fault>> {
        let opened = open_picker(accept, false);
        let (chosen, choices) = (Rc::clone(&self.chosen), Rc::clone(&self.choices));

        Box::pin(async move {
            let (input, settled) = opened?;
            let settled = JsFuture::from(settled).await;

            input.remove();
            settled.map_err(describe)?;

            let Some(file) = input.files().and_then(|files| files.get(0)) else {
                return Ok(None);
            };
            let token = choices.get().wrapping_add(1);
            let picked = Chosen { name: file.name(), token };

            choices.set(token);
            chosen.borrow_mut().insert(token, file);

            Ok(Some(picked))
        })
    }

    fn persist_storage(&self) {
        let Some(storage) = web_sys::window().map(|window| window.navigator().storage()) else {
            return;
        };

        wasm_bindgen_futures::spawn_local(async move {
            let asked = match storage.persist() {
                Ok(asked) => JsFuture::from(asked).await,
                Err(err) => Err(err),
            };

            match asked.map(|kept| kept.as_bool().unwrap_or(false)) {
                Ok(kept) => info!(kept, "The browser was asked to keep its storage"),
                Err(err) => warn!("The browser could not be asked to keep its storage: {:?}", err),
            }
        });
    }

    fn capture_pointer(&self, element: &str, pointer: i32) {
        let found = web_sys::window().and_then(|window| window.document()).and_then(|document| document.get_element_by_id(element));

        if let Some(found) = found
            && let Err(err) = found.set_pointer_capture(pointer)
        {
            warn!("The pointer could not be captured by {element}: {:?}", err);
        }
    }

    fn scroll_by(&self, element: &str, down: f64) {
        let found = web_sys::window().and_then(|window| window.document()).and_then(|document| document.get_element_by_id(element));

        if let Some(found) = found {
            found.set_scroll_top(found.scroll_top() + down.round() as i32);
        }
    }

    fn can_publish(&self) -> bool {
        controlled()
    }

    fn publish_image(&self, folder: &str, name: &str, png: Bytes, size: (u32, u32)) -> Pending<Result<Option<String>, Fault>> {
        let (folder, name) = (folder.to_owned(), name.to_owned());

        Box::pin(async move {
            if !controlled() {
                return Ok(None);
            }

            store_image(&folder, &name, &png, size).await.map(Some).map_err(describe)
        })
    }

    fn kept_image(&self, folder: &str, name: &str) -> Pending<Option<Kept>> {
        let path = format!("{IMAGE_ROOT}{folder}/{name}");

        Box::pin(async move {
            if !controlled() {
                return None;
            }

            kept_image(path).await.inspect_err(|err| warn!("A kept image could not be read: {:?}", err)).ok().flatten()
        })
    }

    fn prune_images(&self, keep: &str) -> Pending<()> {
        let keep = format!("{IMAGE_ROOT}{keep}/");

        Box::pin(async move {
            match prune_images(&keep).await {
                Ok(0) => {}
                Ok(dropped) => info!(dropped, "Pictures kept for another payload or language were dropped"),
                Err(err) => warn!("Old pictures could not be dropped: {:?}", err),
            }
        })
    }

    fn sleep(&self, millis: u32) -> Pending<()> {
        Box::pin(pause(i32::try_from(millis).unwrap_or(i32::MAX)))
    }

    fn surface(&self, canvas: &str, overlay: &str) -> Pending<Result<Rc<dyn Surface>, Fault>> {
        let (canvas, overlay) = (canvas.to_owned(), overlay.to_owned());

        Box::pin(async move { viewer::open(&canvas, &overlay).await.map(|surface| Rc::new(surface) as Rc<dyn Surface>) })
    }

    fn names(&self, watch: Watch) -> Pending<Result<Listing, Fault>> {
        if let Some(link) = &self.link {
            if let Some(phase) = link.phase.borrow().as_ref() {
                watch(phase.clone());
            }

            *link.watch.borrow_mut() = Some(watch);
        }

        let pending = self.call(Request::Names, None);

        Box::pin(async move {
            match pending.await? {
                Reply::Names { id, names } => {
                    info!(ms = since_load() as u32, files = names.len(), "The file names arrived");

                    Ok(Listing { id, names })
                }
                other => Err(unexpected(other)),
            }
        })
    }

    fn fetch(&self, names: Vec<Box<str>>, report: Report) -> Pending<Result<Fetched, Fault>> {
        let pending = self.call(Request::Fetch(names), Some(report));

        Box::pin(async move {
            match pending.await? {
                Reply::Files(files) => Ok(files),
                other => Err(unexpected(other)),
            }
        })
    }

    fn picture(&self, kind: Picture, name: Box<str>) -> Pending<Result<Option<Prepared>, Fault>> {
        let kind = match kind {
            Picture::CatBanner => PictureKind::CatBanner,
            Picture::EnemyBanner => PictureKind::EnemyBanner,
            Picture::Trimmed => PictureKind::Trimmed,
            Picture::Boxed(canvas) => PictureKind::Boxed(canvas),
            Picture::Cut { sheet, icon } => PictureKind::Cut { sheet, icon },
            Picture::Orb { attribute, effect, grade } => PictureKind::Orb { attribute, effect, grade },
            Picture::Backdrop(width) => PictureKind::Backdrop(width),
            Picture::Castle { variant, height } => PictureKind::Castle { variant, height },
        };
        let pending = self.call(Request::Picture { kind, name }, None);

        Box::pin(async move {
            match pending.await? {
                Reply::Picture(prepared) => Ok(prepared.map(|held| Prepared { width: held.width, height: held.height, png: Arc::from(held.png) })),
                other => Err(unexpected(other)),
            }
        })
    }

    fn warm(&self, names: Vec<Box<str>>) -> Pending<()> {
        let pending = self.call(Request::Warm(names), None);

        Box::pin(async move {
            let _ = pending.await;
        })
    }

    fn rig(&self, png: Box<str>, cut: Box<str>, model: Box<str>) -> Pending<Result<Option<RigParts>, Fault>> {
        let pending = self.call(Request::Rig { png, cut, model }, None);

        Box::pin(async move {
            match pending.await? {
                Reply::Rig(wire) => Ok(wire.and_then(assemble)),
                other => Err(unexpected(other)),
            }
        })
    }

    fn cats(&self, config: ScannerConfig, report: Report) -> Pending<Result<Vec<CatEntry>, Fault>> {
        let pending = self.call(Request::Cats(config), Some(report));

        Box::pin(async move {
            match pending.await? {
                Reply::Cats(cats) => Ok(Rc::unwrap_or_clone(cats)),
                other => Err(unexpected(other)),
            }
        })
    }

    fn mods(&self, command: ModCommand, report: Report) -> Pending<Result<ModState, Fault>> {
        let attachment = match &command {
            ModCommand::Upload { file, .. } => self.chosen.borrow_mut().remove(file).map(JsValue::from),
            _ => None,
        };
        let pending = self.call_with(Request::Mods(command), Some(report), attachment);

        Box::pin(async move {
            match pending.await? {
                Reply::Mods(state) => Ok(state),
                other => Err(unexpected(other)),
            }
        })
    }

    fn edit(&self, command: EditCommand, report: Report) -> Pending<Result<EditState, Fault>> {
        let attachment = match &command {
            EditCommand::Merge { file } | EditCommand::Upload { file, .. } | EditCommand::Bcu(BcuCommand::Open { file, .. }) => self.chosen.borrow_mut().remove(file).map(JsValue::from),
            _ => None,
        };
        let pending = self.call_with(Request::Edit(command), Some(report), attachment);

        Box::pin(async move {
            match pending.await? {
                Reply::Edit(state) => Ok(*state),
                other => Err(unexpected(other)),
            }
        })
    }

    fn studio(&self, command: StudioCommand) -> Pending<Result<StudioShelf, Fault>> {
        let pending = self.call(Request::Studio(command), None);

        Box::pin(async move {
            match pending.await? {
                Reply::Studio(shelf) => Ok(shelf),
                other => Err(unexpected(other)),
            }
        })
    }

    fn enemies(&self, config: ScannerConfig, report: Report) -> Pending<Result<Vec<EnemyEntry>, Fault>> {
        let pending = self.call(Request::Enemies(config), Some(report));

        Box::pin(async move {
            match pending.await? {
                Reply::Enemies(enemies) => Ok(Rc::unwrap_or_clone(enemies)),
                other => Err(unexpected(other)),
            }
        })
    }

    fn stages(&self, config: ScannerConfig, report: Report) -> Pending<Result<StageBundle, Fault>> {
        let pending = self.call(Request::Stages(config), Some(report));

        Box::pin(async move {
            match pending.await? {
                Reply::Stages(bundle) => Ok(Rc::unwrap_or_clone(bundle)),
                other => Err(unexpected(other)),
            }
        })
    }

    fn battle(&self, command: BattleCommand) {
        let Some(link) = &self.link else {
            return;
        };

        match command {
            BattleCommand::ExportVideo(filming) => film::start(*filming, wiring(link)),
            BattleCommand::AbortVideo => film::abort(),
            BattleCommand::Prepare { fonts } => {
                let origin = web_sys::window().and_then(|window| window.location().origin().ok()).unwrap_or_default();
                let fonts = fonts.into_iter().map(|font| if font.starts_with('/') { format!("{origin}{font}").into_boxed_str() } else { font }).collect();

                post_battle(link, BattleCommand::Prepare { fonts });
            }
            command => post_battle(link, command),
        }
    }

    fn can_film(&self) -> bool {
        film::supported()
    }

    fn fullscreen(&self) -> bool {
        fullscreen_now()
    }

    fn screen_angle(&self) -> u16 {
        angle_now()
    }

    fn screen_angle_watch(&self, watch: Box<dyn Fn(u16)>) {
        *self.angle.borrow_mut() = Some(watch);
    }

    fn set_fullscreen(&self, on: bool) -> Result<(), Fault> {
        let document = document().ok_or_else(|| Fault("no document".to_owned()))?;

        if !on {
            document.exit_fullscreen();

            return Ok(());
        }

        document.document_element().ok_or_else(|| Fault("the page has no root element".to_owned()))?.request_fullscreen().map_err(describe)
    }

    fn fullscreen_watch(&self, watch: Box<dyn Fn(bool)>) {
        *self.fullscreen.borrow_mut() = Some(watch);
    }

    fn outdated_watch(&self, watch: Box<dyn Fn()>) {
        let Some(link) = &self.link else {
            return;
        };

        if link.outdated.get() {
            watch();
        }

        *link.outdated_watch.borrow_mut() = Some(watch);
    }

    fn reload(&self) {
        if let Some(window) = web_sys::window()
            && let Err(err) = window.location().reload()
        {
            warn!("The page could not be reloaded: {:?}", err);
        }
    }

    fn file_check(&self, seconds: Option<u32>) {
        if let Err(fault) = self.tell(Request::Recheck(seconds), "the file check interval could not be encoded") {
            warn!("The file check interval could not be posted: {fault}");
        }
    }

    fn scan_ahead(&self, config: ScannerConfig) {
        if let Err(fault) = self.tell(Request::Ahead(config), "the scan settings could not be encoded") {
            warn!("The lists could not be asked for ahead of their pages: {fault}");
        }
    }

    fn battle_watch(&self, watch: BattleWatch) {
        if let Some(link) = &self.link {
            *link.battle_watch.borrow_mut() = Some(watch);
        }
    }

    fn battle_canvas(&self, canvas: &str) {
        let Some(link) = &self.link else {
            return;
        };

        if canvas.is_empty() {
            link.screen.borrow_mut().detach();

            return;
        }

        Screen::attach(&link.screen, canvas);

        let presenter = Rc::clone(link);

        link.screen.borrow_mut().on_painted(Box::new(move || {
            if matches!(presenter.standing.get(), BattlePhase::Covering | BattlePhase::Loading | BattlePhase::Leaving) {
                post_battle(&presenter, BattleCommand::Presented);
            }
        }));

        if !link.painting.replace(true) {
            paint_loop(Rc::clone(link));
        }
    }

    fn battle_display(&self, scale: f32, padded: bool) {
        if let Some(link) = &self.link {
            link.screen.borrow_mut().display(scale, padded);
        }
    }
}

fn open_picker(accept: &str, many: bool) -> Result<(HtmlInputElement, Promise), Fault> {
    let document = web_sys::window().and_then(|window| window.document()).ok_or_else(|| Fault("no document".to_owned()))?;
    let body = document.body().ok_or_else(|| Fault("the page has no body".to_owned()))?;
    let input: HtmlInputElement = document.create_element("input").map_err(describe)?.dyn_into().map_err(|element: web_sys::Element| describe(element.into()))?;

    input.set_type("file");
    input.set_accept(accept);
    input.set_multiple(many);
    input.set_attribute("style", "display: none").map_err(describe)?;
    body.append_child(&input).map_err(describe)?;

    let chosen = Promise::new(&mut |resolve: Function, _reject: Function| {
        input.set_onchange(Some(&resolve));

        if let Err(err) = input.add_event_listener_with_callback("cancel", &resolve) {
            warn!("The file picker cannot report a cancel: {:?}", err);
        }
    });

    input.click();

    Ok((input, chosen))
}

fn wiring(link: &Rc<Link>) -> film::Wiring {
    let (sender, teller) = (Rc::clone(link), Rc::clone(link));

    film::Wiring {
        send: Box::new(move |command| post_battle(&sender, command)),
        tell: Box::new(move |event| {
            if let Some(watch) = teller.battle_watch.borrow().as_ref() {
                watch(event);
            }
        }),
        save: Box::new(|name, bytes| deliver_file(if name.is_empty() { film::FILE_NAME } else { name }, film::MIME, &bytes)),
    }
}

fn deliver_blob(name: &str, bundle: Blob) {
    let name = name.to_owned();

    if controlled() {
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(err) = attach(&name, |init| Response::new_with_opt_blob_and_init(Some(&bundle), init)).await {
                error!("The download of {name} could not be started: {:?}", err);
            }
        });

        return;
    }

    if let Err(err) = save_blob(&name, &bundle) {
        error!("The download of {name} could not be started: {:?}", err);
    }
}

fn deliver_file(name: &str, mime: &str, bytes: &[u8]) {
    let name = name.to_owned();

    if controlled() {
        let bytes = bytes.to_vec();

        wasm_bindgen_futures::spawn_local(async move {
            if let Err(err) = save_attachment(&name, &bytes).await {
                error!("The download of {name} could not be started: {:?}", err);
            }
        });

        return;
    }

    if let Err(err) = save(&name, mime, bytes) {
        error!("The download of {name} could not be started: {:?}", err);
    }
}

fn post_battle(link: &Rc<Link>, command: BattleCommand) {
    let id = link.next.get();

    link.next.set(id.wrapping_add(1).max(HELLO + 1));

    let posted = protocol::encode(&Call { id, request: Request::Battle(command) })
        .ok_or_else(|| Fault("the battle command could not be encoded".to_owned()))
        .and_then(|bytes| link.post(Uint8Array::from(&bytes[..]).buffer(), None));

    if let Err(fault) = posted {
        warn!("A battle command could not be posted: {fault}");
    }
}

fn paint_loop(link: Rc<Link>) {
    let frame = Rc::new(RefCell::new(None::<Closure<dyn FnMut(f64)>>));
    let hook = Rc::clone(&frame);
    let closure = Closure::<dyn FnMut(f64)>::new(move |_: f64| {
        battle::settle_audio(&link.screen);

        if Screen::revive(&link.screen) {
            post_battle(&link, BattleCommand::Resend);
        }

        link.screen.borrow_mut().draw();

        let again = link.screen.borrow().attached();

        if again {
            if let (Some(window), Some(closure)) = (web_sys::window(), hook.borrow().as_ref()) {
                let _ = window.request_animation_frame(closure.as_ref().unchecked_ref());
            }
        } else {
            link.painting.set(false);
            hook.borrow_mut().take();
        }
    });

    if let Some(window) = web_sys::window() {
        let _ = window.request_animation_frame(closure.as_ref().unchecked_ref());
    }

    *frame.borrow_mut() = Some(closure);
}
