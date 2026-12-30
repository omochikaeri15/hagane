use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;

use dioxus::prelude::*;
use image::{ImageFormat, RgbaImage};
use tracing::error;

use foundry::Source;
use foundry::common::files::formats::SpriteSheet;
use foundry::systems::loadout::{self, Export, Format};
use foundry::systems::statblock::{self, DetailsData, Fonts, GraphData, LineupSheet, PageFonts, StageFonts, StageSheet, StatblockData, TalentsData};

use crate::platform::{Bytes, Fault, Platform, Script};
use crate::systems::library::Library;

const FEEDBACK_MS: u32 = 2000;
const ARRIVAL_POLL_MS: u32 = 50;
const ARRIVAL_LIMIT_MS: u32 = 10_000;
const IMAGE_MIME: &str = "image/png";
const TEXT_MIME: &str = "text/plain";
const GENERATE_LABEL: &str = "Generate";
const COPY_LABEL: &str = "Copy Image";
const DEAD_CLASS: &str = "btn export-btn dead";
const ARRIVAL_ROUNDS: usize = 3;

pub(crate) struct Statblock {
    pub(crate) data: StatblockData,
    pub(crate) sheets: Rc<Vec<SpriteSheet>>,
    pub(crate) priority: Vec<String>,
}

pub(crate) struct Written {
    pub(crate) body: String,
    pub(crate) file: String,
}

pub(crate) enum Shot {
    Stats(Box<Statblock>),
    Talents { data: TalentsData, sheets: Rc<Vec<SpriteSheet>>, coins: Rc<Vec<SpriteSheet>>, priority: Vec<String> },
    Details { data: DetailsData, priority: Vec<String> },
    Graph { data: GraphData, sheets: Rc<Vec<SpriteSheet>>, priority: Vec<String> },
}

impl Shot {
    fn file_name(&self) -> String {
        match self {
            Shot::Stats(held) => file_name(&held.data),
            Shot::Talents { data, .. } => data.file_name(),
            Shot::Details { data, .. } => data.file_name(),
            Shot::Graph { data, .. } => data.file_name(),
        }
    }

    fn pictures(&self) -> Vec<&Source> {
        match self {
            Shot::Stats(held) => held.data.icon.iter().collect(),
            Shot::Talents { data, .. } => data.head.icon.iter().chain(data.cards.iter().filter_map(|card| card.plate.as_ref())).collect(),
            Shot::Details { data, .. } => {
                let evolved = data.evolve.iter().flat_map(|held| held.items.iter().filter_map(|item| item.icon.as_ref()).chain(held.cost.iter().filter_map(|cost| cost.icon.as_ref())));
                let seated = data.combos.iter().flat_map(|combo| combo.seats.iter().filter_map(|seat| seat.icon.as_ref()));

                data.head.icon.iter().chain(evolved).chain(seated).collect()
            }
            Shot::Graph { data, .. } => data.head.icon.iter().collect(),
        }
    }

    fn bold(&self) -> bool {
        !matches!(self, Shot::Stats(_))
    }

    fn draw(&self, fonts: Fonts<'_>, bold: &[u8]) -> Result<RgbaImage, String> {
        match self {
            Shot::Stats(held) => statblock::build_statblock_image(&held.priority, &held.sheets, held.data.clone(), &fonts),
            Shot::Talents { data, sheets, coins, priority } => statblock::build_talents_image(priority, sheets, coins, data, &PageFonts { text: fonts, bold }),
            Shot::Details { data, priority } => statblock::build_details_image(priority, data, &PageFonts { text: fonts, bold }),
            Shot::Graph { data, sheets, priority } => statblock::build_graph_image(priority, sheets, data, &PageFonts { text: fonts, bold }),
        }
    }
}

struct FontSet {
    latin: Bytes,
    strong: Bytes,
    jp: Bytes,
    kr: Bytes,
    tc: Bytes,
    th: Bytes,
}

struct StageSet {
    bold: Bytes,
    symbols: Bytes,
}

