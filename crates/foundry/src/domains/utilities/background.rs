use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use image::RgbaImage;
use rayon::prelude::*;
use codex::chapter::stage::{Background, BackgroundEntry};
use codex::graphics::backdrop::{self, Assets, Backdrop, Camera, EffectRig, EffectsFile, Quad, Screen, Surface};
use codex::graphics::rig::{Animation, Model, SpriteSheet};
use tracing::warn;

use crate::Vfs;
use crate::systems::raster::{self, Alpha, Batch, Texture, Vertex};

pub const TABLE: &str = "bg.csv";
pub const DEFAULT_SEED: u32 = 100;
pub const STAGE_WIDTH: i32 = 4000;
pub const FRAME_RATE: u32 = 30;
pub const STILL_SEED: u32 = 1000;
pub const STILL_FRAME: u32 = 40;

const REDIRECT_LIMIT: usize = 8;

#[derive(Default, Clone, PartialEq, Eq)]
pub struct Overrides {
    pub png: Option<PathBuf>,
    pub imgcut: Option<PathBuf>,
    pub csv: Option<PathBuf>,
    pub effects: Option<Arc<[u8]>>,
}

impl Overrides {
    pub fn is_empty(&self) -> bool {
        self.png.is_none() && self.imgcut.is_none() && self.csv.is_none() && self.effects.is_none()
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    pub ids: Vec<u32>,
}

impl Catalog {
    pub fn scan(vfs: &Vfs) -> Self {
        let Some(bytes) = vfs.find(TABLE).and_then(|path| vfs.read(&path).ok()) else {
            return Self::default();
        };
        let Ok(table) = Background::parse(bytes.as_ref(), None) else {
            return Self::default();
        };
        let ids: BTreeSet<u32> = table
            .entries
            .iter()
            .filter(|entry| {
                vfs.find(backdrop::sheet_name(entry).as_str()).is_some()
                    && vfs.find(backdrop::cuts_name(entry).as_str()).is_some()
            })
            .map(|entry| entry.id)
            .collect();

        Self { ids: ids.into_iter().collect() }
    }

    pub fn from_table(table: &Background) -> Self {
        let ids: BTreeSet<u32> = table.entries.iter().map(|entry| entry.id).collect();

        Self { ids: ids.into_iter().collect() }
    }

    pub fn ranges(&self) -> String {
        let mut text = String::new();
        let mut run: Option<(u32, u32)> = None;

        for &id in &self.ids {
            match run {
                Some((start, end)) if id == end + 1 => run = Some((start, id)),
                Some(span) => {
                    push_span(&mut text, span);
                    run = Some((id, id));
                }
                None => run = Some((id, id)),
            }
        }

        if let Some(span) = run {
            push_span(&mut text, span);
        }

        text
    }
}

fn push_span(text: &mut String, (start, end): (u32, u32)) {
    if !text.is_empty() {
        text.push_str(", ");
    }

    if start == end {
        let _ = write!(text, "{start}");
    } else {
        let _ = write!(text, "{start}-{end}");
    }
}

#[derive(Clone, Debug)]
pub struct Names {
    pub png: String,
    pub imgcut: String,
    pub csv: String,
}

#[derive(Clone)]
pub struct Loaded {
    pub id: u32,
    pub assets: Assets,
    pub names: Names,
    pub watched: BTreeSet<String>,
    pub files: Vec<String>,
}

pub struct Still {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub fn still(vfs: &Vfs, id: u32, width: u32) -> Result<Still, String> {
    let loaded = load(vfs, id, &Overrides::default())?;
    let mut scene = Backdrop::new(loaded.assets, Screen::default(), STAGE_WIDTH, STILL_SEED);

    if scene.animated() {
        (0..STILL_FRAME).for_each(|_| scene.tick());
    }

    let usual = Camera::default();
    let camera = usual.rescaled(width.max(1) as f32 / usual.width);
    let (width, height) = (camera.width.round().max(1.0) as u32, camera.height.round().max(1.0) as u32);
    let camera = Camera { width: width as f32, height: height as f32, ..camera };
    let quads = scene.render(camera);
    let mut pixels = vec![0; width as usize * height as usize * 4];

