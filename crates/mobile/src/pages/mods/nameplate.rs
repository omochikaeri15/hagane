use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use image::RgbaImage;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};
use tracing::warn;

use foundry::systems::editor::nameplate;
use foundry::systems::editor::{Art, Pane, Pick};

use crate::pages::Context;
use crate::{AppWindow, DialogKind, Nameplate, Shell, Tone, bridge};

pub(super) use foundry::systems::editor::nameplate::Kind;

const GENERATE_LABEL: &str = "Generate";
const CONFIRM_LABEL: &str = "Continue?";
const DONE_LABEL: &str = "Generated!";
const FAILED: &str = "The nameplate could not be created";
const CONFIRM_MS: u64 = 3000;
const DONE_MS: u64 = 2000;

pub(super) struct Plan {
    pub(super) kind: Kind,
    pub(super) file: String,
    pub(super) target: String,
    pub(super) title: String,
    pub(super) name: String,
}

#[derive(Default)]
pub(super) struct State {
    plan: Option<Plan>,
    text: String,
    plate: Option<RgbaImage>,
    confirming: bool,
    done: bool,
    busy: bool,
    timer: Timer,
}

pub(super) type Shared = Rc<RefCell<State>>;

pub(super) fn kind(pick: &Pick) -> Option<Kind> {
    match pick.pane {
        Pane::Artwork(Art::MapBanner) => Some(Kind::Map),
        Pane::Artwork(Art::StageBanner) => Some(Kind::Stage),
        _ => None,
    }
}

pub(super) fn wire(window: &AppWindow, context: &Rc<Context>) -> Shared {
    let state: Shared = Rc::new(RefCell::new(State::default()));
    let plates = window.global::<Nameplate>();

    let (held, weak) = (Rc::clone(&state), window.as_weak());
    plates.on_typed(move |value, composing| {
        if let Some(ui) = weak.upgrade() {
            typed(&ui, &held, &value, composing);
        }
    });

    let (held, ctx, weak) = (Rc::clone(&state), Rc::clone(context), window.as_weak());
    plates.on_generate(move || {
        if let Some(ui) = weak.upgrade() {
            generate(&ui, &held, &ctx);
        }
    });

    let held = Rc::clone(&state);
    plates.on_closed(move || {
        *held.borrow_mut() = State::default();
    });

    state
}

pub(super) fn open(ui: &AppWindow, state: &Shared, plan: Plan) {
    let plates = ui.global::<Nameplate>();
    let name = plan.name.clone();

    plates.set_title(plan.title.as_str().into());
    *state.borrow_mut() = State { plan: Some(plan), ..State::default() };

    typed(ui, state, &name, false);
    plates.set_open(true);
    ui.global::<Shell>().invoke_summon(DialogKind::Nameplate);
}

pub(super) fn shut(ui: &AppWindow, state: &Shared) {
    if state.borrow().plan.is_none() {
        return;
    }

    *state.borrow_mut() = State::default();
    ui.global::<Nameplate>().set_open(false);
}

fn typed(ui: &AppWindow, state: &Shared, value: &str, composing: bool) {
    let kept = {
        let mut held = state.borrow_mut();

        let Some(kind) = held.plan.as_ref().map(|plan| plan.kind) else {
            return;
        };

        let kept = nameplate::accepted(kind, value);

        if kept != held.text || held.plate.is_none() {
            held.plate = nameplate::draw(kind, &kept);
            held.text.clone_from(&kept);
            held.confirming = false;
            held.done = false;
            held.timer.stop();
        }

        kept
    };

    let plates = ui.global::<Nameplate>();

    if !composing && kept != value {
        plates.set_text(kept.as_str().into());
    }

    if let Some(plate) = state.borrow().plate.as_ref() {
        plates.set_plate(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(plate.as_raw(), plate.width(), plate.height())));
    }

    present(ui, state);
}

fn present(ui: &AppWindow, state: &Shared) {
    let held = state.borrow();
    let plates = ui.global::<Nameplate>();

    let (label, tone) = match (held.confirming, held.done) {
        (true, _) => (CONFIRM_LABEL, Tone::Danger),
        (false, true) => (DONE_LABEL, Tone::Success),
        (false, false) => (GENERATE_LABEL, Tone::Primary),
    };

    plates.set_drawn(held.plate.is_some());
    plates.set_label(label.into());
    plates.set_tone(tone);
}

fn lapse(ui: &AppWindow, state: &Shared, wait: u64) {
    let (landing, weak) = (Rc::clone(state), ui.as_weak());

    state.borrow().timer.start(TimerMode::SingleShot, Duration::from_millis(wait), move || {
        {
            let mut held = landing.borrow_mut();

            held.confirming = false;
            held.done = false;
        }

        if let Some(ui) = weak.upgrade() {
            present(&ui, &landing);
        }
    });
}

fn generate(ui: &AppWindow, state: &Shared, context: &Rc<Context>) {
    let vault = context.engine.vault();

    let (plate, kind, file, target) = {
        let mut held = state.borrow_mut();

        let Some((plate, plan)) = held.plate.clone().zip(held.plan.as_ref()).filter(|_| !held.busy) else {
            return;
        };

        let (kind, file, target) = (plan.kind, plan.file.clone(), plan.target.clone());

        if context.engine.mounted().as_deref() != Some(target.as_str()) {
            drop(held);
            shut(ui, state);

            return;
        }

        if vault.vfs.rooted(&target, &file).is_some() && !std::mem::replace(&mut held.confirming, false) {
            held.confirming = true;
            held.done = false;
            drop(held);
            lapse(ui, state, CONFIRM_MS);
            present(ui, state);

            return;
        }

        held.timer.stop();
        held.busy = true;

        (plate, kind, file, target)
    };

    present(ui, state);

    let lone = nameplate::lone(&vault.vfs, kind, &file);
    let (landing, ctx) = (Rc::clone(state), Rc::clone(context));
    let (name, mount) = (file.clone(), target.clone());

    bridge::offload(
        ui,
        "nameplate_write",
        move || {
            let bytes = nameplate::encode(&plate)?;

            nameplate::save(Some(&target), &file, None, &bytes, lone)
        },
        move |ui, placed| {
            landing.borrow_mut().busy = false;

            let Some(placed) = placed else {
                warn!(file = name, "The nameplate could not be created from the text");
                ctx.toast(ui, FAILED, true);
                present(ui, &landing);

                return;
            };

            nameplate::index(&ctx.engine.vault().vfs, &mount, &placed);
            ctx.changed(ui, &name);

            landing.borrow_mut().done = true;
            lapse(ui, &landing, DONE_MS);
            present(ui, &landing);
        },
    );
}
