use std::cell::Cell;
use std::fmt::{Debug, Write};
use std::panic::{self, PanicHookInfo};

use js_sys::{Function, Object, Reflect};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Registry;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_wasm::{WASMLayer, WASMLayerConfigBuilder};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::DedicatedWorkerGlobalScope;

use foundry::domains::sandbox::snag;

use crate::bridge;
use crate::theme::{self, AppTheme};

pub(crate) const KEEPER: &str = "haganeCrash";
pub(crate) const ARM: &str = "arm";
pub(crate) const NOTE: &str = "note";
pub(crate) const LOG: &str = "log";
pub(crate) const RAISE: &str = "raise";
pub(crate) const FIELDS: [&str; 11] = ["title", "body", "logless", "restore", "report", "reload", "file", "head", "prefix", "theme", "logged"];
const TITLE: &str = "Hagane Crashed!";
const BODY: &str = "If you would like to report this crash, please click the \"Report\" button below and attach the downloaded file to a repository issue.";
const RESTORE: &str = "Refresh the page to restore Hagane to a usable state.";
const FILE: &str = "hagane-crash.txt";
const RELOAD: &str = "Reload";
const MESSAGE: &str = "message";
const WEB: &str = "Web";

thread_local! {
    static LOGGED: Cell<bool> = const { Cell::new(false) };
}

struct Journal(fn(&str));

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let _ = match field.name() {
            MESSAGE => write!(self.0, " {value:?}"),
            name => write!(self.0, " {name}={value:?}"),
        };
    }
}

fn ask(method: &str, argument: &JsValue) -> Option<JsValue> {
    let keeper = Reflect::get(&js_sys::global(), &JsValue::from_str(KEEPER)).ok()?;
    let method = Reflect::get(&keeper, &JsValue::from_str(method)).and_then(JsCast::dyn_into::<Function>).ok()?;

    method.call1(&keeper, argument).ok()
}

fn tell(method: &str, argument: &JsValue) {
    let _ = ask(method, argument);
}

impl<S: Subscriber> Layer<S> for Journal {
    fn on_event(&self, event: &Event<'_>, _context: Context<'_, S>) {
        let meta = event.metadata();

        if *meta.level() > Level::INFO {
            return;
        }

        let mut line = Line(format!("{} {}:", meta.level(), meta.target()));

        event.record(&mut line);
        (self.0)(&line.0);
    }
}

pub(crate) fn note(line: &str) {
    tell(NOTE, &JsValue::from_str(&format!("{:>9} {line}", bridge::since_load() as u64)));
}

fn relay(line: &str) {
    if let Ok(scope) = js_sys::global().dyn_into::<DedicatedWorkerGlobalScope>() {
        let _ = scope.post_message(&JsValue::from_str(line));
    }
}

pub(crate) fn kept() -> Option<String> {
    ask(LOG, &JsValue::UNDEFINED)?.as_string()
}

pub(crate) fn logged() -> bool {
    LOGGED.with(Cell::get)
}

fn settings() -> [JsValue; 11] {
    let text = JsValue::from_str;

    [
        text(TITLE),
        text(BODY),
        text(snag::LOGLESS),
        text(RESTORE),
        text(snag::REPORT),
        text(RELOAD),
        text(FILE),
        text(&format!("Hagane {} on {WEB}", foundry::VERSION)),
        text(theme::CLASS_PREFIX),
        text(&AppTheme::default().class()),
        JsValue::from_bool(logged()),
    ]
}

fn arm() {
    let config = Object::new();

    for (field, value) in FIELDS.into_iter().zip(settings()) {
        let _ = Reflect::set(&config, &JsValue::from_str(field), &value);
    }

    tell(ARM, &config);
}

pub(crate) fn journal(level: Level) {
    let console = WASMLayer::new(WASMLayerConfigBuilder::new().set_max_level(level).build());

    if tracing::subscriber::set_global_default(Registry::default().with(console).with(Journal(note))).is_ok() {
        LOGGED.with(|logged| logged.set(true));
        arm();
    }
}

pub(crate) fn journal_worker() {
    let console = WASMLayer::new(WASMLayerConfigBuilder::new().set_report_logs_in_timings(false).build());
    let _ = tracing::subscriber::set_global_default(Registry::default().with(console).with(Journal(relay)));
}

fn crashed(info: &PanicHookInfo<'_>) {
    console_error_panic_hook::hook(info);
    tell(RAISE, &JsValue::from_str(&info.to_string()));
}

pub(crate) fn watch() {
    console_error_panic_hook::set_once();
    panic::set_hook(Box::new(crashed));
    arm();
}
