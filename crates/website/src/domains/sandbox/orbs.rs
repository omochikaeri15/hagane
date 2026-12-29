use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;

use codex::cat::unit::Equipment;
use codex::combat::{Identity, Switch};
use foundry::Vfs;
use foundry::common::layout;
use foundry::domains::cat::orbs::{self as orb, Allowance, GRADES, Kind};
use foundry::domains::cat::orbs::Shine;
use foundry::domains::cat::scanner::CatEntry;
use foundry::systems::combat::Mark;

use crate::domains::cat;
use crate::platform::Platform;
use crate::systems::context::Shared;
use crate::systems::images::{self, Pictures};
use crate::systems::picture::Pic;
use crate::theme;

const EXPLANATION: &str = "equipment_explonation.tsv";
const PLACEHOLDER: &str = "%@";
const UNIVERSAL: i32 = 12;
const BEST_GRADE: usize = 4;
const ATTRIBUTE_SHEET: &str = "equipment_attribute";
const EFFECT_SHEET: &str = "equipment_effect";
const GRADE_SHEET: &str = "equipment_grade";
const NONE: &str = "None";
const HOLD_MS: u32 = orb::HOLD_MS as u32;

const TRAITS: [Identity; 12] = [
    Identity::TraitRed,
    Identity::TraitFloating,
    Identity::TraitDark,
    Identity::TraitMetal,
    Identity::TraitAngel,
    Identity::TraitAlien,
    Identity::TraitZombie,
    Identity::TraitRelic,
    Identity::TraitTraitless,
    Identity::TraitWitch,
    Identity::TraitEva,
    Identity::TraitAku,
];

pub(crate) struct Book {
    pub(crate) orbs: Arc<Vec<Equipment>>,
    pub(crate) masks: Arc<Vec<u32>>,
    kinds: Vec<Kind>,
    effects: Vec<String>,
    traits: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct Shelf(pub(crate) Rc<Book>);

impl PartialEq for Shelf {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

fn effect_names(vfs: &Vfs) -> Vec<String> {
    let named = vfs.variants(EXPLANATION).into_iter().next().unwrap_or_else(|| EXPLANATION.to_owned());

    vfs.find(named.as_str())
        .and_then(|path| vfs.read(&path).ok())
        .and_then(|bytes| String::from_utf8(bytes.to_vec()).ok())
        .map_or_else(Vec::new, |content| {
            content
                .lines()
                .map(|line| {
                    let head = line.split('\t').next().unwrap_or_default();

                    head.split(PLACEHOLDER).next().unwrap_or_default().trim().trim_end_matches(':').trim().to_owned()
                })
                .collect()
        })
}

impl Book {
    pub(crate) fn load(globals: &Shared) -> Self {
        let vault = globals.0.vault();
        let orbs = vault.vds.cats.orbs(&vault.vfs);
        let masks = vault.vds.cats.orb_masks(&vault.vfs);
        let kinds = orb::kinds(&orbs);
        let effects = effect_names(&vault.vfs);
        let traits = TRAITS.iter().map(|identity| globals.0.names.trait_label(*identity).to_owned()).collect();

        Self { orbs, masks, kinds, effects, traits }
    }

    fn effect_label(&self, content: i32) -> String {
        usize::try_from(content)
            .ok()
            .and_then(|index| self.effects.get(index))
            .filter(|name| !name.is_empty())
            .map_or_else(|| format!("Effect {content}"), Clone::clone)
    }

    fn trait_label(&self, attribute: i32) -> String {
        usize::try_from(attribute).ok().and_then(|index| self.traits.get(index)).map_or_else(|| format!("Trait {attribute}"), Clone::clone)
    }

    pub(crate) fn allowance(&self, cat: &CatEntry) -> Allowance {
        Allowance::of(cat, Arc::clone(&self.masks))
    }

    fn aims(&self, content: i32, allowance: &Allowance) -> Vec<i32> {
        orb::attributes(&self.kinds, content).into_iter().filter(|attribute| allowance.permits(Kind { content, attribute: Some(*attribute) })).collect()
    }

