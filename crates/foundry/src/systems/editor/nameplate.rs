use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use codex::graphics::rig::SpriteSheet;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::RgbaImage;
use rustc_hash::FxHashMap;
use tracing::{info, warn};

use crate::common::assets;
use crate::common::formats::fitting_cut;
use crate::domains::mods;
use crate::domains::stage::authoring;
use crate::Vfs;

pub const WIDTH: u32 = 256;
pub const HEIGHT: u32 = 64;

const INK: f32 = 0.43;
const SPACE: &str = "space";
const COMMA: &str = "comma";

const STAGE: Look = Look {
    sheet: assets::NAMEPLATE_STAGE,
    cuts: assets::NAMEPLATE_STAGE_CUTS,
    row: 8,
    margin: 2,
    limit: 216,
    left: Some(8),
    reach: 4.4,
    head: [255.0, 245.0, 1.0],
    tail: [229.0, 147.0, 1.0],
};

const MAP: Look = Look {
    sheet: assets::NAMEPLATE_MAP,
    cuts: assets::NAMEPLATE_MAP_CUTS,
    row: 6,
    margin: 4,
    limit: 240,
    left: None,
    reach: 5.4,
    head: [255.0, 255.0, 255.0],
    tail: [255.0, 255.0, 255.0],
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Stage,
    Map,
}

impl Kind {
    fn look(self) -> &'static Look {
        match self {
            Kind::Stage => &STAGE,
            Kind::Map => &MAP,
        }
    }
}

struct Look {
    sheet: &'static [u8],
    cuts: &'static [u8],
    row: usize,
    margin: usize,
    limit: usize,
    left: Option<usize>,
    reach: f32,
    head: [f32; 3],
    tail: [f32; 3],
}

struct Cell {
    width: usize,
    coverage: Vec<f32>,
}

struct Face {
    cells: FxHashMap<char, Cell>,
    rows: usize,
}

struct Strip {
    width: usize,
    rows: usize,
    coverage: Vec<f32>,
}

impl Strip {
    fn blank(width: usize, rows: usize) -> Self {
        Self { width, rows, coverage: vec![0.0; width * rows] }
    }

    fn at(&self, column: usize, row: usize) -> f32 {
        self.coverage[row * self.width + column]
    }

    fn lit_column(&self, column: usize) -> bool {
        (0..self.rows).any(|row| self.at(column, row) >= INK)
    }

    fn lit_row(&self, row: usize) -> bool {
        (0..self.width).any(|column| self.at(column, row) >= INK)
    }

    fn ink(&self) -> Option<(usize, usize)> {
        let first = (0..self.width).find(|column| self.lit_column(*column))?;
        let last = (0..self.width).rfind(|column| self.lit_column(*column))?;

        Some((first, last))
    }

    fn span(&self) -> Option<(usize, usize)> {
        let first = (0..self.rows).find(|row| self.lit_row(*row))?;
        let last = (0..self.rows).rfind(|row| self.lit_row(*row))?;

        Some((first, last))
    }
}

fn face(kind: Kind) -> Option<&'static Face> {
    static STAGE_FACE: OnceLock<Option<Face>> = OnceLock::new();
    static MAP_FACE: OnceLock<Option<Face>> = OnceLock::new();

    let held = match kind {
        Kind::Stage => &STAGE_FACE,
        Kind::Map => &MAP_FACE,
    };

    held.get_or_init(|| read(kind.look())).as_ref()
}

fn read(look: &Look) -> Option<Face> {
    let sheet = SpriteSheet::parse(look.sheet, look.cuts).inspect_err(|err| warn!("A nameplate sheet could not be read: {}", err)).ok()?;
    let image = sheet.image_data.as_ref()?;
    let rows = sheet.cuts.first().map(|cut| cut.height.max(0) as usize)?;

    let cells = sheet
        .cuts
        .iter()
        .filter_map(|cut| {
            let glyph = named(&cut.name)?;
            let (x, y, width, height) = fitting_cut(cut, image.width(), image.height()).filter(|held| held.3 as usize == rows)?;

            let coverage =
                (0..height).flat_map(|row| (0..width).map(move |column| f32::from(image.get_pixel(x + column, y + row)[3]) / 255.0)).collect();

            Some((glyph, Cell { width: width as usize, coverage }))
        })
        .collect();

    Some(Face { cells, rows })
}

fn named(name: &str) -> Option<char> {
    match name {
        SPACE => Some(' '),
        COMMA => Some(','),
        _ => {
            let mut glyphs = name.chars();
            let first = glyphs.next()?;

            glyphs.next().is_none().then_some(first)
        }
    }
}

fn plain(glyph: char) -> char {
    match glyph {
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        '\u{3000}' | '\u{a0}' => ' ',
        other => other,
    }
}

pub fn accepted(kind: Kind, text: &str) -> String {
    let Some(face) = face(kind) else {
        return String::new();
    };

    text.chars().map(plain).filter(|glyph| face.cells.contains_key(glyph)).collect()
}