    paint(&mut pixels, width, height, &quads, |surface| scene.image(surface).map(Arc::clone));

    Ok(Still { id, width, height, pixels })
}

pub fn stills(vfs: &Vfs, ids: &[u32], width: u32, emit: impl Fn(Still) + Sync, abort: &AtomicBool) {
    ids.par_iter().for_each(|id| {
        if abort.load(Ordering::Relaxed) {
            return;
        }

        match still(vfs, *id, width) {
            Ok(drawn) => emit(drawn),
            Err(err) => warn!(id, "Background still could not be drawn: {}", err),
        }
    });
}

pub fn export_stem(id: u32) -> String {
    id.to_string()
}

pub fn paint(pixels: &mut [u8], width: u32, height: u32, quads: &[Quad], image_of: impl Fn(Surface) -> Option<Arc<RgbaImage>>) {
    let mut vertices: Vec<Vertex> = Vec::with_capacity(quads.len() * 6);
    let mut runs: Vec<(Option<usize>, u8, Range<usize>)> = Vec::new();
    let mut textures: Vec<Arc<RgbaImage>> = Vec::new();

    for quad in quads {
        let texture = quad.surface.and_then(&image_of).map(|image| match textures.iter().position(|held| Arc::ptr_eq(held, &image)) {
            Some(index) => index,
            None => {
                textures.push(image);
                textures.len() - 1
            }
        });

        if quad.surface.is_some() && texture.is_none() {
            continue;
        }

        let uv = texture.map_or([[0.0f32; 2]; 4], |index| {
            let image = &textures[index];
            let (image_width, image_height) = (image.width().max(1) as f32, image.height().max(1) as f32);
            let left = quad.source[0] / image_width;
            let top = quad.source[1] / image_height;
            let right = (quad.source[0] + quad.source[2]) / image_width;
            let bottom = (quad.source[1] + quad.source[3]) / image_height;

            [[left, top], [left, bottom], [right, bottom], [right, top]]
        });
        let corner = |slot: usize| Vertex {
            position: [quad.corners[slot][0] / width as f32 * 2.0 - 1.0, 1.0 - quad.corners[slot][1] / height as f32 * 2.0],
            uv: uv[slot],
            color: quad.colors[slot],
            tint: [0.0; 4],
        };
        let start = vertices.len();

        vertices.extend([corner(0), corner(1), corner(2), corner(0), corner(2), corner(3)]);

        let end = vertices.len();

        match runs.last_mut() {
            Some((held_texture, held_blend, range)) if *held_texture == texture && *held_blend == quad.blend => range.end = end,
            _ => runs.push((texture, quad.blend, start..end)),
        }
    }

    let batches: Vec<Batch<'_>> = runs
        .into_iter()
        .map(|(texture, blend, range)| Batch {
            texture: texture.and_then(|index| textures.get(index)).map(|image| Texture { width: image.width(), height: image.height(), pixels: image.as_raw() }),
            blend,
            alpha: Alpha::Blended,
            range,
        })
        .collect();

    raster::draw(pixels, width, height, &vertices, &batches);
}

struct Reader<'a> {
    vfs: &'a Vfs,
    overrides: &'a Overrides,
    watched: BTreeSet<String>,
    files: Vec<String>,
}

impl Reader<'_> {
    fn watch(&mut self, name: &str) {
        self.watched.insert(name.to_ascii_lowercase());
    }

    fn disk(path: &Path) -> Option<Arc<[u8]>> {
        std::fs::read(path)
            .inspect_err(|err| warn!(path = %path.display(), "Background file could not be read: {}", err))
            .ok()
            .map(Arc::from)
    }

    fn mount(&mut self, name: &str) -> Option<Arc<[u8]>> {
        self.watch(name);

        let path = self.vfs.find(name)?;
        let bytes = self
            .vfs
            .source(&path)
            .read()
            .inspect_err(|err| warn!(path = %path.display(), "Background file could not be read: {}", err))
            .ok()?;

        if !self.files.iter().any(|held| held == name) {
            self.files.push(name.to_owned());
        }

        Some(bytes)
    }

