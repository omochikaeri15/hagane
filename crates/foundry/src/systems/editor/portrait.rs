#[cfg(feature = "mods")]
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use codex::graphics::animate::{resolve_frame, FrameData};
use codex::graphics::rig::{Animation, BoundingBox, Rig};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{imageops, RgbaImage};
use tracing::{info, warn};

use crate::common::assets;
use crate::domains::mods;
use crate::systems::animation::{alpha, paint, MotionSet, Role};
use crate::{Source, Vfs};

const DEPLOY: Window = Window { x: 9, y: 21, width: 110, height: 85 };
const BANNER: Window = Window { x: 13, y: 1, width: 298, height: 112 };
const BOX: Window = Window { x: 0, y: 0, width: 64, height: 64 };

const DEPLOY_FOCUS: Focus = Focus { x: 55.0, y: 42.5, width: 100.0, height: 75.0 };
const BANNER_FOCUS: Focus = Focus { x: 72.0, y: 56.0, width: 140.0, height: 108.0 };
const BOX_FOCUS: Focus = Focus { x: 32.0, y: 32.0, width: 64.0, height: 64.0 };

const BANNER_SHELF: f32 = 69.0;
const BANNER_NOTCH: f32 = 175.5;
const BANNER_FOOT: f32 = 132.5;

const FEWEST_SAMPLES: f32 = 2.0;
const MOST_SAMPLES: f32 = 4.0;
const SMALLEST_ZOOM: f32 = 0.01;
const BACKDROP_SAMPLES: u32 = 2;

const PROBE: f32 = 512.0;
const PROBE_PASSES: usize = 4;
const SETTLED: f32 = 0.9;
const LIT: u8 = 16;

const SOFT: std::ops::RangeInclusive<u8> = 9..=246;
const CRISP_SHARE: usize = 200;
const PIXEL_SHARE: usize = 50;
const SHARPEST: u32 = 4;
const SHARP_SIDE: u32 = 8192;
const SHARP_AREA: u64 = 8_388_608;

type Ramp = [(u32, [u32; 3]); 3];

const GOLD: Ramp = [(0, [61, 42, 0]), (106, [206, 145, 0]), (255, [255, 255, 255])];
const EMBER: Ramp = [(0, [67, 22, 0]), (106, [193, 140, 48]), (255, [255, 255, 255])];
const GRAY_CHROMA: u32 = 20;
const CHROMA_FADE: u32 = 40;

const GLOW_COLOR: [u8; 3] = [255, 240, 135];
const GLOW_REACH: usize = 10;
const GLOW_FADE: [f32; GLOW_REACH + 1] = [1.0, 0.92, 0.77, 0.55, 0.37, 0.225, 0.155, 0.085, 0.05, 0.022, 0.0];

pub fn poses(mut set: MotionSet) -> MotionSet {
    let own = set.motions.iter().find(|motion| motion.file.is_none()).map(|motion| Arc::clone(&motion.rig));

    set.motions.retain(|motion| own.as_ref().is_some_and(|rig| rig.id == motion.rig.id));

    set
}