fn typeset(face: &Face, margin: usize, text: &str) -> Strip {
    let cells: Vec<&Cell> = text.chars().filter_map(|glyph| face.cells.get(&glyph)).collect();
    let step = |cell: &Cell| cell.width.saturating_sub(margin * 2);
    let width = cells.iter().map(|cell| step(cell)).sum::<usize>() + margin * 2;

    let mut strip = Strip::blank(width, face.rows);
    let mut pen = 0;

    for cell in cells {
        for row in 0..face.rows {
            for column in 0..cell.width.min(width - pen) {
                let held = &mut strip.coverage[row * width + pen + column];

                *held = held.max(cell.coverage[row * cell.width + column]);
            }
        }

        pen += step(cell);
    }

    strip
}

fn fitted(strip: &Strip, first: usize, last: usize, limit: usize) -> (Strip, usize) {
    let ink = last - first + 1;

    if ink <= limit {
        let from = first.saturating_sub(1);
        let to = (last + 2).min(strip.width);
        let mut held = Strip::blank(to - from, strip.rows);

        for row in 0..strip.rows {
            for column in from..to {
                held.coverage[row * held.width + column - from] = strip.at(column, row);
            }
        }

        return (held, first - from);
    }

    let mut held = Strip::blank(limit, strip.rows);
    let pace = ink as f32 / limit as f32;

    for column in 0..limit {
        let (start, end) = (column as f32 * pace, (column + 1) as f32 * pace);
        let reach = (end.ceil() as usize).min(ink);

        for row in 0..strip.rows {
            let sum: f32 = (start.floor() as usize..reach)
                .map(|source| {
                    let share = (end.min((source + 1) as f32) - start.max(source as f32)).max(0.0);

                    strip.at(first + source, row) * share
                })
                .sum();

            held.coverage[row * limit + column] = (sum / pace).min(1.0);
        }
    }

    (held, 0)
}

fn seated(look: &Look, block: &Strip, lead: usize) -> Strip {
    let ink = block.ink().map_or(block.width, |(first, last)| last - first + 1);
    let anchor = look.left.unwrap_or_else(|| (WIDTH as usize).saturating_sub(ink) / 2);
    let mut plate = Strip::blank(WIDTH as usize, HEIGHT as usize);

    for row in 0..block.rows.min(plate.rows.saturating_sub(look.row)) {
        for column in 0..block.width {
            let Some(x) = (anchor + column).checked_sub(lead).filter(|x| *x < plate.width) else {
                continue;
            };

            plate.coverage[(look.row + row) * plate.width + x] = block.at(column, row);
        }
    }

    plate
}

fn edged(plate: &Strip, reach: f32) -> Vec<f32> {
    let far = (reach + 1.0).ceil() as i32;

    let taps: Vec<(i32, i32, f32)> = (-far..=far)
        .flat_map(|dy| (-far..=far).map(move |dx| (dx, dy)))
        .filter_map(|(dx, dy)| {
            let weight = (reach + 0.5 - ((dx * dx + dy * dy) as f32).sqrt()).clamp(0.0, 1.0);

            (weight > 0.0).then_some((dx, dy, weight))
        })
        .collect();

    let (width, rows) = (plate.width as i32, plate.rows as i32);
    let mut edge = vec![0.0_f32; plate.coverage.len()];

    for y in 0..rows {
        for x in 0..width {
            let held = plate.at(x as usize, y as usize);

            if held <= 0.0 {
                continue;
            }

            for (dx, dy, weight) in &taps {
                let (tx, ty) = (x + dx, y + dy);

                if tx < 0 || ty < 0 || tx >= width || ty >= rows {
                    continue;
                }

                let slot = &mut edge[(ty * width + tx) as usize];

                *slot = slot.max(held * weight);
            }
        }
    }

    edge
}

fn shade(look: &Look, top: usize, bottom: usize, row: usize) -> [f32; 3] {
    let half = (bottom - top + 1) as f32 / 2.0;
    let fade = ((row as f32 + 0.5 - (top as f32 + half)) / half).clamp(0.0, 1.0);

    [0, 1, 2].map(|channel| look.head[channel] + (look.tail[channel] - look.head[channel]) * fade)
}

pub fn draw(kind: Kind, text: &str) -> Option<RgbaImage> {
    let look = kind.look();
    let strip = typeset(face(kind)?, look.margin, text);
    let (first, last) = strip.ink()?;
    let (block, lead) = fitted(&strip, first, last, look.limit);
    let plate = seated(look, &block, lead);
    let (top, bottom) = plate.span()?;
    let edge = edged(&plate, look.reach);

    Some(RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
        let (column, row) = (x as usize, y as usize);
        let fill = plate.at(column, row);
        let alpha = edge[row * plate.width + column].max(fill);

        if alpha <= 0.0 {
            return image::Rgba([0, 0, 0, 0]);
        }

        let [red, green, blue] = shade(look, top, bottom, row).map(|channel| (channel * fill / alpha).round().clamp(0.0, 255.0) as u8);

        image::Rgba([red, green, blue, (alpha * 255.0).round().clamp(0.0, 255.0) as u8])
    }))
}