    fn name_of(path: &Path) -> String {
        path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
    }

    fn table(&mut self) -> Option<(Arc<[u8]>, String)> {
        match &self.overrides.csv {
            Some(path) => Self::disk(path).map(|bytes| (bytes, Self::name_of(path))),
            None => self.mount(TABLE).map(|bytes| (bytes, TABLE.to_owned())),
        }
    }

    fn sheet(&mut self, entry: &BackgroundEntry) -> Option<(Arc<[u8]>, String)> {
        let name = backdrop::sheet_name(entry);

        match &self.overrides.png {
            Some(path) => Self::disk(path).map(|bytes| (bytes, Self::name_of(path))),
            None => self.mount(&name).map(|bytes| (bytes, name)),
        }
    }

    fn cuts(&mut self, entry: &BackgroundEntry) -> Option<(Arc<[u8]>, String)> {
        let name = backdrop::cuts_name(entry);

        match &self.overrides.imgcut {
            Some(path) => Self::disk(path).map(|bytes| (bytes, Self::name_of(path))),
            None => self.mount(&name).map(|bytes| (bytes, name)),
        }
    }

    fn effects(&mut self, id: u32) -> Vec<backdrop::EffectDef> {
        let mut target = id;
        let mut held = self.overrides.effects.clone();

        for _ in 0..REDIRECT_LIMIT {
            let name = backdrop::effects_name(target);
            let Some(bytes) = held.take().or_else(|| self.mount(&name)) else {
                return Vec::new();
            };

            match EffectsFile::parse(bytes.as_ref()) {
                Ok(EffectsFile::Redirect(next)) => target = next.max(0) as u32,
                Ok(EffectsFile::Defs(defs)) => return defs,
                Err(err) => {
                    warn!(file = name, "Background effect file could not be read: {}", err);
                    return Vec::new();
                }
            }
        }

        Vec::new()
    }

    fn rig_files(&mut self, model: &str, anime: &str) -> Option<(Model, Animation)> {
        let model_bytes = self.mount(model)?;
        let anime_bytes = self.mount(anime)?;
        let model = Model::parse(model_bytes.as_ref())
            .inspect_err(|err| warn!(file = model, "Background effect model could not be parsed: {}", err))
            .ok()?;
        let animation = Animation::parse(anime_bytes.as_ref())
            .inspect_err(|err| warn!(file = anime, "Background effect animation could not be parsed: {}", err))
            .ok()?;

        Some((model, animation))
    }

    fn effect_sheet(&mut self, png: &str, imgcut: &str) -> Option<SpriteSheet> {
        let png_bytes = self.mount(png)?;
        let cut_bytes = self.mount(imgcut)?;

        SpriteSheet::parse(png_bytes.as_ref(), cut_bytes.as_ref())
            .inspect_err(|err| warn!(file = png, "Background effect sheet could not be parsed: {}", err))
            .ok()
    }

    fn image(&mut self, name: &str) -> Option<Arc<RgbaImage>> {
        let bytes = self.mount(name)?;
        let mut image = image::load_from_memory(bytes.as_ref())
            .inspect_err(|err| warn!(file = name, "Background image could not be decoded: {}", err))
            .ok()?
            .to_rgba8();

        for pixel in image.pixels_mut() {
            let alpha = u32::from(pixel[3]);

            for channel in &mut pixel.0[..3] {
                *channel = (u32::from(*channel) * alpha / 255) as u8;
            }
        }

        Some(Arc::new(image))
    }
}