pub fn resting(set: &MotionSet) -> Option<Source> {
    let idle = set.motions.iter().find(|motion| motion.role == Some(Role::Idle));

    idle.or_else(|| set.motions.first()).and_then(|motion| motion.file.clone())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Deploy(usize),
    Banner(usize),
    Enemy,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tint {
    Yellow,
    Red,
}

impl Tint {
    pub fn label(self) -> &'static str {
        match self {
            Tint::Yellow => "Yellow Tint",
            Tint::Red => "Red Tint",
        }
    }

    fn ramp(self) -> &'static Ramp {
        match self {
            Tint::Yellow => &GOLD,
            Tint::Red => &EMBER,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Window {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy)]
struct Focus {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Style {
    pub fn size(self) -> (u32, u32) {
        match self {
            Style::Deploy(_) => (128, 128),
            Style::Banner(_) => (512, 128),
            Style::Enemy => (64, 64),
        }
    }

    pub fn window(self) -> Window {
        match self {
            Style::Deploy(_) => DEPLOY,
            Style::Banner(_) => BANNER,
            Style::Enemy => BOX,
        }
    }

    pub fn outline(self) -> Vec<(f32, f32)> {
        let window = self.window();
        let (width, height) = (window.width as f32, window.height as f32);

        match self {
            Style::Banner(_) => vec![
                (0.0, 0.0),
                (width, 0.0),
                (width, BANNER_SHELF),
                (BANNER_NOTCH, BANNER_SHELF),
                (BANNER_FOOT, height),
                (0.0, height),
            ],
            Style::Deploy(_) | Style::Enemy => vec![(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)],
        }
    }

    pub fn glows(self) -> bool {
        matches!(self, Style::Banner(form) if form > 2)
    }

    pub fn tint(self) -> Option<Tint> {
        match self {
            Style::Deploy(0) | Style::Banner(0) | Style::Enemy => None,
            Style::Deploy(1 | 2) | Style::Banner(1 | 2) => Some(Tint::Yellow),
            Style::Deploy(_) | Style::Banner(_) => Some(Tint::Red),
        }
    }

    fn mirrored(self) -> bool {
        !matches!(self, Style::Enemy)
    }

    fn focus(self) -> Focus {
        match self {
            Style::Deploy(_) => DEPLOY_FOCUS,
            Style::Banner(_) => BANNER_FOCUS,
            Style::Enemy => BOX_FOCUS,
        }
    }
}

pub struct Plate {
    ground: RgbaImage,
    wash: Option<RgbaImage>,
    frame: Option<RgbaImage>,
}

impl Plate {
    pub fn load(style: Style) -> Option<Plate> {
        let window = style.window();

        match style {
            Style::Deploy(form) => {
                let ground = match form {
                    0 => assets::UNI_NORMAL,
                    1 => assets::UNI_EVOLVED,
                    2 => assets::UNI_TRUE,
                    _ => assets::UNI_ULTRA,
                };

                Some(Plate { ground: layer(ground, window)?, wash: None, frame: Some(layer(assets::UNI_FRAME, window)?) })
            }
            Style::Banner(form) => {
                let (ground, wash) = match form {
                    0 => (assets::UDI_NORMAL, Some(assets::UDI_NORMAL)),
                    1 => (assets::UDI_EVOLVED, Some(assets::UDI_EVOLVED)),
                    2 => (assets::UDI_TRUE, Some(assets::UDI_EVOLVED)),
                    _ => (assets::UDI_ULTRA, None),
                };

                let wash = match wash {
                    Some(bytes) => Some(layer(bytes, window)?),
                    None => None,
                };

                Some(Plate { ground: layer(ground, window)?, wash, frame: None })
            }
            Style::Enemy => None,
        }
    }

    fn compose(&self, sprite: &Sampled, glow: Option<&[u8]>) -> RgbaImage {
        let mut drawn = self.ground.clone();
        let width = drawn.width() as usize;
        let margin = (sprite.width - width) / 2;
        let wash = self.wash.as_ref().map(|wash| wash.as_chunks::<4>().0);
        let frame = self.frame.as_ref().map(|frame| frame.as_chunks::<4>().0);

        for (at, pixel) in drawn.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if let Some(edge) = frame.and_then(|frame| frame.get(at)).filter(|edge| edge[3] > 0) {
                *pixel = *edge;

                continue;
            }

            if pixel[3] == 0 {
                continue;
            }

            let seat = (at / width + margin) * sprite.width + at % width + margin;

            if let Some(lit) = glow.and_then(|glow| glow.get(seat)).copied().map(u32::from).filter(|lit| *lit > 0) {
                for (value, shine) in pixel.iter_mut().zip(GLOW_COLOR) {
                    *value = ((u32::from(*value) * (255 - lit) + u32::from(shine) * lit + 127) / 255) as u8;
                }
            }

            let Some(texel) = sprite.texels.get(seat).filter(|texel| **texel != [0; 4]) else {
                continue;
            };

            let tint = wash.and_then(|wash| wash.get(at)).copied().unwrap_or([u8::MAX; 4]);
            let bare = sprite.full.saturating_sub(texel[3]);

            for channel in 0..3 {
                let mixed = u32::from(pixel[channel]) * bare + texel[channel] * u32::from(tint[channel]);

                pixel[channel] = ((mixed + sprite.full / 2) / sprite.full).min(255) as u8;
            }
        }

        drawn
    }
}

fn layer(bytes: &[u8], window: Window) -> Option<RgbaImage> {
    let whole = image::load_from_memory(bytes)
        .inspect_err(|err| warn!("A portrait layer could not be decoded: {}", err))
        .ok()?
        .to_rgba8();

    Some(imageops::crop_imm(&whole, window.x, window.y, window.width, window.height).to_image())
}

pub struct Subject {
    rig: Arc<Rig>,
    rest: Option<Arc<Animation>>,
    pixels: OnceLock<bool>,
    sharp: OnceLock<Option<Arc<RgbaImage>>>,
}

impl Subject {
    pub fn new(rig: Arc<Rig>, rest: Option<Arc<Animation>>) -> Subject {
        Subject { rig, rest, pixels: OnceLock::new(), sharp: OnceLock::new() }
    }

    fn pixels(&self) -> bool {
        *self.pixels.get_or_init(|| {
            let (soft, solid) = self.softness(&resolve_frame(&self.rig, self.rest.as_deref(), 0, None));

            solid > 0 && soft * PIXEL_SHARE <= solid
        })
    }

    fn softness(&self, parts: &[FrameData]) -> (usize, usize) {
        let Some(sheet) = self.plain() else {
            return (0, 0);
        };

        let mut used: Vec<usize> = parts.iter().filter(|part| plain(part)).map(|part| part.sprite_index).collect();

        used.sort_unstable();
        used.dedup();

        used.into_iter()
            .filter_map(|index| self.rig.sheet.cuts.get(index))
            .map(|cut| softness(sheet, (cut.x, cut.y), (cut.width, cut.height)))
            .fold((0, 0), |held, next| (held.0 + next.0, held.1 + next.1))
    }

    pub fn shows(&self, rig: &Arc<Rig>) -> bool {
        Arc::ptr_eq(&self.rig, rig)
    }

    fn plain(&self) -> Option<&Arc<RgbaImage>> {
        self.rig.sheet.image_data.as_ref()
    }

    fn sharp(&self) -> Option<&Arc<RgbaImage>> {
        self.sharp.get_or_init(|| self.plain().map(sharpened)).as_ref()
    }
}

fn sharpened(sheet: &Arc<RgbaImage>) -> Arc<RgbaImage> {
    let (width, height) = sheet.dimensions();
    let area = u64::from(width) * u64::from(height);

    let factor = (2..=SHARPEST)
        .rev()
        .find(|factor| width.max(height) * factor <= SHARP_SIDE && area * u64::from(factor * factor) <= SHARP_AREA)
        .filter(|_| area > 0);

    let Some(factor) = factor else {
        return Arc::clone(sheet);
    };

    let mut pixels = Vec::with_capacity(sheet.len() * (factor * factor) as usize);

    for row in sheet.as_chunks::<4>().0.chunks_exact(width as usize) {
        let start = pixels.len();

        for texel in row {
            for _ in 0..factor {
                pixels.extend_from_slice(texel);
            }
        }

        let end = pixels.len();

        for _ in 1..factor {
            pixels.extend_from_within(start..end);
        }
    }

    RgbaImage::from_raw(width * factor, height * factor, pixels).map_or_else(|| Arc::clone(sheet), Arc::new)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Grain {
    Smooth,
    Pixels,
    Hard,
}

struct Cast {
    parts: Vec<FrameData>,
    grain: OnceLock<Grain>,
}

#[derive(Clone)]
pub struct Pose {
    subject: Arc<Subject>,
    motion: Option<Arc<Animation>>,
    frame: i32,
    offset: Option<usize>,
    cast: Arc<Cast>,
}

impl Pose {
    pub fn new(style: Style, subject: Arc<Subject>, motion: Option<Arc<Animation>>, frame: i32, offset: Option<usize>) -> Pose {
        let mut parts = resolve_frame(&subject.rig, motion.as_deref(), frame, offset);

        paint::flatten_glow(&mut parts);

        if style.mirrored() {
            parts.iter_mut().for_each(mirror);
        }

        Pose { subject, motion, frame, offset, cast: Arc::new(Cast { parts, grain: OnceLock::new() }) }
    }

    pub fn holds(&self, rig: &Arc<Rig>, motion: Option<&Arc<Animation>>, frame: i32, offset: Option<usize>) -> bool {
        let kept = match (self.motion.as_ref(), motion) {
            (Some(held), Some(wanted)) => Arc::ptr_eq(held, wanted),
            (None, None) => true,
            _ => false,
        };

        kept && self.frame == frame && self.offset == offset && self.subject.shows(rig)
    }

    pub fn matches(&self, other: &Pose) -> bool {
        Arc::ptr_eq(&self.cast, &other.cast)
    }

    pub fn parts(&self) -> &[FrameData] {
        &self.cast.parts
    }

    pub fn sheet(&self) -> Option<&Arc<RgbaImage>> {
        match self.grain() {
            Grain::Smooth => self.subject.plain(),
            Grain::Pixels | Grain::Hard => self.subject.sharp(),
        }
    }

    fn grain(&self) -> Grain {
        *self.cast.grain.get_or_init(|| {
            if !self.subject.pixels() {
                return Grain::Smooth;
            }

            let (soft, solid) = self.subject.softness(self.parts());
            let settled = self.parts().iter().all(|part| part.opacity <= 0.0 || plain(part));

            match settled && soft * CRISP_SHARE <= solid {
                true => Grain::Hard,
                false => Grain::Pixels,
            }
        })
    }
}

fn mirror(part: &mut FrameData) {
    for at in [0, 3, 6] {
        part.final_matrix[at] = -part.final_matrix[at];
    }
}

fn plain(part: &FrameData) -> bool {
    part.opacity >= 1.0 && part.glow == 0
}

fn softness(sheet: &RgbaImage, at: (i32, i32), size: (i32, i32)) -> (usize, usize) {
    let within = |value: i32, limit: u32| value.clamp(0, limit as i32) as usize;
    let (left, right) = (within(at.0, sheet.width()), within(at.0.saturating_add(size.0), sheet.width()));
    let (top, bottom) = (within(at.1, sheet.height()), within(at.1.saturating_add(size.1), sheet.height()));

    if left >= right || top >= bottom {
        return (0, 0);
    }

    sheet
        .as_chunks::<4>()
        .0
        .chunks_exact(sheet.width() as usize)
        .take(bottom)
        .skip(top)
        .flat_map(|row| &row[left..right])
        .fold((0, 0), |(soft, solid), texel| match texel[3] {
            alpha if SOFT.contains(&alpha) => (soft + 1, solid),
            alpha if alpha > *SOFT.end() => (soft, solid + 1),
            _ => (soft, solid),
        })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Square {
    pub x: f32,
    pub y: f32,
    pub side: f32,
}

impl Square {
    fn around(seen: &BoundingBox) -> Square {
        let side = seen.width().max(seen.height());

        Square { x: seen.center().0 - side / 2.0, y: seen.max_y - side, side }
    }
}

fn opening(style: Style, pose: &Pose) -> Option<View> {
    let seen = seen(pose)?;
    let (window, focus) = (style.window(), style.focus());

    if style == Style::Enemy {
        let square = Square::around(&seen);

        return Some(View { x: square.x + square.side / 2.0, y: square.y + square.side / 2.0, zoom: focus.width / square.side });
    }

    let zoom = (focus.width / seen.width()).min(focus.height / seen.height());
    let (x, y) = seen.center();

    Some(View {
        x: x + (window.width as f32 / 2.0 - focus.x) / zoom,
        y: y + (window.height as f32 / 2.0 - focus.y) / zoom,
        zoom,
    })
}

fn extent(parts: &[FrameData]) -> Option<BoundingBox> {
    parts
        .iter()
        .flat_map(|part| {
            let matrix = &part.final_matrix;

            (0..4).map(move |at| {
                let (x, y) = (part.vertices[2 * at], part.vertices[2 * at + 1]);

                (matrix[0] * x + matrix[3] * y + matrix[6], matrix[1] * x + matrix[4] * y + matrix[7])
            })
        })
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .map(|(x, y)| BoundingBox { min_x: x, min_y: y, max_x: x, max_y: y })
        .reduce(|held, next| held.union(&next))
}

fn lit(sheet: Option<&RgbaImage>, parts: &[FrameData], area: &BoundingBox) -> Option<BoundingBox> {
    let span = area.width().max(area.height());

    if span <= 0.0 {
        return None;
    }

    let zoom = PROBE / span;
    let width = (area.width() * zoom).ceil().clamp(1.0, PROBE) as u32;
    let height = (area.height() * zoom).ceil().clamp(1.0, PROBE) as u32;
    let projection = paint::export_view_proj(width as f32, height as f32, area.min_x, area.min_y, zoom);
    let pixels = paint::draw_parts(sheet, parts, &projection, [0; 4], width, height);

    let shines = |texel: &[u8; 4]| texel.iter().any(|value| *value >= LIT);
    let (mut left, mut right, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);

    for (at, row) in pixels.as_chunks::<4>().0.chunks_exact(width as usize).enumerate() {
        let Some(first) = row.iter().position(shines) else {
            continue;
        };

        left = left.min(first);
        right = right.max(row.iter().rposition(shines).unwrap_or(first) + 1);
        top = top.min(at);
        bottom = at + 1;
    }

    (right > 0).then(|| BoundingBox {
        min_x: area.min_x + left as f32 / zoom,
        min_y: area.min_y + top as f32 / zoom,
        max_x: area.min_x + right as f32 / zoom,
        max_y: area.min_y + bottom as f32 / zoom,
    })
}

fn seen(pose: &Pose) -> Option<BoundingBox> {
    let sheet = pose.sheet().map(Arc::as_ref);
    let mut area = extent(pose.parts())?;

    for _ in 0..PROBE_PASSES {
        let found = lit(sheet, pose.parts(), &area)?;
        let (was, now) = (area.width().max(area.height()), found.width().max(found.height()));

        if now >= was * SETTLED {
            return Some(found);
        }

        let cell = was / PROBE;

        area = BoundingBox {
            min_x: found.min_x - cell,
            min_y: found.min_y - cell,
            max_x: found.max_x + cell,
            max_y: found.max_y + cell,
        };
    }

    Some(area)
}

struct Cut {
    left: f32,
    top: f32,
    zoom: f32,
    width: u32,
    height: u32,
}

fn shades(ramp: &Ramp) -> [[u32; 3]; 256] {
    std::array::from_fn(|light| {
        let light = light as u32;
        let [start, middle, end] = *ramp;
        let (from, to) = if light < middle.0 { (start, middle) } else { (middle, end) };
        let (step, span) = (light - from.0, to.0 - from.0);

        std::array::from_fn(|channel| (from.1[channel] * (span - step) + to.1[channel] * step + span / 2) / span)
    })
}

struct Sampled {
    texels: Vec<[u32; 4]>,
    width: usize,
    full: u32,
}

impl Sampled {
    fn solid(&self, texel: &[u32; 4]) -> bool {
        texel[3] * 2 >= self.full
    }

    fn tint(&mut self, ramp: &Ramp) {
        let shades = shades(ramp);

        for texel in &mut self.texels {
            let [red, green, blue, alpha] = *texel;
            let (high, low) = (red.max(green).max(blue), red.min(green).min(blue));

            if alpha == 0 || high > alpha {
                continue;
            }

            let vivid = ((high - low) * 255 / alpha).saturating_sub(GRAY_CHROMA).min(CHROMA_FADE);

            if vivid == CHROMA_FADE {
                continue;
            }

            let light = (red * 299 + green * 587 + blue * 114) / 1000 * 255 / alpha;
            let shade = shades[light.min(255) as usize];

            for (value, toned) in texel.iter_mut().zip(shade) {
                *value = (toned * alpha / 255 * (CHROMA_FADE - vivid) + *value * vivid) / CHROMA_FADE;
            }
        }
    }

    fn harden(&mut self) {
        let full = self.full;

        for texel in &mut self.texels {
            let alpha = texel[3];

            if alpha * 2 < full {
                *texel = [0; 4];

                continue;
            }

            *texel = texel.map(|value| (value * full / alpha).min(full));
        }
    }
}

fn sampled(pose: &Pose, cut: &Cut) -> Sampled {
    let fewest = if pose.grain() == Grain::Smooth { FEWEST_SAMPLES } else { MOST_SAMPLES };
    let samples = (1.0 / cut.zoom).ceil().clamp(fewest, MOST_SAMPLES) as u32;
    let (width, height) = (cut.width * samples, cut.height * samples);
    let projection = paint::export_view_proj(width as f32, height as f32, cut.left, cut.top, cut.zoom * samples as f32);
    let pixels = paint::draw_parts(pose.sheet().map(Arc::as_ref), pose.parts(), &projection, [0; 4], width, height);
    let mut texels = vec![[0; 4]; (cut.width * cut.height) as usize];
    let band = (width * samples) as usize;

    for (target, rows) in texels.chunks_exact_mut(cut.width as usize).zip(pixels.as_chunks::<4>().0.chunks_exact(band)) {
        for row in rows.chunks_exact(width as usize) {
            for (sum, cell) in target.iter_mut().zip(row.chunks_exact(samples as usize)) {
                for texel in cell {
                    for (total, value) in sum.iter_mut().zip(texel) {
                        *total += u32::from(*value);
                    }
                }
            }
        }
    }

    let mut held = Sampled { texels, width: cut.width as usize, full: samples * samples * 255 };

    if pose.grain() == Grain::Hard {
        held.harden();
    }

    held
}

fn glow(sprite: &Sampled) -> Vec<u8> {
    let far = GLOW_REACH + 1;
    let width = sprite.width;
    let fade: [u8; GLOW_REACH * GLOW_REACH + 1] = std::array::from_fn(|squared| (faded((squared as f32).sqrt()) * 255.0).round() as u8);
    let mut drop: Vec<usize> = sprite.texels.iter().map(|texel| if sprite.solid(texel) { 0 } else { far }).collect();

    for at in width..drop.len() {
        drop[at] = drop[at].min(drop[at - width] + 1);
    }

    for at in (0..drop.len().saturating_sub(width)).rev() {
        drop[at] = drop[at].min(drop[at + width] + 1);
    }

    let mut lit = vec![0; drop.len()];

    for (lit, drop) in lit.chunks_exact_mut(width).zip(drop.chunks_exact(width)) {
        if drop.iter().all(|fall| *fall >= far) {
            continue;
        }

        for (x, value) in lit.iter_mut().enumerate() {
            let start = x.saturating_sub(GLOW_REACH);

            let nearest = drop[start..(x + far).min(width)]
                .iter()
                .enumerate()
                .filter(|(_, fall)| **fall < far)
                .map(|(step, fall)| (start + step).abs_diff(x).pow(2) + fall.pow(2))
                .min();

            *value = nearest.and_then(|squared| fade.get(squared)).copied().unwrap_or_default();
        }
    }

    lit
}

fn faded(distance: f32) -> f32 {
    let step = distance.floor() as usize;
    let near = GLOW_FADE.get(step).copied().unwrap_or_default();
    let next = GLOW_FADE.get(step + 1).copied().unwrap_or_default();

    near + (next - near) * distance.fract()
}

#[derive(Clone)]
pub struct Sitting {
    pub style: Style,
    pub pose: Pose,
    pub plate: Option<Arc<Plate>>,
    pub view: View,
    pub tinted: bool,
    pub glowing: bool,
}

pub enum Preview {
    Window(RgbaImage),
    Box(Option<Square>),
}

impl Sitting {
    pub fn matches(&self, other: &Sitting) -> bool {
        self.style == other.style && self.tinted == other.tinted && self.glowing == other.glowing && self.pose.matches(&other.pose) && (self.style == Style::Enemy || self.view == other.view)
    }

    pub fn aimed(mut self) -> Sitting {
        if let Some(view) = opening(self.style, &self.pose) {
            self.view = view;
        }

        self
    }

    pub fn preview(&self) -> Preview {
        self.plate.as_deref().map_or_else(
            || Preview::Box(seen(&self.pose).as_ref().map(Square::around)),
            |plate| Preview::Window(self.composed(plate)),
        )
    }

    pub fn finish(&self) -> Option<Vec<u8>> {
        let image = match self.plate.as_deref() {
            Some(plate) => {
                let (width, height) = self.style.size();
                let window = self.style.window();
                let mut whole = RgbaImage::new(width, height);

                imageops::replace(&mut whole, &self.composed(plate), i64::from(window.x), i64::from(window.y));

                whole
            }
            None => self.boxed()?,
        };

        let mut encoded = Cursor::new(Vec::new());

        image
            .write_with_encoder(PngEncoder::new_with_quality(&mut encoded, CompressionType::Best, FilterType::Adaptive))
            .inspect_err(|err| warn!("A portrait could not be encoded: {}", err))
            .ok()?;

        Some(encoded.into_inner())
    }

    fn composed(&self, plate: &Plate) -> RgbaImage {
        let window = self.style.window();
        let zoom = self.view.zoom.max(SMALLEST_ZOOM);
        let glowing = self.glowing && self.style.glows();
        let margin = if glowing { GLOW_REACH as u32 } else { 0 };
        let (width, height) = (window.width + margin * 2, window.height + margin * 2);

        let mut sprite = sampled(
            &self.pose,
            &Cut {
                left: self.view.x - width as f32 / (2.0 * zoom),
                top: self.view.y - height as f32 / (2.0 * zoom),
                zoom,
                width,
                height,
            },
        );

        if let Some(tint) = self.style.tint().filter(|_| self.tinted) {
            sprite.tint(tint.ramp());
        }

        plate.compose(&sprite, glowing.then(|| glow(&sprite)).as_deref())
    }

    fn boxed(&self) -> Option<RgbaImage> {
        let (width, height) = self.style.size();
        let square = seen(&self.pose).as_ref().map(Square::around)?;
        let zoom = width as f32 / square.side;
        let sprite = sampled(&self.pose, &Cut { left: square.x, top: square.y, zoom, width, height });
        let depth = sprite.full / 255;
        let mut pixels: Vec<u8> = sprite.texels.iter().flatten().map(|value| ((value + depth / 2) / depth).min(255) as u8).collect();

        alpha::straighten(&mut pixels);

        RgbaImage::from_raw(width, height, pixels)
    }

    pub(super) fn backdrop(&self, scale: f32, width: u32, height: u32) -> Option<RgbaImage> {
        if width == 0 || height == 0 {
            return None;
        }

        let zoom = (self.view.zoom * scale).max(SMALLEST_ZOOM);
        let samples = BACKDROP_SAMPLES;
        let (wide, tall) = (width * samples, height * samples);
        let left = self.view.x - width as f32 / (2.0 * zoom);
        let top = self.view.y - height as f32 / (2.0 * zoom);
        let projection = paint::export_view_proj(wide as f32, tall as f32, left, top, zoom * samples as f32);
        let drawn = paint::draw_parts(self.pose.sheet().map(Arc::as_ref), self.pose.parts(), &projection, [0; 4], wide, tall);
        let cells = samples * samples;
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);

        for rows in drawn.as_chunks::<4>().0.chunks_exact((wide * samples) as usize) {
            for column in 0..width as usize {
                let mut sum = [0u32; 4];

                for row in rows.chunks_exact(wide as usize) {
                    for texel in &row[column * samples as usize..(column + 1) * samples as usize] {
                        for (total, value) in sum.iter_mut().zip(texel) {
                            *total += u32::from(*value);
                        }
                    }
                }

                pixels.extend(sum.map(|total| ((total + cells / 2) / cells) as u8));
            }
        }

        alpha::straighten(&mut pixels);

        RgbaImage::from_raw(width, height, pixels)
    }
}

pub(super) fn proof(image: &RgbaImage) -> Option<Vec<u8>> {
    let mut encoded = Cursor::new(Vec::new());

    image
        .write_with_encoder(PngEncoder::new_with_quality(&mut encoded, CompressionType::Fast, FilterType::NoFilter))
        .inspect_err(|err| warn!("A portrait preview could not be encoded: {}", err))
        .ok()?;

    Some(encoded.into_inner())
}

#[cfg(feature = "mods")]
pub fn save(target_mod: Option<&str>, file: &str, game: Option<&Path>, bytes: &[u8]) -> Option<PathBuf> {
    seated(target_mod, file, game, bytes, |path, bytes| fs::write(path, bytes), mods::create)
}

pub fn save_through(vfs: &Vfs, target_mod: Option<&str>, file: &str, game: Option<&Path>, bytes: &[u8]) -> Option<PathBuf> {
    seated(target_mod, file, game, bytes, |path, bytes| vfs.write(path, bytes), |target, name, bytes| mods::lodge(vfs, target, name, bytes))
}

fn seated(
    target_mod: Option<&str>,
    file: &str,
    game: Option<&Path>,
    bytes: &[u8],
    write: impl Fn(&Path, &[u8]) -> io::Result<()>,
    lodge: impl Fn(&str, &str, &[u8]) -> io::Result<PathBuf>,
) -> Option<PathBuf> {
    let Some(target) = target_mod else {
        let Some(path) = game else {
            warn!(file, "The portrait has no game file to write over");

            return None;
        };

        write(path, bytes).inspect_err(|err| warn!(path = %path.display(), "The portrait could not be written: {}", err)).ok()?;
        info!(path = %path.display(), "Wrote a portrait over the game file");

        return Some(path.to_path_buf());
    };

    let placed = lodge(target, file, bytes)
        .inspect_err(|err| warn!(file, target, "The portrait could not be written into the mod: {}", err))
        .ok()?;

    info!(path = %placed.display(), "Wrote a portrait into the mod");

    Some(placed)
}

pub fn index(vfs: &Vfs, target: &str, placed: &Path) {
    if let Err(err) = vfs.publish(target, placed) {
        warn!(path = %placed.display(), "A portrait was written but the index would not take it: {}", err);
    }
}

#[cfg(test)]
mod tests {
    use codex::graphics::rig::{Model, SpriteSheet};

    use super::*;

    const STYLES: [Style; 8] = [
        Style::Deploy(0),
        Style::Deploy(1),
        Style::Deploy(2),
        Style::Deploy(3),
        Style::Banner(0),
        Style::Banner(1),
        Style::Banner(2),
        Style::Banner(3),
    ];

    fn blank(style: Style, texel: [u32; 4]) -> Sampled {
        let window = style.window();

        Sampled { texels: vec![texel; (window.width * window.height) as usize], width: window.width as usize, full: 255 }
    }

    // The outline is what the popup darkens around, so it has to agree with the art itself.
    #[test]
    fn every_plate_fills_its_own_outline() {
        for style in STYLES {
            let plate = Plate::load(style).expect("the layers decode");
            let window = style.window();
            let drawn = plate.compose(&blank(style, [0; 4]), None);

            assert_eq!(drawn.dimensions(), (window.width, window.height));

            let corners = style.outline();

            for (x, y, pixel) in drawn.enumerate_pixels() {
                let (across, down) = (x as f32 + 0.5, y as f32 + 0.5);
                let mut within = false;

                for (at, from) in corners.iter().enumerate() {
                    let to = corners[(at + 1) % corners.len()];

                    if (from.1 > down) != (to.1 > down) && across < (to.0 - from.0) * (down - from.1) / (to.1 - from.1) + from.0 {
                        within = !within;
                    }
                }

                assert_eq!(pixel.0[3] == 255, within, "{style:?} disagrees at {x},{y}");
            }
        }
    }

    // White fur takes the gradient at the edge and black lines stay black, the way shipped banners do.
    #[test]
    fn a_banner_gradient_tints_white_and_leaves_black() {
        let edge = |style: Style, texel: [u32; 4]| *Plate::load(style).expect("layers").compose(&blank(style, texel), None).get_pixel(0, 40);

        for form in 0..3 {
            let white = edge(Style::Banner(form), [255; 4]);

            assert!(white.0[2] < 220, "form {form} left white fur untouched at the edge");
            assert_eq!(&edge(Style::Banner(form), [0, 0, 0, 255]).0[..3], &[0, 0, 0]);
        }

        assert_eq!(edge(Style::Banner(3), [255; 4]).0, [255; 4], "an Ultra banner has no gradient over the unit");
    }

    #[test]
    fn a_deploy_icon_keeps_its_border_over_the_unit() {
        let drawn = Plate::load(Style::Deploy(0)).expect("layers").compose(&blank(Style::Deploy(0), [255; 4]), None);

        assert_eq!(drawn.get_pixel(0, 40).0, [0, 0, 0, 255]);
        assert_eq!(drawn.get_pixel(5, 40).0, [255; 4], "the gradient sits under the unit on a deploy icon");
    }

    #[test]
    fn the_glow_fades_out_around_the_unit() {
        let width = 41;
        let mut sprite = Sampled { texels: vec![[0; 4]; width * width], width, full: 255 };
        sprite.texels[20 * width + 20] = [0, 0, 0, 255];

        let lit = glow(&sprite);
        let along: Vec<u8> = (20..=32).map(|x| lit[20 * width + x]).collect();

        assert_eq!(along[0], 255);
        assert!(along.windows(2).all(|pair| pair[1] <= pair[0]));
        assert_eq!(along[GLOW_REACH], 0);

        // The same distance is lit the same in every direction.
        assert_eq!(lit[20 * width + 25], lit[25 * width + 20]);
        assert_eq!(lit[17 * width + 24], lit[20 * width + 25]);
    }

    // Pixel art has no soft edges of its own, so a half covered pixel is either the unit or the background.
    #[test]
    fn a_crisp_unit_keeps_a_hard_silhouette() {
        let mut sprite = Sampled { texels: vec![[100, 50, 0, 200], [40, 20, 0, 100], [100, 50, 0, 255]], width: 3, full: 255 };

        sprite.harden();

        assert_eq!(sprite.texels, vec![[127, 63, 0, 255], [0; 4], [100, 50, 0, 255]]);
    }

    // Grays run along the form's own ramp, and anything with a real color of its own is left alone.
    #[test]
    fn a_tint_reaches_only_the_gray_parts() {
        let dyed = |texel: [u32; 4]| {
            let mut sprite = Sampled { texels: vec![texel], width: 1, full: 255 };

            sprite.tint(&GOLD);

            sprite.texels[0]
        };

        assert_eq!(dyed([0, 0, 0, 255]), [61, 42, 0, 255]);
        assert_eq!(dyed([106, 106, 106, 255]), [206, 145, 0, 255]);
        assert_eq!(dyed([255; 4]), [255; 4]);
        assert_eq!(dyed([40, 170, 190, 255]), [40, 170, 190, 255]);
        assert_eq!(dyed([0; 4]), [0; 4]);
    }

    // Every pixel turns into a square of itself, so smoothing only ever reaches a sliver of its edge.
    #[test]
    fn a_sharpened_sheet_repeats_its_own_pixels() {
        let sheet = Arc::new(RgbaImage::from_fn(3, 2, |x, y| image::Rgba([x as u8, y as u8, 7, 255])));
        let sharp = sharpened(&sheet);

        assert_eq!(sharp.dimensions(), (3 * SHARPEST, 2 * SHARPEST));

        for (x, y, pixel) in sharp.enumerate_pixels() {
            assert_eq!(pixel, sheet.get_pixel(x / SHARPEST, y / SHARPEST));
        }
    }

    #[test]
    fn a_mirrored_part_lands_on_the_other_side() {
        let mut part = FrameData { vertices: [2.0, 1.0, 2.0, 5.0, 6.0, 1.0, 6.0, 5.0], ..FrameData::default() };

        mirror(&mut part);

        let seen = extent(&[part]).expect("a part has an extent");

        assert_eq!((seen.min_x, seen.max_x, seen.min_y, seen.max_y), (-6.0, -2.0, 1.0, 5.0));
    }

    // The page shows the stage picture as it comes, so it has to be exactly as large as the stage.
    #[test]
    fn a_backdrop_is_as_large_as_its_stage() {
        let rig = Arc::new(Rig { model: Model::default(), sheet: SpriteSheet::default() });
        let pose = Pose::new(Style::Enemy, Arc::new(Subject::new(rig, None)), None, 0, None);
        let sitting = Sitting { style: Style::Enemy, pose, plate: None, view: View { x: 0.0, y: 0.0, zoom: 1.0 }, tinted: true, glowing: true };

        assert_eq!(sitting.backdrop(3.0, 67, 37).map(|image| image.dimensions()), Some((67, 37)));
        assert!(sitting.backdrop(3.0, 0, 37).is_none());
    }

    #[test]
    fn an_enemy_box_is_square_and_sits_on_the_feet() {
        let square = Square::around(&BoundingBox { min_x: -30.0, min_y: -20.0, max_x: 90.0, max_y: 10.0 });

        assert_eq!((square.x, square.side), (-30.0, 120.0));
        assert_eq!(square.y + square.side, 10.0);
    }
}