    fn offered(&self, allowance: &Allowance) -> Vec<i32> {
        orb::effects(&self.kinds).into_iter().filter(|content| orb::attributes(&self.kinds, *content).is_empty() || !self.aims(*content, allowance).is_empty()).collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Face {
    orb: Option<u32>,
    shut: bool,
    dim: bool,
    ringed: bool,
}

fn pile(pictures: &Pictures, orbs: &[Equipment], faces: &[Face]) -> Element {
    let stacked: Vec<(usize, Face, orb::Tile)> = faces.iter().copied().zip(orb::tiles(faces.len())).enumerate().map(|(slot, (face, tile))| (slot, face, tile)).collect();

    rsx! {
        for (slot, face, tile) in stacked {
            div {
                key: "{slot}",
                class: if face.shut && face.orb.is_some() { "orb-tile alert" } else { "orb-tile" },
                style: "left: {theme::px(tile.left)}px;",
                if let Some(orb) = face.orb {
                    {shaded(pictures, orbs, orb, theme::px(layout::ORB_SIZE), face.dim || face.shut, face.ringed && !face.shut)}
                } else if !face.shut {
                    span { class: "orb-plus", "+" }
                }
                if face.shut {
                    span { class: if face.orb.is_some() { "orb-tag alert" } else { "orb-tag" }, {orb::gate_tag()} }
                }
            }
        }
    }
}

#[component]
fn Button(shelf: Shelf, slots: Vec<Option<u32>>, marks: Vec<(bool, Shine)>, press: Option<EventHandler<()>>, flip: Option<EventHandler<Switch>>) -> Element {
    let platform = use_context::<Platform>();
    let pictures = images::pictures();
    let mut serial = use_signal(|| 0u32);
    let mut held = use_signal(|| false);
    let faces: Vec<Face> = slots
        .iter()
        .enumerate()
        .map(|(slot, orb)| {
            let (shut, shine) = marks.get(slot).copied().unwrap_or_default();

            Face { orb: *orb, shut, dim: orb.is_some() && !shine.lit, ringed: shine.ringed }
        })
        .collect();
    let zones: Vec<(usize, f32, bool, Option<Switch>)> = orb::tiles(faces.len()).iter().zip(&faces).enumerate().map(|(slot, (tile, face))| (slot, theme::px(tile.reach), face.shut, marks.get(slot).and_then(|(_, shine)| shine.toggle))).collect();

    rsx! {
        div {
            class: if press.is_some() { "orb-pile pick" } else { "orb-pile" },
            style: "width: {theme::px(orb::spread(faces.len()))}px;",
            oncontextmenu: move |event| event.prevent_default(),
            onpointerleave: move |_| serial += 1,
            onpointercancel: move |_| serial += 1,
            onpointerup: move |_| serial += 1,
            onclick: move |_| {
                if held.replace(false) {
                    return;
                }

                if let Some(press) = press {
                    press.call(());
                }
            },
            {pile(&pictures, &shelf.0.orbs, &faces)}
            div { class: "orb-zones",
                for (slot, reach, closed, toggle) in zones {
                    {
                        let toggle = toggle.zip(flip);
                        let sleeper = platform.clone();

                        rsx! {
                            div {
                                key: "{slot}",
                                class: "orb-zone",
                                style: "width: {reach}px;",
                                title: if closed { orb::gate_hint() } else { String::new() },
                                onpointerdown: move |_| {
                                    let pressed = *serial.peek() + 1;

                                    serial.set(pressed);
                                    held.set(false);

                                    let Some((switch, flip)) = toggle else {
                                        return;
                                    };
                                    let sleeper = sleeper.clone();

                                    spawn(async move {
                                        sleeper.host().sleep(HOLD_MS).await;

                                        if *serial.peek() == pressed {
                                            held.set(true);
                                            flip.call(switch);
                                        }
                                    });
                                },
                            }
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn header(shelf: &Shelf, slots: &[Option<u32>], marks: &[(bool, Shine)], press: Option<EventHandler<()>>, flip: Option<EventHandler<Switch>>) -> Element {
    rsx! {
        div { class: "orb-header",
            span { class: "bold orb-header-title", "Orbs" }
            Button { shelf: shelf.clone(), slots: slots.to_vec(), marks: marks.to_vec(), press, flip }
        }
    }
}

#[component]
pub(crate) fn Pickers(shelf: Shelf, slots: Vec<Option<u32>>, shut: Vec<bool>, allowance: Allowance, onpick: EventHandler<(usize, Option<u32>)>) -> Element {
    let pictures = images::pictures();
    let faces: Vec<Face> = slots.iter().enumerate().map(|(slot, orb)| Face { orb: *orb, shut: shut.get(slot).copied().unwrap_or(false), dim: false, ringed: false }).collect();

    rsx! {
        div { class: "orb-pickers",
            div { class: "orb-pile", style: "width: {theme::px(orb::spread(faces.len()))}px;",
                {pile(&pictures, &shelf.0.orbs, &faces)}
            }
            for (slot, orb) in slots.iter().copied().enumerate() {
                div { key: "{slot}", class: "orb-set",
                    if slot > 0 {
                        div { class: "orb-rule" }
                    }
                    Picker { shelf: shelf.clone(), held: orb, shut: shut.get(slot).copied().unwrap_or(false), allowance: allowance.clone(), onpick: move |orb: Option<u32>| onpick.call((slot, orb)) }
                }
            }
        }
    }
}

pub(crate) fn picture(pictures: &Pictures, orbs: &[Equipment], orb: u32, size: f32) -> Element {
    shaded(pictures, orbs, orb, size, false, false)
}

fn shaded(pictures: &Pictures, orbs: &[Equipment], orb: u32, size: f32, dim: bool, lit: bool) -> Element {
    let Some(held) = orbs.get(orb as usize) else {
        return rsx! { div { class: "orb-stack", style: "width: {size}px; height: {size}px;" } };
    };
    let class = if dim { "orb-stack dim" } else { "orb-stack" };
    let ring = if lit { "marked" } else { "" };
    let tone = if lit { cat::abilities::tone_style(Mark::Hit) } else { String::new() };
    let face = pictures.cut_sized(ATTRIBUTE_SHEET, usize::try_from(held.attribute.unwrap_or(UNIVERSAL)).unwrap_or(UNIVERSAL as usize));
    let layers = [(EFFECT_SHEET, held.content), (GRADE_SHEET, held.grade_id)];
    let scale = face.as_ref().map_or(1.0, |face| if face.width > 0 { size / face.width as f32 } else { 1.0 });

    rsx! {
        div { class: "{ring}", style: "{tone}",
            div { class: "{class}", style: "width: {size}px; height: {size}px;",
                if let Some(face) = face.as_ref() {
                    Pic { url: Rc::clone(&face.url), class: "orb-face" }
                }
                for (sheet, index) in layers {
                    if let Some(over) = index.and_then(|index| usize::try_from(index).ok()).and_then(|index| pictures.cut_sized(sheet, index)) {
                        Pic {
                            url: over.url,
                            class: "orb-layer",
                            style: format!("width: {}px; height: {}px;", over.width as f32 * scale, over.height as f32 * scale),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Picker(shelf: Shelf, held: Option<u32>, shut: bool, allowance: Allowance, onpick: EventHandler<Option<u32>>) -> Element {
    let book = &shelf.0;
    let kind = held.and_then(|orb| orb::kind(&book.orbs, orb));
    let offered = book.offered(&allowance);
    let chosen = kind.map(|kind| kind.content).filter(|content| offered.contains(content));
    let aims = kind.map_or_else(Vec::new, |kind| book.aims(kind.content, &allowance));
    let aim = kind.and_then(|kind| kind.attribute);
    let grades: Vec<usize> = kind.map_or_else(Vec::new, |kind| {
        let mut offered: Vec<usize> = orb::grades(&book.orbs, kind).into_iter().map(|(grade, _)| grade).collect();

        offered.sort_unstable();
        offered.dedup();
        offered
    });
    let grade = held.and_then(|orb| orb::grade(&book.orbs, orb));
    let pick_effect = {
        let shelf = shelf.clone();
        let allowance = allowance.clone();

        move |content: i32| {
            let book = &shelf.0;
            let grade = held.and_then(|orb| orb::grade(&book.orbs, orb)).unwrap_or(BEST_GRADE);
            let aimed = held.and_then(|orb| orb::kind(&book.orbs, orb)).and_then(|kind| kind.attribute);
            let offered = book.aims(content, &allowance);
            let attribute = offered.iter().find(|attribute| Some(**attribute) == aimed).or_else(|| offered.first()).copied();

            onpick.call(orb::pick(&book.orbs, Kind { content, attribute }, grade));
        }
    };
    let pick_aim = {
        let shelf = shelf.clone();

        move |attribute: i32| {
            let book = &shelf.0;
            let Some(kind) = held.and_then(|orb| orb::kind(&book.orbs, orb)) else {
                return;
            };
            let grade = held.and_then(|orb| orb::grade(&book.orbs, orb)).unwrap_or(BEST_GRADE);

            onpick.call(orb::pick(&book.orbs, Kind { attribute: Some(attribute), ..kind }, grade));
        }
    };
    let pick_grade = {
        let shelf = shelf.clone();

        move |grade: usize| {
            let book = &shelf.0;
            let Some(kind) = held.and_then(|orb| orb::kind(&book.orbs, orb)) else {
                return;
            };

            onpick.call(orb::pick(&book.orbs, kind, grade));
        }
    };
    let effect_value = chosen.map_or_else(|| NONE.to_owned(), |content| book.effect_label(content));
    let aim_value = aim.map_or_else(|| NONE.to_owned(), |attribute| book.trait_label(attribute));
    let grade_value = grade.and_then(|grade| GRADES.get(grade)).map_or(NONE, |grade| *grade);

    rsx! {
        div { class: "orb-picker",
            label { class: "orb-row",
                span { class: "orb-label", "Type" }
                select { class: "combo orb-pick", value: "{effect_value}", disabled: shut,
                    onchange: {
                        let labels = Rc::clone(&shelf.0);

                        move |event| {
                            let picked = offered.iter().find(|content| labels.effect_label(**content) == event.value()).copied();

                            if let Some(content) = picked {
                                pick_effect(content);
                            }
                        }
                    },
                    option { value: "{NONE}", selected: chosen.is_none(), disabled: true, "{NONE}" }
                    for content in book.offered(&allowance) {
                        option { value: "{book.effect_label(content)}", selected: chosen == Some(content), "{book.effect_label(content)}" }
                    }
                }
            }
            label { class: "orb-row",
                span { class: "orb-label", "Trait" }
                if aims.is_empty() {
                    div { class: "combo orb-pick stale", "{NONE}" }
                } else {
                    select { class: "combo orb-pick", value: "{aim_value}", disabled: shut,
                        onchange: {
                            let book = Rc::clone(&shelf.0);
                            let aims = aims.clone();

                            move |event| {
                                if let Some(attribute) = aims.iter().find(|attribute| book.trait_label(**attribute) == event.value()).copied() {
                                    pick_aim(attribute);
                                }
                            }
                        },
                        option { value: "{NONE}", selected: aim.is_none(), disabled: true, "{NONE}" }
                        for attribute in aims.iter().copied() {
                            option { value: "{book.trait_label(attribute)}", selected: aim == Some(attribute), "{book.trait_label(attribute)}" }
                        }
                    }
                }
            }
            label { class: "orb-row",
                span { class: "orb-label", "Grade" }
                select { class: "combo orb-pick", value: "{grade_value}", disabled: shut,
                    onchange: {
                        let grades = grades.clone();

                        move |event| {
                            if let Some(picked) = grades.iter().find(|grade| GRADES.get(**grade).copied() == Some(event.value().as_str())).copied() {
                                pick_grade(picked);
                            }
                        }
                    },
                    option { value: "{NONE}", selected: grade.is_none(), disabled: true, "{NONE}" }
                    for held_grade in grades.iter().copied() {
                        option { value: "{GRADES.get(held_grade).copied().unwrap_or(NONE)}", selected: grade == Some(held_grade), "{GRADES.get(held_grade).copied().unwrap_or(NONE)}" }
                    }
                }
            }
            button { class: "btn btn-danger btn-popup-action", disabled: held.is_none(), onclick: move |_| onpick.call(None), "{NONE}" }
        }
    }
}
