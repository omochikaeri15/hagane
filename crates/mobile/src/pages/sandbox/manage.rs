use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use tracing::{error, info};

use emulator::runtime::{CASTLE_PART, VERSION};
use foundry::common::files::formats::{self, SpriteSheet};
use foundry::domains::sandbox::config::Config;
use foundry::domains::sandbox::loadout::{self as sheet, Sources};
use foundry::domains::sandbox::{Roster, mount_of};
use foundry::domains::settings::Settings;
use foundry::systems::loadout::{self, Format};
use foundry::systems::statblock::{self, LineupSheet, PageFonts};

use crate::pages::Context;
use crate::pages::detail::IMG015;
use crate::{AppWindow, ManageFace, Sandbox, Tone, bridge, delivery, picker, platform};

use super::{Shared, battle, config, jailbreak, lineup, parts, refresh, replay};

const FORMATS: [Format; 3] = [Format::Image, Format::Yaml, Format::WikiText];
const IMPORT_TYPES: [&str; 3] = ["yaml", "wikitext", "png"];
const PICK_TITLE: &str = "Select Lineup";
const FILE_LABEL: &str = "File";
const PASTE_LABEL: &str = "Paste";
const GENERATE_LABEL: &str = "Generate";
const UNREADY: &str = "The cats are still loading";
const EXPORTING: &str = "Exporting...";
const EXPORTED: &str = "Exported!";
const IMPORTED: &str = "Imported!";
const FAILED: &str = "Failed!";
const FEEDBACK_MS: u64 = 2000;

#[derive(Clone, Copy)]
enum Slot {
    Export(usize),
    File,
    Paste,
    Replay,
}

fn idle(slot: Slot) -> &'static str {
    match slot {
        Slot::Export(index) => FORMATS.get(index).map_or("", |format| format.label()),
        Slot::File => FILE_LABEL,
        Slot::Paste => PASTE_LABEL,
        Slot::Replay => GENERATE_LABEL,
    }
}

fn face(ui: &AppWindow, slot: Slot, label: &str, tone: Tone) {
    let sandbox = ui.global::<Sandbox>();
    let shown = ManageFace { label: label.into(), tone };

    match slot {
        Slot::Export(index) => sandbox.get_manage_exports().set_row_data(index, shown),
        Slot::File => sandbox.set_manage_file(shown),
        Slot::Paste => sandbox.set_manage_paste(shown),
        Slot::Replay => sandbox.set_share(shown),
    }
}

fn resting(ui: &AppWindow, slot: Slot) -> bool {
    let sandbox = ui.global::<Sandbox>();
    let tone = match slot {
        Slot::Export(index) => sandbox.get_manage_exports().row_data(index).map(|held| held.tone),
        Slot::File => Some(sandbox.get_manage_file().tone),
        Slot::Paste => Some(sandbox.get_manage_paste().tone),
        Slot::Replay => Some(sandbox.get_share().tone),
    };

    tone == Some(Tone::Primary)
}

fn settle(ui: &AppWindow, context: &Rc<Context>, slot: Slot, done: Option<&str>) {
    match done {
        Some(label) => face(ui, slot, label, Tone::StatusSuccess),
        None => face(ui, slot, FAILED, Tone::StatusDanger),
    }

    let weak = ui.as_weak();
    let timer = Timer::default();

    timer.start(TimerMode::SingleShot, Duration::from_millis(FEEDBACK_MS), move || {
        if let Some(ui) = weak.upgrade() {
            face(&ui, slot, idle(slot), Tone::Primary);
        }
    });
    context.keep_timer(timer);
}

