use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use iced::alignment::Vertical;
use iced::widget::image::Handle;
use iced::border::Radius;
use iced::widget::{button, column, container, image as iced_image, pick_list, row, rule, text, Space, Stack};
use iced::{Background, Border, Color, Element, Length, Padding, Task, Theme};

use foundry::common::files::formats::SpriteSheet as CoreSpriteSheet;
use foundry::common::layout;
use foundry::systems::combat::{Mark, NameBook};
use foundry::systems::statblock::mark_ring;
use foundry::domains::cat::orbs::{self as orb, effect_names, Allowance, Kind, GRADES, LAYERS, PLAIN_FACE};
use foundry::Vault;
use image::{imageops, RgbaImage};
use codex::cat::unit::Equipment;

use crate::app::theme;
use crate::common::{ensure_sheet_loaded, SpriteSheet};
use crate::widget::darken;

const ROW_SPACING: f32 = 8.0;
const LABEL_WIDTH: f32 = 44.0;
const PICK_WIDTH: f32 = 230.0;
const PICK_TEXT: f32 = 12.0;
const POPUP_PADDING: f32 = 10.0;
const OVERSAMPLE: f32 = 2.0;
const BEST_GRADE: usize = 4;
const IDLE_PADDING: f32 = 5.0;
const PLUS_REACH: f32 = 12.0;
const PLUS_STROKE: f32 = 2.0;
const NONE: &str = "None";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Face {
    pub orb: Option<u32>,
    pub shut: bool,
    pub dim: bool,
    pub ringed: bool,
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Attribute,
    Effect,
    Grade,
}

impl Layer {
    const ALL: [Self; 3] = [Self::Attribute, Self::Effect, Self::Grade];

    fn sheet(self) -> &'static str {
        LAYERS[self as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    content: i32,
    label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aim {
    attribute: i32,
    label: String,
}

impl std::fmt::Display for Aim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grade(usize);

impl std::fmt::Display for Grade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(GRADES.get(self.0).copied().unwrap_or("?"))
    }
}

#[derive(Clone)]
pub enum Message {
    Sheet(Layer, usize, Option<CoreSpriteSheet>),
    Effect(usize, Choice),
    Aim(usize, Aim),
    Grade(usize, Grade),
    Clear(usize),
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sheet(layer, index, _) => write!(f, "Sheet({layer:?}, {index})"),
            Self::Effect(slot, choice) => write!(f, "Effect({slot}, {choice})"),
            Self::Aim(slot, aim) => write!(f, "Aim({slot}, {aim})"),
            Self::Grade(slot, grade) => write!(f, "Grade({slot}, {grade})"),
            Self::Clear(slot) => write!(f, "Clear({slot})"),
        }
    }
}

pub enum Outcome {
    Keep,
    Equip(usize, Option<u32>),
}

#[derive(Default)]
pub struct State {
    orbs: Arc<Vec<Equipment>>,
    kinds: Vec<Kind>,
    choices: Vec<Choice>,
    sheets: [Vec<SpriteSheet>; 3],
    drawn: RefCell<HashMap<(u32, u32, bool, bool), Handle>>,
}

impl State {
    pub fn retable(&mut self, vault: &Vault) -> Task<Message> {
        if Arc::ptr_eq(&self.orbs, &vault.vds.cats.orbs(&vault.vfs)) {
            return Task::none();
        }

        self.load(vault)
    }

    pub fn load(&mut self, vault: &Vault) -> Task<Message> {
        let vfs = &vault.vfs;
        let effects = effect_names(vfs);

        self.orbs = vault.vds.cats.orbs(vfs);
        self.kinds = orb::kinds(&self.orbs);
        self.choices = orb::effects(&self.kinds)
            .into_iter()
            .map(|content| Choice { content, label: label(&effects, content) })
            .collect();

        self.drawn.borrow_mut().clear();

        Task::batch(Layer::ALL.into_iter().enumerate().map(|(slot, layer)| {
            for sheet in &mut self.sheets[slot] {
                sheet.mark_stale();
            }

            ensure_sheet_loaded(&mut self.sheets[slot], vfs, layer.sheet(), false)
                .map(move |(index, sheet)| Message::Sheet(layer, index, sheet))
        }))
    }