pub fn wanted(vfs: &Vfs, id: u32) -> Vec<String> {
    let overrides = Overrides::default();
    let mut reader = Reader { vfs, overrides: &overrides, watched: BTreeSet::new(), files: Vec::new() };
    let mut names = vec![TABLE.to_owned()];
    let entry = reader.table().and_then(|(bytes, _)| Background::parse(bytes.as_ref(), None).ok()).and_then(|table| table.get(id).cloned());

    let Some(entry) = entry else {
        return names;
    };

    names.extend([backdrop::sheet_name(&entry), backdrop::cuts_name(&entry)]);
    names.extend(backdrop::bubble_name(id).map(str::to_owned));

    if backdrop::uses_sparkles(id) {
        names.extend([backdrop::SPARKLE_SHEET.to_owned(), backdrop::SPARKLE_CUTS.to_owned()]);
    }

    for file in reader.effects(id).into_iter().filter_map(|def| def.file) {
        names.extend([file.image, file.imgcut, file.model, file.anime]);
    }

    for index in 0.. {
        let (model, anime) = (backdrop::model_name(&entry, index), backdrop::animation_name(&entry, index));

        if vfs.find(model.as_str()).is_none() || vfs.find(anime.as_str()).is_none() {
            break;
        }

        names.extend([model, anime]);
    }

    names.extend(reader.files);
    names.sort_unstable();
    names.dedup();
    names
}

pub fn load(vfs: &Vfs, id: u32, overrides: &Overrides) -> Result<Loaded, String> {
    let mut reader = Reader { vfs, overrides, watched: BTreeSet::new(), files: Vec::new() };

    let (table_bytes, csv_name) = reader.table().ok_or_else(|| format!("{TABLE} is not within the mount"))?;
    let table = Background::parse(table_bytes.as_ref(), None).map_err(|err| err.to_string())?;
    let entry = table.get(id).ok_or_else(|| format!("Background {id} is not listed in {csv_name}"))?.clone();

    let (png_bytes, png_name) = reader.sheet(&entry).ok_or_else(|| format!("{} is not within the mount", backdrop::sheet_name(&entry)))?;
    let (cut_bytes, cut_name) = reader.cuts(&entry).ok_or_else(|| format!("{} is not within the mount", backdrop::cuts_name(&entry)))?;
    let sheet = SpriteSheet::parse(png_bytes.as_ref(), cut_bytes.as_ref()).map_err(|err| err.to_string())?;

    let bubble = backdrop::bubble_name(id).and_then(|name| reader.image(name));
    let sparkle = backdrop::uses_sparkles(id)
        .then(|| reader.effect_sheet(backdrop::SPARKLE_SHEET, backdrop::SPARKLE_CUTS))
        .flatten();

    let defs = reader.effects(id);
    let mut sheets: Vec<(String, SpriteSheet)> = Vec::new();
    let mut files: Vec<Option<EffectRig>> = Vec::with_capacity(defs.len());

    for def in &defs {
        let Some(file) = &def.file else {
            files.push(None);
            continue;
        };

        let sheet_index = match sheets.iter().position(|(name, _)| *name == file.image) {
            Some(index) => Some(index),
            None => reader.effect_sheet(&file.image, &file.imgcut).map(|sheet| {
                sheets.push((file.image.clone(), sheet));
                sheets.len() - 1
            }),
        };

        let rig = sheet_index.zip(reader.rig_files(&file.model, &file.anime)).map(|(index, (model, animation))| EffectRig {
            sheet: Some(index),
            model,
            animation,
        });

        files.push(rig);
    }

    let mut models = Vec::new();

    for index in 0.. {
        let model = backdrop::model_name(&entry, index);
        let anime = backdrop::animation_name(&entry, index);

        let Some((model, animation)) = reader.rig_files(&model, &anime) else {
            break;
        };

        models.push(EffectRig { sheet: None, model, animation });
    }

    let assets = Assets {
        entry,
        sheet,
        bubble,
        sparkle,
        defs,
        sheets: sheets.into_iter().map(|(_, sheet)| sheet).collect(),
        files,
        models,
    };

    Ok(Loaded { id, assets, names: Names { png: png_name, imgcut: cut_name, csv: csv_name }, watched: reader.watched, files: reader.files })
}

#[cfg(test)]
mod tests {
    use super::Catalog;

    #[test]
    fn ranges_collapse_runs_and_keep_lone_ids() {
        let catalog = Catalog { ids: vec![0, 1, 2, 3, 5, 100, 101, 102] };

        assert_eq!(catalog.ranges(), "0-3, 5, 100-102");
    }

    #[test]
    fn an_empty_catalog_has_no_ranges() {
        assert_eq!(Catalog::default().ranges(), "");
    }
}