impl FontSet {
    fn fonts(&self) -> Fonts<'_> {
        let strong = Fonts { latin: &self.strong, jp: &self.jp, kr: &self.kr, tc: &self.tc, th: &self.th, strong: None };

        Fonts { latin: &self.latin, jp: &self.jp, kr: &self.kr, tc: &self.tc, th: &self.th, strong: Some(Box::new(strong)) }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Typefaces(Rc<RefCell<Option<Rc<FontSet>>>>, Rc<RefCell<Option<Rc<StageSet>>>>);

pub(crate) fn provide() -> Typefaces {
    use_context_provider(Typefaces::default)
}

async fn fonts(platform: &Platform, typefaces: &Typefaces) -> Result<Rc<FontSet>, Fault> {
    if let Some(held) = typefaces.0.borrow().as_ref() {
        return Ok(Rc::clone(held));
    }

    let host = platform.host();
    let set = Rc::new(FontSet { latin: host.font(Script::Latin).await?, strong: host.font(Script::LatinBold).await?, jp: host.font(Script::Japanese).await?, kr: host.font(Script::Korean).await?, tc: host.font(Script::TraditionalChinese).await?, th: host.font(Script::Thai).await? });

    *typefaces.0.borrow_mut() = Some(Rc::clone(&set));

    Ok(set)
}

async fn stage_fonts(platform: &Platform, typefaces: &Typefaces) -> Result<Rc<StageSet>, Fault> {
    if let Some(held) = typefaces.1.borrow().as_ref() {
        return Ok(Rc::clone(held));
    }

    let host = platform.host();
    let set = Rc::new(StageSet { bold: host.font(Script::Bold).await?, symbols: host.font(Script::Symbols).await? });

    *typefaces.1.borrow_mut() = Some(Rc::clone(&set));

    Ok(set)
}

pub(crate) fn png(image: &RgbaImage) -> Result<Bytes, Fault> {
    let mut bytes = Vec::new();

    image.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png).map_err(|err| Fault(format!("the image could not be encoded: {err}")))?;

    Ok(Bytes::from(bytes))
}

fn file_name(data: &StatblockData) -> String {
    let safe: String = data.top_value.chars().filter(|c| c.is_alphanumeric() || *c == '+').collect();
    let prefix = if data.is_cat { "Lv" } else { "Mag" };

    format!("{}.{prefix}{safe}.statblock.png", data.id_str)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Copy,
    Save,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Idle,
    Busy,
    Done(bool),
}

pub(crate) fn label(phase: Phase, idle: &str, busy: &str, success: &str) -> String {
    match phase {
        Phase::Idle => idle.to_owned(),
        Phase::Busy => busy.to_owned(),
        Phase::Done(true) => success.to_owned(),
        Phase::Done(false) => "Failed!".to_owned(),
    }
}

pub(crate) fn class(phase: Phase) -> &'static str {
    match phase {
        Phase::Idle => "btn export-btn idle",
        Phase::Busy => "btn export-btn busy",
        Phase::Done(true) => "btn export-btn ok",
        Phase::Done(false) => "btn export-btn bad",
    }
}

pub(crate) async fn arrived(platform: &Platform, library: Library) {
    let mut waited = 0;

    while library.waiting() && waited < ARRIVAL_LIMIT_MS {
        platform.host().sleep(ARRIVAL_POLL_MS).await;
        waited += ARRIVAL_POLL_MS;
    }
}

async fn drawn(platform: &Platform, typefaces: &Typefaces, library: Library, request: Callback<(), Option<Shot>>, first: Shot) -> Result<(Bytes, String), Fault> {
    let request = match library.waiting() {
        true => {
            arrived(platform, library).await;
            request.call(()).unwrap_or(first)
        }
        false => first,
    };
    let asked = request.pictures().into_iter().filter(|picture| picture.read().is_err()).count();

    if asked > 0 && library.waiting() {
        arrived(platform, library).await;
    }

    let set = fonts(platform, typefaces).await?;
    let extra = match request.bold() {
        true => Some(stage_fonts(platform, typefaces).await?),
        false => None,
    };
    let image = request.draw(set.fonts(), extra.as_ref().map_or(&[][..], |extra| &extra.bold)).map_err(Fault)?;

    Ok((png(&image)?, request.file_name()))
}