pub fn encode(plate: &RgbaImage) -> Option<Vec<u8>> {
    let mut encoded = Cursor::new(Vec::new());

    plate
        .write_with_encoder(PngEncoder::new_with_quality(&mut encoded, CompressionType::Best, FilterType::Adaptive))
        .inspect_err(|err| warn!("A nameplate could not be encoded: {}", err))
        .ok()?;

    Some(encoded.into_inner())
}

pub fn lone(vfs: &Vfs, kind: Kind, file: &str) -> bool {
    kind == Kind::Stage && vfs.find(&authoring::cut_name(file)).is_none()
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub plate: PathBuf,
    pub cut: Option<PathBuf>,
}

pub fn save(target_mod: Option<&str>, file: &str, game: Option<&Path>, bytes: &[u8], lone: bool) -> Option<Placed> {
    let Some(target) = target_mod else {
        let Some(path) = game else {
            warn!(file, "The nameplate has no game file to write over");

            return None;
        };

        fs::write(path, bytes).inspect_err(|err| warn!(path = %path.display(), "The nameplate could not be written: {}", err)).ok()?;
        info!(path = %path.display(), "Wrote a nameplate over the game file");

        return Some(Placed { plate: path.to_path_buf(), cut: None });
    };

    let plate = mods::create(target, file, bytes)
        .inspect_err(|err| warn!(file, target, "The nameplate could not be written into the mod: {}", err))
        .ok()?;

    info!(path = %plate.display(), "Wrote a nameplate into the mod");

    let cut = lone
        .then(|| authoring::stage_cut(file))
        .and_then(|held| {
            mods::create(target, &held.name, &held.bytes)
                .inspect_err(|err| warn!(file = held.name, target, "The nameplate's cut file could not be written into the mod: {}", err))
                .ok()
        });

    Some(Placed { plate, cut })
}

pub fn index(vfs: &Vfs, target: &str, placed: &Placed) {
    for path in [Some(&placed.plate), placed.cut.as_ref()].into_iter().flatten() {
        if let Err(err) = vfs.create((target, path.as_path())) {
            warn!(path = %path.display(), "A nameplate was written but the index would not take it: {}", err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(plate: &RgbaImage) -> (u32, u32) {
        let columns: Vec<u32> = (0..plate.width())
            .filter(|x| (0..plate.height()).any(|y| plate.get_pixel(*x, y)[3] == 255 && plate.get_pixel(*x, y)[0] >= 110))
            .collect();

        (columns[0], columns[columns.len() - 1])
    }

    // Both sheets have to hand over the same letters, or a name that fits one plate drops letters on the other.
    #[test]
    fn both_sheets_hold_the_same_letters() {
        let stage = face(Kind::Stage).expect("the stage sheet reads");
        let map = face(Kind::Map).expect("the map sheet reads");

        assert_eq!(stage.cells.len(), map.cells.len());
        assert!(stage.cells.keys().all(|glyph| map.cells.contains_key(glyph)));
        assert!(['A', 'z', '0', ' ', ',', '!'].iter().all(|glyph| stage.cells.contains_key(glyph)));
    }

    #[test]
    fn a_short_stage_name_starts_at_the_left_margin() {
        let plate = draw(Kind::Stage, "Round 2").expect("the name draws");
        let (first, last) = lit(&plate);

        assert_eq!(first, 8);
        assert!(last < 120, "{last}");
    }

    #[test]
    fn a_long_name_is_squished_to_the_limit() {
        let stage = draw(Kind::Stage, "Why Not Become a Demon? Lv.12 (Merciless)").expect("the name draws");
        let (first, last) = lit(&stage);

        assert_eq!((first, last - first + 1), (8, STAGE.limit as u32));

        let map = draw(Kind::Map, "Lunar New Year Sale Scuffle").expect("the name draws");
        let (first, last) = lit(&map);

        assert_eq!(last - first + 1, MAP.limit as u32);
        assert_eq!(first, (WIDTH - MAP.limit as u32) / 2);
    }

    #[test]
    fn a_map_name_sits_in_the_middle() {
        let plate = draw(Kind::Map, "Alcatraz").expect("the name draws");
        let (first, last) = lit(&plate);

        assert!((first + last + 1).abs_diff(WIDTH) <= 1, "{first} {last}");
    }

    // The input only takes what the sheet can draw, and curly quotes from a name table count as the plain ones.
    #[test]
    fn only_drawable_text_is_accepted() {
        assert_eq!(accepted(Kind::Stage, "Caf\u{e9} ~ Don\u{2019}t!"), "Caf  Don't!");
        assert!(draw(Kind::Stage, "   ").is_none());
    }
}
