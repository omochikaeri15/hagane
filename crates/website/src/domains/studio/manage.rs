use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use tracing::warn;

use foundry::common::game::ids::IdWidths;
use foundry::domains::studio::{self as sets, Aim, Slot};

use crate::app::remember_settings;
use crate::domains::mods;
use crate::platform::Platform;
use crate::systems::animation;
use crate::systems::catalog::{self, Load};
use crate::systems::context::{self, Shared};
use crate::systems::lock;
use crate::widget::{Popup, lasting};

use super::{state, stem, Armed, Seat, Shipping, CONFIRM_LABEL, CONFIRM_SHORT_LABEL, FAILURE_LABEL, RENAME_MS};

const MANAGE_TITLE: &str = "Manage";
const MANAGE_WIDTH: f32 = 372.0;
const NAME_HINT: &str = "Name";
const TRACK_HINT: &str = "No animation is selected";
const SEALED_HINT: &str = "Named by the mount it lives in";
const SET_ACCEPT: &str = ".png,.imgcut,.mamodel,.maanim";
const ANIM_ACCEPT: &str = ".maanim";
const FILE_LIMIT: u64 = 64 * 1024 * 1024;
const ONION_TITLE: &str = "Onionskin";
const ONION_WIDTH: f32 = 336.0;
const HINT_LIFE: &str = "None";
const HINT_COLOR: &str = "RRGGBB";
const HINT_FRAMES: &str = "Frames";
const HINT_PERCENT: &str = "Percent";
const HEX_DIGITS: usize = 6;
const SHIP_TITLE: &str = "Export Set";
const SHIP_WIDTH: f32 = 304.0;
const SHIP_HINT: &str = "File or Entity...";
const JOINT: &str = "::";
const ENTER_KEY: &str = "Enter";

fn accepted(slot: Slot) -> String {
    format!(".{}", slot.extension())
}