    pub fn update(&mut self, message: Message, worn: &[Option<u32>], allowance: &Allowance, names: &NameBook) -> Outcome {
        let at = |slot: usize| worn.get(slot).copied().flatten();

        match message {
            Message::Sheet(layer, index, sheet) => {
                let slot = layer as usize;

                if let Some(target) = self.sheets[slot].get_mut(index) {
                    target.apply(sheet);
                    self.drawn.borrow_mut().clear();
                }

                Outcome::Keep
            }
            Message::Effect(slot, choice) => {
                let held = at(slot);
                let grade = held.and_then(|orb| orb::grade(&self.orbs, orb)).unwrap_or(BEST_GRADE);
                let aimed = held.and_then(|orb| orb::kind(&self.orbs, orb)).and_then(|kind| kind.attribute);
                let offered = self.aims(choice.content, allowance, names);
                let attribute = offered.iter().find(|aim| Some(aim.attribute) == aimed).or_else(|| offered.first()).map(|aim| aim.attribute);

                Outcome::Equip(slot, orb::pick(&self.orbs, Kind { content: choice.content, attribute }, grade))
            }
            Message::Aim(slot, aim) => {
                let held = at(slot);
                let Some(kind) = held.and_then(|orb| orb::kind(&self.orbs, orb)) else {
                    return Outcome::Keep;
                };
                let grade = held.and_then(|orb| orb::grade(&self.orbs, orb)).unwrap_or(BEST_GRADE);

                Outcome::Equip(slot, orb::pick(&self.orbs, Kind { attribute: Some(aim.attribute), ..kind }, grade))
            }
            Message::Grade(slot, grade) => {
                let Some(kind) = at(slot).and_then(|orb| orb::kind(&self.orbs, orb)) else {
                    return Outcome::Keep;
                };

                Outcome::Equip(slot, orb::pick(&self.orbs, kind, grade.0))
            }
            Message::Clear(slot) => Outcome::Equip(slot, None),
        }
    }

    fn aims(&self, content: i32, allowance: &Allowance, names: &NameBook) -> Vec<Aim> {
        orb::attributes(&self.kinds, content)
            .into_iter()
            .filter(|attribute| allowance.permits(Kind { content, attribute: Some(*attribute) }))
            .map(|attribute| Self::aim(attribute, names))
            .collect()
    }

    fn aim(attribute: i32, names: &NameBook) -> Aim {
        let label = usize::try_from(attribute)
            .ok()
            .and_then(|index| names.orb_trait(index))
            .map_or_else(|| format!("Trait {attribute}"), str::to_owned);

        Aim { attribute, label }
    }

    fn cut(&self, layer: Layer, index: i32) -> Option<RgbaImage> {
        let index = usize::try_from(index).ok()?;

        self.sheets[layer as usize].iter().find_map(|sheet| sheet.core.crop(index))
    }

    fn drawn(&self, orb: u32, edge: u32, dim: bool, lit: bool) -> Option<Handle> {
        if let Some(held) = self.drawn.borrow().get(&(orb, edge, dim, lit)) {
            return Some(held.clone());
        }

        let held = self.orbs.get(orb as usize)?;
        let mut face = self.cut(Layer::Attribute, held.attribute.unwrap_or(PLAIN_FACE))?;

        for (layer, index) in [(Layer::Effect, held.content), (Layer::Grade, held.grade_id)] {
            if let Some(over) = index.and_then(|index| self.cut(layer, index)) {
                let (across, down) = (face.width().saturating_sub(over.width()) / 2, face.height().saturating_sub(over.height()) / 2);

                imageops::overlay(&mut face, &over, i64::from(across), i64::from(down));
            }
        }

        let mut scaled = imageops::resize(&face, edge, edge, imageops::FilterType::Lanczos3);

        if dim {
            darken(&mut scaled);
        }

        if lit && let Some(ring) = mark_ring(Mark::Hit, edge, edge) {
            imageops::overlay(&mut scaled, &ring, 0, 0);
        }

        let handle = Handle::from_rgba(edge, edge, scaled.into_raw());

        self.drawn.borrow_mut().insert((orb, edge, dim, lit), handle.clone());

        Some(handle)
    }