pub(crate) async fn settle(platform: Platform, mut phase: Signal<Phase>, ok: bool) {
    phase.set(Phase::Done(ok));
    platform.host().sleep(FEEDBACK_MS).await;

    if *phase.peek() == Phase::Done(ok) {
        phase.set(Phase::Idle);
    }
}

#[component]
pub(crate) fn ExportButtons(request: Callback<(), Option<Shot>>) -> Element {
    let platform = use_context::<Platform>();
    let typefaces = use_context::<Typefaces>();
    let library = use_context::<Library>();
    let copy_phase = use_signal(|| Phase::Idle);
    let save_phase = use_signal(|| Phase::Idle);
    let can_copy = platform.host().can_copy();
    let busy = copy_phase() == Phase::Busy || save_phase() == Phase::Busy;
    let run = use_callback(move |action: Action| {
        let platform = platform.clone();
        let typefaces = typefaces.clone();
        let mut phase = if action == Action::Copy { copy_phase } else { save_phase };

        if *copy_phase.peek() == Phase::Busy || *save_phase.peek() == Phase::Busy {
            return;
        }

        let Some(first) = request.call(()) else {
            spawn(settle(platform, phase, false));
            return;
        };

        phase.set(Phase::Busy);

        spawn(async move {
            let outcome = async {
                let (bytes, name) = drawn(&platform, &typefaces, library, request, first).await?;

                match action {
                    Action::Copy => platform.host().copy_image(bytes).await,
                    Action::Save => {
                        platform.host().download(&name, IMAGE_MIME, bytes);
                        Ok(())
                    }
                }
            }
            .await;

            if let Err(fault) = &outcome {
                error!("The image export failed: {fault}");
            }

            settle(platform, phase, outcome.is_ok()).await;
        });
    });

    rsx! {
        div { class: "export-buttons",
            if can_copy {
                button { class: class(copy_phase()), disabled: busy, onclick: move |_| run.call(Action::Copy), {label(copy_phase(), COPY_LABEL, "Copying...", "Copied!")} }
            } else {
                button { class: DEAD_CLASS, disabled: true, {COPY_LABEL} }
            }
            button { class: class(save_phase()), disabled: busy, onclick: move |_| run.call(Action::Save), {label(save_phase(), "Export Image", "Exporting...", "Exported!")} }
        }
    }
}

#[component]
pub(crate) fn ExportChoices(action: Signal<loadout::Action>, format: Signal<Format>, action_key: &'static str, format_key: &'static str) -> Element {
    let platform = use_context::<Platform>();
    let shaped = format();

    rsx! {
        ActionChoice { action, action_key }
        select { class: "combo dial", value: "{shaped}",
            onchange: move |event| {
                let next = Format::named(&event.value()).unwrap_or_default();

                format.set(next);
                platform.host().remember(format_key, next.label());
            },
            for choice in Format::ALL {
                option { value: "{choice}", selected: choice == shaped, "{choice}" }
            }
        }
    }
}

#[component]
pub(crate) fn PageChoices(action: Signal<loadout::Action>, format: Signal<Export>, offered: &'static [Export], action_key: &'static str, format_key: &'static str) -> Element {
    let platform = use_context::<Platform>();
    let shaped = format();

    rsx! {
        ActionChoice { action, action_key }
        select { class: "combo dial", value: "{shaped}",
            onchange: move |event| {
                let next = Export::named(&event.value()).filter(|next| offered.contains(next)).unwrap_or_default();

                format.set(next);
                platform.host().remember(format_key, next.label());
            },
            for choice in offered.iter().copied() {
                option { value: "{choice}", selected: choice == shaped, "{choice}" }
            }
        }
    }
}