#[component]
pub(super) fn Manage(globals: Shared) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let caches = mods::caches();
    let state = state();
    let mut viewer = animation::viewer();
    let mut tracked = state.tracked;
    let mut track_round = lasting(|| 0u32);
    let seat = (state.seat)();
    let set = state.held();
    let sealed = matches!(seat, Seat::Mount(_));
    let foldered = matches!(seat, Seat::Library(_));
    let shown_name = match &seat {
        Seat::Mount(title) => format!("\"{}\" in \"{}\"", set.name, title),
        _ => (state.typed)(),
    };
    let known = (state.known)();
    let listed = match &seat {
        Seat::Library(name) => known.iter().any(|held| held == name).then(|| name.clone()),
        _ => None,
    };
    let held_track = (state.anim)().map(|name| stem(&name).to_owned());
    let named_track = tracked().or_else(|| held_track.clone()).unwrap_or_default();
    let live = state.docs.read().is_some();
    let (importer, seeder, recaller, renamer, wiper, adder, sprouter, dropper, tracker) =
        (platform.clone(), platform.clone(), platform.clone(), platform.clone(), platform.clone(), platform.clone(), platform.clone(), platform.clone(), platform.clone());
    let (importing, seeding, recalling) = (caches.clone(), caches.clone(), caches.clone());
    let sprout = globals.clone();
    let import_label = if state.armed_for(Armed::Import) { CONFIRM_LABEL } else { "Import Set" };
    let wipe_label = if state.armed_for(Armed::Wipe) { CONFIRM_LABEL } else { "Delete Set" };
    let drop_label = if state.armed_for(Armed::DropAnim) { CONFIRM_LABEL } else { "Remove MAANIM" };

    rsx! {
        Popup { title: MANAGE_TITLE, open: state.managing, width: MANAGE_WIDTH, class: "studio-manage-popup",
            div { class: "studio-manage",
                div { class: "studio-manage-side",
                    div { class: "studio-heading", "Set" }
                    input {
                        class: "input studio-manage-input",
                        r#type: "text",
                        placeholder: if sealed { SEALED_HINT } else { NAME_HINT },
                        readonly: sealed,
                        value: "{shown_name}",
                        oninput: move |event| state.rename(&renamer, event.value()),
                    }
                    div { class: "studio-manage-row",
                        button {
                            class: if state.armed_for(Armed::Import) { "btn btn-danger studio-manage-button" } else { "btn btn-primary studio-manage-button" },
                            onclick: move |_| {
                                if state.held().rigged() && !state.confirmed(&importer, Armed::Import) {
                                    return;
                                }

                                let (platform, caches) = (importer.clone(), importing.clone());
                                let picking = platform.host().pick_files(SET_ACCEPT, FILE_LIMIT);

                                spawn_forever(async move {
                                    match picking.await {
                                        Ok(picked) if !picked.is_empty() => state.imported(&platform, &caches, settings, picked).await,
                                        Ok(_) => {}
                                        Err(fault) => warn!("A set could not be picked for Studio: {fault}"),
                                    }
                                });
                            },
                            "{import_label}"
                        }
                        button {
                            class: "btn btn-primary studio-manage-button",
                            onclick: move |_| {
                                let (platform, caches) = (seeder.clone(), seeding.clone());

                                platform.host().persist_storage();
                                spawn_forever(async move { state.seeded(&platform, &caches, settings).await });
                            },
                            "New Set"
                        }
                    }
                    select {
                        class: "combo studio-manage-input",
                        onchange: move |event: FormEvent| {
                            let (platform, caches) = (recaller.clone(), recalling.clone());
                            let name = event.value();

                            spawn_forever(async move { state.recall(&platform, &caches, settings, name).await });
                        },
                        option { value: "", selected: listed.is_none(), "" }
                        for name in known.iter() {
                            option { key: "{name}", value: "{name}", selected: listed.as_deref() == Some(name.as_str()), "{name}" }
                        }
                    }
                    div { class: "studio-manage-row",
                        for slot in Slot::ALL {
                            {
                                let (platform, caches) = (platform.clone(), caches.clone());
                                let seated = set.slot(slot).and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned());
                                let armed = state.armed_for(Armed::Slot(slot));
                                let class = match (armed, seated.is_some()) {
                                    (true, _) => "btn btn-danger studio-manage-button",
                                    (false, true) => "btn btn-success studio-manage-button",
                                    (false, false) => "btn btn-neutral studio-manage-button",
                                };
                                let label = match (armed, seated) {
                                    (true, _) => CONFIRM_SHORT_LABEL.to_owned(),
                                    (false, Some(name)) => name,
                                    (false, None) => slot.label().to_owned(),
                                };

                                rsx! {
                                    button {
                                        key: "{slot.label()}",
                                        class: "{class}",
                                        onclick: move |_| {
                                            if state.held().slot(slot).is_some() && !state.confirmed(&platform, Armed::Slot(slot)) {
                                                return;
                                            }

                                            let (platform, caches) = (platform.clone(), caches.clone());
                                            let picking = platform.host().pick_file(&accepted(slot), FILE_LIMIT);

                                            spawn_forever(async move {
                                                match picking.await {
                                                    Ok(Some(picked)) => state.placed(&platform, &caches, settings, slot, picked).await,
                                                    Ok(None) => {}
                                                    Err(fault) => warn!("A file could not be picked for a Studio set: {fault}"),
                                                }
                                            });
                                        },
                                        span { class: "studio-manage-fit", "{label}" }
                                    }
                                }
                            }
                        }
                    }
                    button {
                        class: if foldered { "btn btn-danger studio-manage-button" } else { "btn btn-neutral studio-manage-button" },
                        disabled: !foldered,
                        onclick: move |_| {
                            if !state.confirmed(&wiper, Armed::Wipe) {
                                return;
                            }

                            let platform = wiper.clone();

                            spawn_forever(async move { state.wiped(&platform).await });
                        },
                        "{wipe_label}"
                    }
                }
                div { class: "studio-manage-side",
                    div { class: "studio-heading", "Animation" }
                    input {
                        class: "input studio-manage-input",
                        r#type: "text",
                        placeholder: "{TRACK_HINT}",
                        readonly: held_track.is_none(),
                        value: "{named_track}",
                        oninput: move |event| {
                            let next = track_round.peek().wrapping_add(1);
                            let platform = tracker.clone();

                            tracked.set(Some(event.value()));
                            track_round.set(next);

                            spawn_forever(async move {
                                platform.host().sleep(RENAME_MS).await;

                                if *track_round.peek() != next {
                                    return;
                                }

                                let Some(typed) = tracked.peek().clone() else {
                                    return;
                                };
                                let label = state.rename_track(&platform, typed);

                                tracked.set(None);

                                if let Some(label) = label {
                                    viewer.choose(Some(label));
                                }
                            });
                        },
                    }
                    div { class: "studio-manage-row",
                        button {
                            class: "btn btn-primary studio-manage-button",
                            disabled: !live,
                            onclick: move |_| {
                                let platform = adder.clone();
                                let picking = platform.host().pick_files(ANIM_ACCEPT, FILE_LIMIT);

                                spawn_forever(async move {
                                    match picking.await {
                                        Ok(picked) if !picked.is_empty() => state.add_anims(&platform, picked),
                                        Ok(_) => {}
                                        Err(fault) => warn!("An animation could not be picked for Studio: {fault}"),
                                    }
                                });
                            },
                            "Add MAANIM"
                        }
                        button {
                            class: "btn btn-primary studio-manage-button",
                            disabled: !live,
                            onclick: move |_| {
                                let mut armed = state.armed;

                                armed.set(None);

                                if let Some(label) = state.new_anim(&sprouter, &sprout.0.vault().vfs) {
                                    viewer.choose(Some(label));
                                }
                            },
                            "New MAANIM"
                        }
                    }
                    button {
                        class: if held_track.is_some() { "btn btn-danger studio-manage-button" } else { "btn btn-neutral studio-manage-button" },
                        disabled: held_track.is_none(),
                        onclick: move |_| {
                            if !state.confirmed(&dropper, Armed::DropAnim) {
                                return;
                            }

                            state.drop_anim(&dropper);
                        },
                        "{drop_label}"
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Knob {
    BeforeLife,
    BeforeColor,
    AfterLife,
    AfterColor,
    Delay,
    Opacity,
}

impl Knob {
    fn digits(self) -> bool {
        !matches!(self, Knob::BeforeColor | Knob::AfterColor)
    }
}

#[component]
fn Dial(knob: Knob, hint: String) -> Element {
    let platform = use_context::<Platform>();
    let mut settings = context::settings();
    let held = {
        let studio = &settings.read().studio;

        match knob {
            Knob::BeforeLife => studio.onion_before_life.clone(),
            Knob::BeforeColor => studio.onion_before_color.clone(),
            Knob::AfterLife => studio.onion_after_life.clone(),
            Knob::AfterColor => studio.onion_after_color.clone(),
            Knob::Delay => studio.onion_gap.clone(),
            Knob::Opacity => studio.onion_alpha.clone(),
        }
    };

    rsx! {
        input {
            class: "input studio-onion-input",
            r#type: "text",
            placeholder: "{hint}",
            value: "{held}",
            oninput: move |event| {
                let typed = match knob.digits() {
                    true => event.value(),
                    false => event.value().trim_start_matches('#').to_owned(),
                };
                let allowed = match knob.digits() {
                    true => typed.chars().all(|glyph| glyph.is_ascii_digit()),
                    false => typed.len() <= HEX_DIGITS && typed.chars().all(|glyph| glyph.is_ascii_hexdigit()),
                };

                if !allowed {
                    return;
                }

                {
                    let studio = &mut settings.write().studio;
                    let slot = match knob {
                        Knob::BeforeLife => &mut studio.onion_before_life,
                        Knob::BeforeColor => &mut studio.onion_before_color,
                        Knob::AfterLife => &mut studio.onion_after_life,
                        Knob::AfterColor => &mut studio.onion_after_color,
                        Knob::Delay => &mut studio.onion_gap,
                        Knob::Opacity => &mut studio.onion_alpha,
                    };

                    *slot = typed;
                }

                remember_settings(&platform, &settings.peek());
            },
        }
    }
}

#[component]
pub(super) fn Onion() -> Element {
    let platform = use_context::<Platform>();
    let mut settings = context::settings();
    let state = state();
    let mut onioning = state.onioning;
    let mut was = use_signal(|| false);
    let open = onioning();

    use_effect(move || {
        if settings.peek().studio.onion.on() && !*onioning.peek() {
            onioning.set(true);
        }
    });

    use_effect(use_reactive!(|open| {
        let held = *was.peek();

        if open != held {
            was.set(open);
        }

        if !open && held && settings.peek().studio.onion.on() {
            settings.write().studio.onion_arm(false);
            remember_settings(&platform, &settings.peek());
        }
    }));

    rsx! {
        Popup { title: ONION_TITLE, open: state.onioning, width: ONION_WIDTH, class: "studio-onion-popup",
            div { class: "studio-onion",
                div { class: "studio-onion-sides",
                    for (name, life, color) in [("Before", Knob::BeforeLife, Knob::BeforeColor), ("After", Knob::AfterLife, Knob::AfterColor)] {
                        div { key: "{name}", class: "studio-onion-side",
                            div { class: "studio-heading", "{name}" }
                            div { class: "studio-onion-seat",
                                span { class: "studio-onion-name", "Duration" }
                                Dial { knob: life, hint: HINT_LIFE }
                            }
                            div { class: "studio-onion-seat",
                                span { class: "studio-onion-name", "Color" }
                                span { class: "studio-onion-hash", "#" }
                                Dial { knob: color, hint: HINT_COLOR }
                            }
                        }
                    }
                }
                div { class: "studio-heading", "Ghost" }
                div { class: "studio-onion-sides",
                    div { class: "studio-onion-stack",
                        span { "Delay" }
                        Dial { knob: Knob::Delay, hint: HINT_FRAMES }
                    }
                    div { class: "studio-onion-stack",
                        span { "Opacity" }
                        Dial { knob: Knob::Opacity, hint: HINT_PERCENT }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn Shipout(globals: Shared) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let catalogs = catalog::catalogs();
    let caches = mods::caches();
    let lock = lock::lock();
    let state = state();
    let mut aimed = state.aimed;
    let aim = state.aim(catalogs);
    let widths = match (catalogs.cats(), catalogs.enemies()) {
        (Load::Ready(cats), Load::Ready(enemies)) => IdWidths::of_rosters(&cats, &enemies),
        _ => IdWidths { cats: 3, enemies: 3 },
    };
    let set = state.held();
    let named = match set.name.trim() {
        "" => sets::DEFAULT_NAME.to_owned(),
        held => held.to_owned(),
    };
    let verb = match &aim {
        Aim::Cat { .. } => "Export to Cat",
        Aim::Enemy { .. } => "Export to Enemy",
        Aim::Blank | Aim::Zip(_) => "Export to ZIP",
    };
    let (label, class, pressable) = match ((state.shipping)(), state.armed_for(Armed::Ship)) {
        (Shipping::Idle, true) => (CONFIRM_LABEL, "btn btn-danger", true),
        (Shipping::Idle, false) => (verb, "btn btn-primary", true),
        (Shipping::Running, _) => ("Exporting\u{2026}", "btn btn-warning", false),
        (Shipping::Placed, _) => ("Exported!", "btn btn-success", false),
        (Shipping::Failed, _) => (FAILURE_LABEL, "btn btn-danger", false),
    };
    let parted = aim.parted(widths);
    let caption = aim.caption(&named, widths);
    let ship = use_callback(move |_: ()| {
        let aim = state.aim(catalogs);

        if aim.stem().is_some() && lock.refused() {
            return;
        }

        let occupied = state.occupied(&globals.0.vault().vfs, &aim);
        let (platform, caches) = (platform.clone(), caches.clone());

        spawn_forever(async move { state.ship(&platform, &caches, settings, aim, occupied).await });
    });

    rsx! {
        Popup { title: SHIP_TITLE, open: state.shipping_to, width: SHIP_WIDTH, class: "studio-ship-popup",
            div { class: "studio-ship",
                div { class: "studio-ship-ask", "Export \"{named}\" to?" }
                input {
                    class: "input studio-ship-seat",
                    r#type: "text",
                    placeholder: "{SHIP_HINT}",
                    value: "{aimed}",
                    oninput: move |event| aimed.set(event.value()),
                    onkeydown: move |event| {
                        if event.key().to_string() == ENTER_KEY {
                            ship.call(());
                        }
                    },
                }
                match parted {
                    Some((name, id)) => rsx! {
                        div { class: "studio-ship-landing",
                            span { class: "weak", "{name}" }
                            span { class: "studio-ship-joint", "{JOINT}" }
                            span { class: "weak", "{id}" }
                        }
                    },
                    None => rsx! { div { class: "studio-ship-landing weak", "{caption}" } },
                }
                button { class: "{class} studio-ship-seat", disabled: !pressable, onclick: move |_| ship.call(()), "{label}" }
            }
        }
    }
}