    pub fn catalog(&self) -> &[Equipment] {
        &self.orbs
    }

    pub fn picture<'a, M: 'a>(&self, orb: u32, size: f32) -> Element<'a, M> {
        self.shaded(orb, size, false, false)
    }

    pub fn shaded<'a, M: 'a>(&self, orb: u32, size: f32, dim: bool, lit: bool) -> Element<'a, M> {
        let edge = ((size * OVERSAMPLE).round() as u32).max(1);

        self.drawn(orb, edge, dim, lit).map_or_else(
            || Space::new().width(Length::Fixed(size)).height(Length::Fixed(size)).into(),
            |handle| iced_image(handle).width(Length::Fixed(size)).height(Length::Fixed(size)).into(),
        )
    }

    fn tile<'a, M: 'a>(&self, face: Face, status: button::Status) -> Element<'a, M> {
        let inner = layout::ORB_TILE - layout::ORB_RIM * 2.0;
        let alert = face.shut && face.orb.is_some();
        let mut parts: Vec<Element<'a, M>> = vec![Space::new().width(Length::Fixed(inner)).height(Length::Fixed(inner)).into()];

        match face.orb {
            Some(orb) => parts.push(container(self.shaded(orb, layout::ORB_SIZE, face.dim || face.shut, face.ringed && !face.shut)).center(Length::Fixed(inner)).into()),
            None if !face.shut => parts.extend([bar(PLUS_REACH, PLUS_STROKE, inner), bar(PLUS_STROKE, PLUS_REACH, inner)]),
            None => {}
        }

        if face.shut {
            let tag = container(text(orb::gate_tag()).size(layout::ORB_TAG_SIZE)).center_x(Length::Fixed(layout::ORB_TAG_WIDTH)).center_y(Length::Fixed(layout::ORB_TAG_HEIGHT)).style(move |theme: &Theme| container::Style {
                background: alert.then(|| Background::Color(theme.palette().danger)),
                text_color: Some(if alert { Color::WHITE } else { theme::weak_text_color(theme) }),
                border: Border { radius: Radius::from(layout::RADIUS_SM), ..Border::default() },
                ..container::Style::default()
            });
            parts.push(container(tag).center(Length::Fixed(inner)).into());
        }

        container(Stack::with_children(parts))
            .padding(layout::ORB_RIM)
            .style(move |theme: &Theme| {
                let palette = theme.extended_palette();
                let base = palette.background.base;
                let keep = 1.0 - layout::ORB_SHADE;
                let ring = match status {
                    button::Status::Hovered => palette.background.strongest.color,
                    button::Status::Pressed => palette.background.weak.color,
                    _ => palette.background.strong.color,
                };

                container::Style {
                    background: Some(Background::Color(Color { r: base.color.r * keep, g: base.color.g * keep, b: base.color.b * keep, a: 1.0 })),
                    text_color: Some(base.text),
                    border: Border { color: if alert { theme.palette().danger } else { ring }, width: layout::ORB_RIM, radius: Radius::from(layout::ORB_TILE / 2.0) },
                    ..container::Style::default()
                }
            })
            .into()
    }

    pub fn pile<'a, M: 'a>(&self, faces: &[Face], status: button::Status) -> Element<'a, M> {
        let mut parts: Vec<Element<'a, M>> = vec![Space::new().width(Length::Fixed(orb::spread(faces.len()))).height(Length::Fixed(layout::ORB_TILE)).into()];

        for (face, tile) in faces.iter().zip(orb::tiles(faces.len())) {
            parts.push(container(self.tile(*face, status)).padding(Padding { left: tile.left, ..Padding::ZERO }).into());
        }

        Stack::with_children(parts).into()
    }

    fn set<'a>(&'a self, slot: usize, face: Face, allowance: &Allowance, names: &NameBook) -> Element<'a, Message> {
        let held = face.orb;
        let kind = held.and_then(|orb| orb::kind(&self.orbs, orb));
        let offered: Vec<Choice> = self
            .choices
            .iter()
            .filter(|choice| orb::attributes(&self.kinds, choice.content).is_empty() || !self.aims(choice.content, allowance, names).is_empty())
            .cloned()
            .collect();
        let chosen = kind.and_then(|kind| offered.iter().find(|choice| choice.content == kind.content)).cloned();
        let aims = kind.map_or_else(Vec::new, |kind| self.aims(kind.content, allowance, names));
        let aim = kind.and_then(|kind| kind.attribute).map(|attribute| Self::aim(attribute, names));
        let grades: Vec<Grade> = kind.map_or_else(Vec::new, |kind| {
            let mut offered: Vec<Grade> = orb::grades(&self.orbs, kind).into_iter().map(|(grade, _)| Grade(grade)).collect();

            offered.sort_by_key(|grade| grade.0);
            offered
        });
        let grade = held.and_then(|orb| orb::grade(&self.orbs, orb)).map(Grade);
        let idle = |shown: Option<String>| -> Element<'a, Message> {
            container(text(shown.unwrap_or_else(|| NONE.to_owned())).size(PICK_TEXT).style(|theme: &Theme| text::Style { color: Some(theme::weak_text_color(theme)) }))
                .padding(IDLE_PADDING)
                .width(Length::Fixed(PICK_WIDTH))
                .style(theme::combo_box_idle)
                .into()
        };
        let effect_pick: Element<'a, Message> = if face.shut {
            idle(chosen.map(|choice| choice.label))
        } else {
            pick_list(offered, chosen, move |choice| Message::Effect(slot, choice)).placeholder(NONE).width(Length::Fixed(PICK_WIDTH)).text_size(PICK_TEXT).style(theme::combo_box).menu_style(theme::combo_box_menu).into()
        };
        let trait_pick: Element<'a, Message> = if face.shut || aims.is_empty() {
            idle(aim.map(|aim| aim.label))
        } else {
            pick_list(aims, aim, move |aim| Message::Aim(slot, aim)).placeholder(NONE).width(Length::Fixed(PICK_WIDTH)).text_size(PICK_TEXT).style(theme::combo_box).menu_style(theme::combo_box_menu).into()
        };
        let grade_pick: Element<'a, Message> = if face.shut {
            idle(grade.map(|grade| grade.to_string()))
        } else {
            pick_list(grades, grade, move |grade| Message::Grade(slot, grade)).placeholder(NONE).width(Length::Fixed(PICK_WIDTH)).text_size(PICK_TEXT).style(theme::combo_box).menu_style(theme::combo_box_menu).into()
        };
        let line = |label: &'static str, pick: Element<'a, Message>| row![text(label).size(PICK_TEXT).width(Length::Fixed(LABEL_WIDTH)), pick].spacing(ROW_SPACING).align_y(Vertical::Center);

        column![
            line("Type", effect_pick),
            line("Trait", trait_pick),
            line("Grade", grade_pick),
            theme::sized_button(NONE, theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button).on_press_maybe(held.map(|_| Message::Clear(slot))),
        ]
            .spacing(ROW_SPACING)
            .align_x(iced::Alignment::Center)
            .into()
    }

    pub fn view<'a>(&'a self, faces: &[Face], allowance: &Allowance, names: &NameBook) -> Element<'a, Message> {
        let mut body = column![self.pile(faces, button::Status::Active)].spacing(ROW_SPACING).align_x(iced::Alignment::Center).width(Length::Fill).padding(POPUP_PADDING);

        for (slot, face) in faces.iter().enumerate() {
            if slot > 0 {
                body = body.push(rule::horizontal(1));
            }

            body = body.push(self.set(slot, *face, allowance, names));
        }

        body.into()
    }
}

fn bar<'a, M: 'a>(width: f32, height: f32, room: f32) -> Element<'a, M> {
    let ink = container(Space::new().width(Length::Fixed(width)).height(Length::Fixed(height))).style(|theme: &Theme| container::Style {
        background: Some(Background::Color(theme.extended_palette().background.base.text)),
        ..container::Style::default()
    });

    container(ink).center(Length::Fixed(room)).into()
}

fn label(effects: &[String], content: i32) -> String {
    usize::try_from(content)
        .ok()
        .and_then(|index| effects.get(index))
        .filter(|name| !name.is_empty())
        .map_or_else(|| format!("Effect {content}"), Clone::clone)
}