#[component]
fn ActionChoice(action: Signal<loadout::Action>, action_key: &'static str) -> Element {
    let platform = use_context::<Platform>();
    let can_copy = platform.host().can_copy();
    let picked = action();

    rsx! {
        if can_copy {
            select { class: "combo dial", value: "{picked}",
                onchange: move |event| {
                    let next = loadout::Action::named(&event.value()).unwrap_or_default();

                    action.set(next);
                    platform.host().remember(action_key, next.label());
                },
                for choice in loadout::Action::ALL {
                    option { value: "{choice}", selected: choice == picked, "{choice}" }
                }
            }
        } else {
            div { class: "combo dial idle", {loadout::Action::File.label()} }
        }
    }
}

async fn deliver(platform: &Platform, library: Library, text: Callback<Format, Option<Written>>, format: Format, first: Written, chosen: loadout::Action) -> Result<(), Fault> {
    let written = match library.waiting() {
        true => {
            arrived(platform, library).await;
            text.call(format).unwrap_or(first)
        }
        false => first,
    };

    match chosen {
        loadout::Action::Copy => platform.host().copy_text(written.body).await,
        loadout::Action::File => {
            platform.host().download(&written.file, TEXT_MIME, Bytes::from(written.body.into_bytes()));
            Ok(())
        }
    }
}

fn start_text(platform: Platform, library: Library, mut phase: Signal<Phase>, text: Callback<Format, Option<Written>>, format: Format, chosen: loadout::Action) {
    let Some(first) = text.call(format) else {
        spawn(settle(platform, phase, false));
        return;
    };

    phase.set(Phase::Busy);

    spawn(async move {
        let outcome = deliver(&platform, library, text, format, first, chosen).await;

        if let Err(fault) = &outcome {
            error!("The text export failed: {fault}");
        }

        settle(platform, phase, outcome.is_ok()).await;
    });
}

fn action_labels(action: loadout::Action) -> (&'static str, &'static str) {
    match action {
        loadout::Action::Copy => ("Copying...", "Copied!"),
        loadout::Action::File => ("Exporting...", "Exported!"),
    }
}

pub(crate) struct LineupShot {
    pub(crate) data: LineupSheet,
    pub(crate) sheets: Rc<Vec<SpriteSheet>>,
    pub(crate) items: Rc<Vec<SpriteSheet>>,
    pub(crate) priority: Vec<String>,
}

impl LineupShot {
    fn settled(&self) -> bool {
        let icons = self.data.seats.iter().filter_map(|seat| seat.icon.as_ref());
        let arts = self.data.parts.iter().filter_map(|part| part.art.as_ref());

        icons.chain(arts).all(|picture: &Source| picture.read().is_ok())
    }
}

async fn deliver_lineup(platform: &Platform, typefaces: &Typefaces, library: Library, request: Callback<(), Option<Rc<LineupShot>>>, first: Rc<LineupShot>, chosen: loadout::Action) -> Result<(), Fault> {
    let mut shot = first;

    for _ in 0..ARRIVAL_ROUNDS {
        if !library.waiting() && shot.settled() {
            break;
        }

        arrived(platform, library).await;
        shot = request.call(()).unwrap_or(shot);
    }

    let text = fonts(platform, typefaces).await?;
    let extra = stage_fonts(platform, typefaces).await?;
    let image = statblock::build_lineup_image(&shot.priority, &shot.sheets, &shot.items, &shot.data, &PageFonts { text: text.fonts(), bold: &extra.bold }).map_err(Fault)?;

    match chosen {
        loadout::Action::Copy => platform.host().copy_image(png(&image)?).await,
        loadout::Action::File => {
            let bytes = statblock::lineup_png(&image, &shot.data).map_err(Fault)?;
            let name = loadout::named_file(&shot.data.name, Format::Image).ok_or_else(|| Fault("the lineup image has no file name".to_owned()))?;

            platform.host().download(&name, IMAGE_MIME, Bytes::from(bytes));
            Ok(())
        }
    }
}