fn sourced<T>(state: &Shared, context: &Rc<Context>, run: impl FnOnce(&Sources<'_>, &Settings) -> T) -> Option<T> {
    let config = state.borrow().saved().config.clone();

    sourced_from(state, context, &config, VERSION, run)
}

fn sourced_from<T>(state: &Shared, context: &Rc<Context>, config: &Config, version: &str, run: impl FnOnce(&Sources<'_>, &Settings) -> T) -> Option<T> {
    let parts = parts(state, context);
    let globals = context.globals()?;
    let vault = context.engine.vault();
    let cats = state.borrow().cats.clone()?;
    let settings = context.state.settings();
    let sources = Sources { cats: &cats, config, parts: &parts, treasures: &globals.catalog, global: globals.context(&vault), version };

    Some(run(&sources, &settings))
}

fn finish(ui: &AppWindow, context: &Rc<Context>, slot: Slot, outcome: Result<(), String>) {
    if let Err(reason) = &outcome {
        error!("The lineup could not be exported: {reason}");
    }

    settle(ui, context, slot, outcome.is_ok().then_some(EXPORTED));

    if outcome.is_ok() {
        delivery::announce(ui, context);
    }
}

fn draw(ui: &AppWindow, context: &Rc<Context>, slot: Slot, data: Option<LineupSheet>) {
    let Some(data) = data else {
        return finish(ui, context, slot, Err(UNREADY.to_owned()));
    };

    let vault = context.engine.vault();
    let layers: Vec<SpriteSheet> = context.images.sheets(&vault, IMG015).iter().cloned().collect();
    let items = formats::sheets(&vault.vfs, sheet::ITEM_SHEET);
    let priority = context.state.settings().general.language_priority.clone();
    let ctx = Rc::clone(context);

    face(ui, slot, EXPORTING, Tone::StatusWarning);
    bridge::offload(
        ui,
        "lineup",
        move || {
            let image = statblock::build_lineup_image(&priority, &layers, &items, &data, &PageFonts::embedded())?;
            let bytes = statblock::lineup_png(&image, &data)?;
            let file = loadout::named_file(&data.name, Format::Image).ok_or("The lineup image has no file name")?;

            loadout::save_bytes(&bytes, &file).map(|_| ())
        },
        move |ui, outcome: Result<(), String>| finish(ui, &ctx, slot, outcome),
    );
}

fn export(ui: &AppWindow, state: &Shared, context: &Rc<Context>, index: usize) {
    let slot = Slot::Export(index);

    let Some(format) = FORMATS.get(index).copied().filter(|_| resting(ui, slot)) else {
        return;
    };

    let Some(lineup) = state.borrow().saved().roster.current().cloned() else {
        return;
    };

    if format == Format::Image {
        return draw(ui, context, slot, sourced(state, context, |sources, _| sheet::picture(&lineup, sources)));
    }

    let written = sourced(state, context, |sources, _| {
        let written = sheet::lineup(&lineup, sources, format);

        Some((loadout::lineup_text(&written, format)?, loadout::lineup_file_name(&written, format)?))
    });
    let outcome = written.flatten().ok_or_else(|| UNREADY.to_owned()).and_then(|(body, file)| loadout::save(&body, &file).map(|_| ()));

    finish(ui, context, slot, outcome);
}

fn share(ui: &AppWindow, state: &Shared, context: &Rc<Context>) {
    if !resting(ui, Slot::Replay) {
        return;
    }

    let format = FORMATS.get(usize::from(context.memory.get().replay_export_format)).copied().unwrap_or_default();
    let recorded = {
        let held = state.borrow();

        held.cats.as_ref().zip(replay::recorded(&held)).map(|(cats, (save, name))| {
            let version = if save.version.is_empty() { VERSION.to_owned() } else { save.version.clone() };

            (sheet::recorded(&save.setup, cats, &name, CASTLE_PART), version)
        })
    };
    let Some(((lineup, config), version)) = recorded else {
        return finish(ui, context, Slot::Replay, Err(UNREADY.to_owned()));
    };

    if format == Format::Image {
        return draw(ui, context, Slot::Replay, sourced_from(state, context, &config, &version, |sources, _| sheet::picture(&lineup, sources)));
    }

    let written = sourced_from(state, context, &config, &version, |sources, _| {
        let written = sheet::lineup(&lineup, sources, format);

        Some((loadout::lineup_text(&written, format)?, loadout::lineup_file_name(&written, format)?))
    });
    let outcome = written.flatten().ok_or_else(|| UNREADY.to_owned()).and_then(|(body, file)| loadout::save(&body, &file).map(|_| ()));

    finish(ui, context, Slot::Replay, outcome);
}

fn adopt(ui: &AppWindow, state: &Shared, context: &Rc<Context>, slot: Slot, text: Option<String>) {
    let imported = text.and_then(|text| sourced(state, context, |sources, settings| sheet::import(&text, sources, settings)).flatten());

    let Some(imported) = imported else {
        error!("Nothing read as a lineup, so nothing was imported");

        return settle(ui, context, slot, None);
    };

    info!(name = %imported.lineup.name, cats = imported.lineup.slots.len(), base = imported.config.is_some(), "Imported a lineup");

    let mount = mount_of(&context.engine.vault().vfs);

    state.borrow().store.update(|saved| {
        saved.roster.adopt(imported.lineup);
        saved.roster.remember(&mount);

        if let Some(config) = imported.config {
            saved.config = config;
        }
    });
    state.borrow_mut().deleting = false;
    battle::retune(state);
    refresh(ui, state, context);
    config::restate(ui, context);
    settle(ui, context, slot, Some(IMPORTED));
}

pub fn wire(window: &AppWindow, state: &Shared, context: &Rc<Context>) {
    let sandbox = window.global::<Sandbox>();
    let on = |state: &Shared, context: &Rc<Context>, window: &AppWindow| (Rc::clone(state), Rc::clone(context), window.as_weak());
    let faces: Vec<ManageFace> = FORMATS.iter().map(|format| ManageFace { label: format.label().into(), tone: Tone::Primary }).collect();

    sandbox.set_can_paste(platform::PASTE);
    sandbox.set_manage_exports(ModelRc::new(VecModel::from(faces)));
    sandbox.set_share_format(i32::from(context.memory.get().replay_export_format));

    let ctx = Rc::clone(context);
    sandbox.on_share_format_set(move |index| {
        let picked = u8::try_from(index).ok().filter(|index| usize::from(*index) < FORMATS.len()).unwrap_or(0);

        ctx.memory.update(|held| held.replay_export_format = picked);
    });

    let (held, ctx, weak) = on(state, context, window);
    sandbox.on_share_generate(move || {
        if let Some(ui) = weak.upgrade() {
            share(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(state, context, window);
    sandbox.on_lineup_duplicate(move || {
        if jailbreak::editing(&held) {
            return;
        }

        lineup::edit(&held, &ctx, Roster::duplicate);
        held.borrow_mut().deleting = false;

        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &held, &ctx);
        }
    });

    let (held, ctx, weak) = on(state, context, window);
    sandbox.on_manage_export(move |index| {
        if let (Some(ui), Ok(index)) = (weak.upgrade(), usize::try_from(index)) {
            export(&ui, &held, &ctx, index);
        }
    });

    let (held, ctx, weak) = on(state, context, window);
    sandbox.on_manage_import(move || {
        let Some(ui) = weak.upgrade().filter(|ui| resting(ui, Slot::File)) else {
            return;
        };
        let held = Rc::clone(&held);

        picker::open(&ui, &ctx, PICK_TITLE, &IMPORT_TYPES, Box::new(move |ui, ctx, path| {
            let read = std::fs::read(&path).inspect_err(|err| error!("The lineup file {} could not be read: {err}", path.display()));

            adopt(ui, &held, ctx, Slot::File, read.ok().and_then(|bytes| loadout::text_of(&bytes)));
        }));
    });

    let (held, ctx, weak) = on(state, context, window);
    sandbox.on_manage_pasted(move || {
        let Some(ui) = weak.upgrade().filter(|ui| resting(ui, Slot::Paste)) else {
            return;
        };
        let pasted = platform::clipboard_text().inspect_err(|err| error!("The clipboard could not be read: {err}"));

        adopt(&ui, &held, &ctx, Slot::Paste, pasted.ok().flatten());
    });
}