#[component]
pub(crate) fn LineupImageButton(action: loadout::Action, request: Callback<(), Option<Rc<LineupShot>>>) -> Element {
    let platform = use_context::<Platform>();
    let typefaces = use_context::<Typefaces>();
    let library = use_context::<Library>();
    let phase = use_signal(|| Phase::Idle);
    let mut ran = use_signal(loadout::Action::default);
    let chosen = if platform.host().can_copy() { action } else { loadout::Action::File };
    let run = use_callback(move |()| {
        let platform = platform.clone();
        let typefaces = typefaces.clone();
        let mut phase = phase;

        if *phase.peek() == Phase::Busy {
            return;
        }

        ran.set(chosen);

        let Some(first) = request.call(()) else {
            spawn(settle(platform, phase, false));
            return;
        };

        phase.set(Phase::Busy);

        spawn(async move {
            let outcome = deliver_lineup(&platform, &typefaces, library, request, first, chosen).await;

            if let Err(fault) = &outcome {
                error!("The lineup image export failed: {fault}");
            }

            settle(platform, phase, outcome.is_ok()).await;
        });
    });
    let (busy, success) = action_labels(ran());

    rsx! {
        button { class: "{class(phase())} wide", disabled: phase() == Phase::Busy, onclick: move |_| run.call(()), {label(phase(), Format::Image.label(), busy, success)} }
    }
}

#[component]
pub(crate) fn TextButton(format: Format, action: loadout::Action, text: Callback<Format, Option<Written>>) -> Element {
    let platform = use_context::<Platform>();
    let library = use_context::<Library>();
    let phase = use_signal(|| Phase::Idle);
    let mut ran = use_signal(loadout::Action::default);
    let chosen = if platform.host().can_copy() { action } else { loadout::Action::File };
    let run = use_callback(move |()| {
        if *phase.peek() == Phase::Busy {
            return;
        }

        ran.set(chosen);
        start_text(platform.clone(), library, phase, text, format, chosen);
    });
    let (busy, success) = action_labels(ran());

    rsx! {
        button { class: "{class(phase())} wide", disabled: phase() == Phase::Busy, onclick: move |_| run.call(()), {label(phase(), format.label(), busy, success)} }
    }
}

#[component]
pub(crate) fn Generate(request: Callback<(), Option<Shot>>, text: Option<Callback<Format, Option<Written>>>, action: Signal<loadout::Action>, format: Signal<Export>) -> Element {
    let platform = use_context::<Platform>();
    let typefaces = use_context::<Typefaces>();
    let library = use_context::<Library>();
    let phase = use_signal(|| Phase::Idle);
    let mut ran = use_signal(loadout::Action::default);
    let can_copy = platform.host().can_copy();
    let run = use_callback(move |()| {
        let platform = platform.clone();
        let typefaces = typefaces.clone();
        let mut phase = phase;

        if *phase.peek() == Phase::Busy {
            return;
        }

        let chosen = if can_copy { *action.peek() } else { loadout::Action::File };

        ran.set(chosen);

        if let Some((shape, text)) = format.peek().text().zip(text) {
            start_text(platform, library, phase, text, shape, chosen);
            return;
        }

        let Some(first) = request.call(()) else {
            spawn(settle(platform, phase, false));
            return;
        };

        phase.set(Phase::Busy);

        spawn(async move {
            let outcome = async {
                let (bytes, name) = drawn(&platform, &typefaces, library, request, first).await?;

                match chosen {
                    loadout::Action::Copy => platform.host().copy_image(bytes).await,
                    loadout::Action::File => {
                        platform.host().download(&name, IMAGE_MIME, bytes);
                        Ok(())
                    }
                }
            }
            .await;

            if let Err(fault) = &outcome {
                error!("The image export failed: {fault}");
            }

            settle(platform, phase, outcome.is_ok()).await;
        });
    });
    let (busy, success) = action_labels(ran());

    rsx! {
        button { class: class(phase()), disabled: phase() == Phase::Busy, onclick: move |_| run.call(()), {label(phase(), GENERATE_LABEL, busy, success)} }
    }
}

#[component]
pub(crate) fn LineupGenerate(request: Callback<(), Option<Rc<LineupShot>>>, text: Callback<Format, Option<Written>>, action: Signal<loadout::Action>, format: Signal<Format>, #[props(default)] idle: bool) -> Element {
    let platform = use_context::<Platform>();
    let typefaces = use_context::<Typefaces>();
    let library = use_context::<Library>();
    let phase = use_signal(|| Phase::Idle);
    let mut ran = use_signal(loadout::Action::default);
    let can_copy = platform.host().can_copy();
    let run = use_callback(move |()| {
        let platform = platform.clone();
        let typefaces = typefaces.clone();
        let mut phase = phase;

        if *phase.peek() == Phase::Busy {
            return;
        }

        let chosen = if can_copy { *action.peek() } else { loadout::Action::File };
        let shape = *format.peek();

        ran.set(chosen);

        if shape != Format::Image {
            start_text(platform, library, phase, text, shape, chosen);
            return;
        }

        let Some(first) = request.call(()) else {
            spawn(settle(platform, phase, false));
            return;
        };

        phase.set(Phase::Busy);

        spawn(async move {
            let outcome = deliver_lineup(&platform, &typefaces, library, request, first, chosen).await;

            if let Err(fault) = &outcome {
                error!("The lineup image export failed: {fault}");
            }

            settle(platform, phase, outcome.is_ok()).await;
        });
    });
    let (busy, success) = action_labels(ran());

    rsx! {
        button { class: "{class(phase())} paired", disabled: idle || phase() == Phase::Busy, onclick: move |_| run.call(()), {label(phase(), GENERATE_LABEL, busy, success)} }
    }
}

fn stage_file(sheet: &StageSheet) -> String {
    format!("{}.{}crown.stage.png", sheet.id, u32::from(sheet.crown) + 1)
}

#[component]
pub(crate) fn StageExportButtons(request: Callback<(), Option<Rc<StageSheet>>>) -> Element {
    let platform = use_context::<Platform>();
    let typefaces = use_context::<Typefaces>();
    let library = use_context::<Library>();
    let copy_phase = use_signal(|| Phase::Idle);
    let save_phase = use_signal(|| Phase::Idle);
    let can_copy = platform.host().can_copy();
    let busy = copy_phase() == Phase::Busy || save_phase() == Phase::Busy;
    let run = use_callback(move |action: Action| {
        let platform = platform.clone();
        let typefaces = typefaces.clone();
        let mut phase = if action == Action::Copy { copy_phase } else { save_phase };

        if *copy_phase.peek() == Phase::Busy || *save_phase.peek() == Phase::Busy {
            return;
        }

        let Some(first) = request.call(()) else {
            spawn(settle(platform, phase, false));
            return;
        };

        phase.set(Phase::Busy);

        spawn(async move {
            let sheet = match library.waiting() {
                true => {
                    arrived(&platform, library).await;
                    request.call(()).unwrap_or(first)
                }
                false => first,
            };
            let outcome = async {
                let text = fonts(&platform, &typefaces).await?;
                let extra = stage_fonts(&platform, &typefaces).await?;
                let faces = StageFonts { latin: &text.latin, strong: &text.strong, regular: &text.jp, bold: &extra.bold, symbols: &extra.symbols, fallbacks: vec![&text.kr, &text.tc, &text.th] };
                let bytes = png(&statblock::build_stage_image(&sheet, &faces).map_err(Fault)?)?;

                match action {
                    Action::Copy => platform.host().copy_image(bytes).await,
                    Action::Save => {
                        platform.host().download(&stage_file(&sheet), "image/png", bytes);
                        Ok(())
                    }
                }
            }
            .await;

            if let Err(fault) = &outcome {
                error!("The stage export failed: {fault}");
            }

            settle(platform, phase, outcome.is_ok()).await;
        });
    });

    rsx! {
        if can_copy {
            button { class: class(copy_phase()), disabled: busy, onclick: move |_| run.call(Action::Copy), {label(copy_phase(), COPY_LABEL, "Copying...", "Copied!")} }
        } else {
            button { class: DEAD_CLASS, disabled: true, {COPY_LABEL} }
        }
        button { class: class(save_phase()), disabled: busy, onclick: move |_| run.call(Action::Save), {label(save_phase(), "Export Image", "Exporting...", "Exported!")} }
    }
}
