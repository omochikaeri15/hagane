use ab_glyph::{CodepointIdIter, Font, FontRef, GlyphId, Outline, PxScale, ScaleFont};
use image::imageops;
use image::{Rgba, RgbaImage};
use imageproc::drawing::{draw_filled_rect_mut, draw_text_mut, text_size};
use imageproc::rect::Rect;

use crate::Source;
use crate::common::layout::fit::{self, Shape};
use crate::common::gfx::{autocrop, darken, open_image};
use crate::common::layout;
use crate::common::layout::ruler::{Face, LEAD, Ruler, Sizing};
use crate::systems::combat::Mark;
use crate::systems::statblock::OrbFace;

use super::draw::*;
use super::render::Fonts;

pub(super) const COLOR_BACKGROUND: Rgba<u8> = Rgba([33, 33, 33, 255]);
pub(super) const COLOR_TEXT: Rgba<u8> = Rgba([230, 230, 230, 255]);
pub(super) const COLOR_TEXT_WEAK: Rgba<u8> = Rgba([112, 112, 112, 255]);
pub(super) const COLOR_SUPERSCRIPT: Rgba<u8> = Rgba([171, 171, 171, 255]);
pub(super) const COLOR_RULE: Rgba<u8> = Rgba([71, 71, 71, 255]);
pub(super) const COLOR_INPUT: Rgba<u8> = Rgba([17, 17, 17, 255]);
pub(super) const COLOR_INPUT_BORDER: Rgba<u8> = Rgba([71, 71, 71, 255]);
const COLOR_FRAME: Rgba<u8> = Rgba([31, 106, 165, 255]);

pub(super) const RADIUS_SM: f32 = layout::RADIUS_SM;
pub(super) const RADIUS_MD: f32 = layout::RADIUS_MD;
pub(super) const RADIUS_LG: f32 = layout::RADIUS_LG;

pub(super) const RULER: Ruler = Ruler::DESKTOP.scaled(2.0).whole().sized(Sizing::Rise);
pub(super) const GROWN: f32 = 1.5 / Face::NOTO.rise();
pub(super) const CONTENT_PADDING: f32 = 8.0;
pub(super) const SECTION_GAP: f32 = 8.0;
pub(super) const RULE_THICKNESS: f32 = 1.0;
pub(super) const BORDER_WIDTH: f32 = 1.0;

const ICON_BOX_WIDTH: f32 = layout::ICON_WIDTH;
const HEADER_GAP_X: f32 = layout::NAME_GAP;

const NAME_WRAP_WIDTH: f32 = layout::NAME_WRAP;
const NAME_TO_ID_GAP: f32 = 3.2;
const TITLE_INSET: f32 = 6.5;

const INFO_TEXT_SIZE: f32 = layout::INFO_TEXT_SIZE * GROWN;
const ID_TEXT_SIZE: f32 = layout::ID_SIZE * GROWN;
const ID_JOIN: &str = " \u{00b7} ";
const TAG_PADDING_X: f32 = 7.0;
const TAG_PADDING_Y: f32 = 2.0;

pub(super) const HEADER_HEIGHT: f32 = 91.5;

const HEADING_SIZE: f32 = 18.0;
const HEADING_GAP: f32 = 6.0;
const SECTION_BREAK: f32 = 14.0;
const RAISED_SHADE: f32 = 0.75;
const GROWTH: u32 = 2;

const ORB_SIZE: f32 = 34.0;
const ORB_GAP: f32 = 4.0;

pub(super) const fn orb_tile(orb: f32) -> f32 {
    orb * layout::ORB_TILE / layout::ORB_SIZE
}

const FRAME_THICKNESS: f32 = 7.0;
const FRAME_PADDING: f32 = 4.0;
const FRAME_RADIUS: f32 = RADIUS_MD;

pub(super) fn px(value: f32) -> i32 {
    RULER.px(value) as i32
}

pub(super) fn back(units: f32) -> f32 {
    RULER.back(units)
}

pub(super) fn face(font: &impl Font) -> Face {
    let rise = font.height_unscaled();

    Face::new(font.ascent_unscaled(), font.descent_unscaled(), font.line_gap_unscaled(), font.units_per_em().unwrap_or(rise))
}

pub(super) fn pt(size: f32) -> PxScale {
    PxScale::from(RULER.pt(size, Face::NOTO))
}

pub(super) fn rise(size: f32) -> f32 {
    back(RULER.pt(size, Face::NOTO))
}

pub(super) fn covers(font: &impl Font, text: &str) -> bool {
    text.chars().all(|glyph| glyph.is_ascii() || glyph.is_whitespace() || font.glyph_id(glyph).0 != 0)
}

#[derive(Clone)]
pub(super) struct Glyphs<'a> {
    held: FontRef<'a>,
    seat: Option<[f32; 3]>,
}

impl<'a> Glyphs<'a> {
    fn plain(held: FontRef<'a>) -> Self {
        Self { held, seat: None }
    }

    fn seated(held: FontRef<'a>, like: &FontRef<'_>) -> Self {
        let share = held.units_per_em().zip(like.units_per_em()).map_or(1.0, |(own, other)| own / other);

        Self { seat: Some([like.ascent_unscaled() * share, like.descent_unscaled() * share, like.line_gap_unscaled() * share]), held }
    }

    pub(super) fn bold(bytes: &'a [u8]) -> Result<Self, String> {
        FontRef::try_from_slice(bytes).map(Self::plain).map_err(|err| format!("Failed to load the bold font: {err}"))
    }
}

impl Font for Glyphs<'_> {
    fn units_per_em(&self) -> Option<f32> {
        self.held.units_per_em()
    }

    fn ascent_unscaled(&self) -> f32 {
        self.seat.map_or_else(|| self.held.ascent_unscaled(), |seat| seat[0])
    }

    fn descent_unscaled(&self) -> f32 {
        self.seat.map_or_else(|| self.held.descent_unscaled(), |seat| seat[1])
    }

    fn line_gap_unscaled(&self) -> f32 {
        self.seat.map_or_else(|| self.held.line_gap_unscaled(), |seat| seat[2])
    }

    fn glyph_id(&self, glyph: char) -> GlyphId {
        self.held.glyph_id(glyph)
    }

    fn h_advance_unscaled(&self, id: GlyphId) -> f32 {
        self.held.h_advance_unscaled(id)
    }

    fn h_side_bearing_unscaled(&self, id: GlyphId) -> f32 {
        self.held.h_side_bearing_unscaled(id)
    }

    fn v_advance_unscaled(&self, id: GlyphId) -> f32 {
        self.held.v_advance_unscaled(id)
    }

    fn v_side_bearing_unscaled(&self, id: GlyphId) -> f32 {
        self.held.v_side_bearing_unscaled(id)
    }

    fn kern_unscaled(&self, first: GlyphId, second: GlyphId) -> f32 {
        self.held.kern_unscaled(first, second)
    }

    fn outline(&self, id: GlyphId) -> Option<Outline> {
        self.held.outline(id)
    }

    fn glyph_count(&self) -> usize {
        self.held.glyph_count()
    }

    fn codepoint_ids(&self) -> CodepointIdIter<'_> {
        self.held.codepoint_ids()
    }

    fn glyph_raster_image2(&self, id: GlyphId, size: u16) -> Option<ab_glyph::v2::GlyphImage<'_>> {
        self.held.glyph_raster_image2(id, size)
    }
}

pub(super) struct Faces<'a> {
    latin: Glyphs<'a>,
    pub(super) jp: Glyphs<'a>,
    kr: Glyphs<'a>,
    tc: Glyphs<'a>,
    th: Glyphs<'a>,
}

impl<'a> Faces<'a> {
    pub(super) fn load(fonts: &Fonts<'a>) -> Result<Self, String> {
        let face = |bytes: &'a [u8], name: &str| FontRef::try_from_slice(bytes).map_err(|err| format!("Failed to load {name} font: {err}"));
        let jp = face(fonts.jp, "JP")?;
        let latin = Glyphs::seated(face(fonts.latin, "Latin")?, &jp);

        Ok(Self { latin, jp: Glyphs::plain(jp), kr: Glyphs::plain(face(fonts.kr, "KR")?), tc: Glyphs::plain(face(fonts.tc, "TC")?), th: Glyphs::plain(face(fonts.th, "TH")?) })
    }

    pub(super) fn worded<'s>(&'s self, spoken: &'s Glyphs<'a>, line: &str) -> &'s Glyphs<'a> {
        if covers(&self.latin, line) {
            &self.latin
        } else if covers(spoken, line) {
            spoken
        } else {
            &self.jp
        }
    }

    pub(super) fn strong(fonts: &Fonts<'a>) -> Result<Option<Self>, String> {
        fonts.strong.as_deref().map(Self::load).transpose()
    }

    fn spoken(&self, lang: &str) -> &Glyphs<'a> {
        match lang {
            "ko" | "kr" => &self.kr,
            "tw" | "zh" | "zh-tw" => &self.tc,
            "th" => &self.th,
            _ => &self.jp,
        }
    }

    pub(super) fn named(&self, priority: &[String], name: &str) -> &Glyphs<'a> {
        priority
            .iter()
            .map(|lang| self.spoken(lang))
            .find(|candidate| covers(candidate, name))
            .unwrap_or_else(|| self.spoken(priority.first().map_or("en", String::as_str)))
    }
}

pub(super) struct Lettering<'a, 'f> {
    faces: &'a Faces<'f>,
    spoken: &'a Glyphs<'f>,
}

impl<'a, 'f> Lettering<'a, 'f> {
    fn font(&self, glyph: char) -> &'a FontRef<'f> {
        let faces = self.faces;

        [&faces.latin.held, &self.spoken.held, &faces.jp.held, &faces.kr.held, &faces.tc.held, &faces.th.held]
            .into_iter()
            .find(|font| font.glyph_id(glyph).0 != 0)
            .unwrap_or(&self.spoken.held)
    }

    fn scale(font: &FontRef<'_>, size: f32) -> PxScale {
        PxScale::from(RULER.pt(size, face(font)))
    }

    fn advance(&self, glyph: char, size: f32) -> f32 {
        let font = self.font(glyph);

        back(font.as_scaled(Self::scale(font, size)).h_advance(font.glyph_id(glyph)))
    }

    fn width(&self, text: &str, size: f32) -> f32 {
        text.chars().map(|glyph| self.advance(glyph, size)).sum()
    }

    fn wrapped(&self, text: &str, size: f32, wrap: f32) -> Vec<String> {
        fit::wrapped(text, wrap, |glyph| self.advance(glyph, size))
    }

    fn shape(&self, text: &str, size: f32, wrap: f32) -> Shape {
        fit::shape(text, wrap, |glyph| self.advance(glyph, size))
    }

    fn runs(&self, line: &str) -> Vec<(&'a FontRef<'f>, String)> {
        let mut runs: Vec<(&'a FontRef<'f>, String)> = Vec::new();

        for glyph in line.chars() {
            let font = self.font(glyph);

            match runs.last_mut() {
                Some((held, run)) if std::ptr::eq(*held, font) => run.push(glyph),
                _ => runs.push((font, glyph.to_string())),
            }
        }

        runs
    }

    fn draw(&self, image: &mut RgbaImage, at: (i32, f32), size: f32, line: &str) {
        let runs = self.runs(line);
        let reach = |pick: fn(f32, f32) -> f32| {
            runs.iter().map(|(font, _)| { let scaled = font.as_scaled(Self::scale(font, size)); pick(scaled.ascent(), -scaled.descent()) }).fold(0.0, f32::max)
        };
        let (ascent, descent) = (reach(|ascent, _| ascent), reach(|_, descent| descent));
        let baseline = at.1 + (RULER.exact(size * LEAD) - (ascent + descent)) / 2.0 + ascent;
        let mut left = at.0 as f32;

        for (font, run) in &runs {
            let scale = Self::scale(font, size);
            let top = baseline - font.as_scaled(scale).ascent();

            draw_text_mut(image, COLOR_TEXT, left.round() as i32, top.round() as i32, scale, *font, run);
            left += RULER.exact(self.width(run, size));
        }
    }
}

pub(super) struct Title<'a> {
    pub(super) faces: &'a Faces<'a>,
    pub(super) spoken: &'a Glyphs<'a>,
    pub(super) words: &'a Faces<'a>,
    pub(super) name: &'a str,
    pub(super) id: &'a str,
    pub(super) top: Option<(&'a str, &'a str)>,
}

pub(super) struct Head {
    icon: Option<RgbaImage>,
    column: i32,
}

impl Head {
    fn lift(&self) -> i32 {
        let spare = self.icon.as_ref().map_or(i32::MAX, |icon| (px(HEADER_HEIGHT) - icon.height() as i32).max(0));

        spare.min(px(TITLE_INSET))
    }

    pub(super) fn foot(&self) -> i32 {
        px(CONTENT_PADDING) + px(HEADER_HEIGHT) - self.lift()
    }
}

impl Head {
    pub(super) fn load(icon: Option<&Source>) -> Self {
        let icon_box_width = px(ICON_BOX_WIDTH);
        let icon_box_height = px(HEADER_HEIGHT);

        let icon = icon.and_then(open_image).map(|icon_img| {
            let rgba = autocrop(icon_img.to_rgba8());
            let (source_w, source_h) = (rgba.width() as f32, rgba.height() as f32);

            let scale = (icon_box_width as f32 / source_w).min(icon_box_height as f32 / source_h);
            let target_w = ((source_w * scale).round() as u32).max(1);
            let target_h = ((source_h * scale).round() as u32).max(1);

            if rgba.width() == target_w && rgba.height() == target_h {
                return rgba;
            }

            image::imageops::resize(&rgba, target_w, target_h, image::imageops::FilterType::Lanczos3)
        });
        let column = icon.as_ref().map_or(icon_box_width, |icon| icon_box_width.max(icon.width() as i32));

        Self { icon, column }
    }

    pub(super) fn width(&self) -> f32 {
        (CONTENT_PADDING * 2.0) + HEADER_GAP_X + NAME_WRAP_WIDTH + back(self.column as f32)
    }

    pub(super) fn draw<'a>(&self, target_image: &mut RgbaImage, font: &'a Glyphs<'a>, title: &Title<'a>) {
        let padding = px(CONTENT_PADDING);
        let header_height = px(HEADER_HEIGHT);

        let id_scale = pt(ID_TEXT_SIZE);
        let id_line_height = px(rise(ID_TEXT_SIZE));

        let name_to_id_gap = px(NAME_TO_ID_GAP);
        let name_box_height = px(layout::NAME_HEIGHT);
        let lettering = Lettering { faces: title.faces, spoken: title.spoken };
        let fitted = fit::name(title.name, NAME_WRAP_WIDTH, |text, size| lettering.shape(text, size, NAME_WRAP_WIDTH));
        let name_lines = lettering.wrapped(&fitted.text, fitted.size, NAME_WRAP_WIDTH);
        let name_lead = RULER.exact(fitted.size * LEAD);

        let header_top = padding - self.lift();

        if let Some(icon) = &self.icon {
            let x_offset = padding as i64 + ((self.column - icon.width() as i32) / 2) as i64;
            let seated = (header_height - icon.height() as i32).max(0);

            image::imageops::overlay(target_image, icon, x_offset, (header_top + seated) as i64);
        }

        let text_start_x = padding + self.column + px(HEADER_GAP_X);
        let info_top = header_top + px(TITLE_INSET);

        let mut name_top = info_top as f32 + (name_box_height as f32 - name_lead * name_lines.len() as f32) / 2.0;

        for line in &name_lines {
            lettering.draw(target_image, (text_start_x, name_top), fitted.size, line);
            name_top += name_lead;
        }

        let line = title.top.map_or_else(|| title.id.to_owned(), |(label, value)| format!("{}{ID_JOIN}{label}{value}", title.id));
        let font = title.words.worded(font, &line);
        let id_top = info_top + name_box_height + name_to_id_gap + line_offset(font, id_scale, id_line_height);

        draw_text_mut(target_image, COLOR_TEXT, text_start_x, id_top, id_scale, font, &line);
    }
}

pub(super) fn tag_width(font: &Glyphs<'_>, text: &str) -> f32 {
    if text.is_empty() {
        return 0.0;
    }

    let scale = pt(INFO_TEXT_SIZE);
    let widest = text.lines().map(|line| text_size(scale, font, line).0).max().unwrap_or(0);

    back(widest as f32) + TAG_PADDING_X * 2.0 + HEADER_GAP_X
}

pub(super) fn framed(content: &RgbaImage) -> RgbaImage {
    let border_thick = px(FRAME_THICKNESS);
    let margin = border_thick + px(FRAME_PADDING);

    let final_width_with_pad = content.width() + (margin * 2) as u32;
    let final_height_with_pad = content.height() + (margin * 2) as u32;
    let mut final_background_layer = RgbaImage::new(final_width_with_pad, final_height_with_pad);

    let border_radius = px(FRAME_RADIUS);
    let outer_rect = Rect::at(0, 0).of_size(final_width_with_pad, final_height_with_pad);

    draw_bordered_rect_mut(
        &mut final_background_layer,
        CellShape::new(outer_rect, border_radius + border_thick, border_thick),
        COLOR_BACKGROUND, COLOR_FRAME,
    );

    image::imageops::overlay(&mut final_background_layer, content, margin as i64, margin as i64);

    final_background_layer
}

pub(super) fn mixed(top: Rgba<u8>, alpha: f32, under: Rgba<u8>) -> Rgba<u8> {
    let channel = |over: u8, below: u8| (f32::from(over) * alpha + f32::from(below) * (1.0 - alpha)).round() as u8;

    Rgba([channel(top[0], under[0]), channel(top[1], under[1]), channel(top[2], under[2]), 255])
}

pub(super) fn picture(source: &Source) -> Option<RgbaImage> {
    let cropped = autocrop(open_image(source)?.to_rgba8());

    (cropped.width() > 1 || cropped.height() > 1).then_some(cropped)
}

fn scaled(picture: RgbaImage, ratio: f32) -> RgbaImage {
    let size = (((picture.width() as f32 * ratio).round() as u32).max(1), ((picture.height() as f32 * ratio).round() as u32).max(1));

    if size == picture.dimensions() { picture } else { safe_resize(picture, size.0, size.1) }
}

pub(super) fn fitted(picture: RgbaImage, height: f32) -> RgbaImage {
    let ratio = px(height).max(1) as f32 / picture.height().max(1) as f32;

    scaled(picture, ratio)
}

pub(super) fn boxed(picture: RgbaImage, canvas: f32, side: f32) -> RgbaImage {
    let longest = picture.width().max(picture.height()).max(1) as f32;
    let ratio = (canvas / longest).min(1.0) * px(side) as f32 / canvas;

    scaled(picture, ratio)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Weight {
    Regular,
    Bold,
}

#[derive(Clone, Copy)]
pub(super) struct Type<'a, 'f> {
    text: &'a Glyphs<'f>,
    spare: &'a Glyphs<'f>,
    bold: &'a Glyphs<'f>,
    latin: &'a Glyphs<'f>,
    strong: &'a Glyphs<'f>,
}

impl<'a, 'f> Type<'a, 'f> {
    pub(super) fn of(faces: &'a Faces<'f>, strong: Option<&'a Faces<'f>>, text: &'a Glyphs<'f>, bold: &'a Glyphs<'f>) -> Self {
        Self { text, spare: &faces.jp, bold, latin: &faces.latin, strong: strong.map_or(bold, |held| &held.latin) }
    }

    fn face(&self, weight: Weight, line: &str) -> &'a Glyphs<'f> {
        let heavy = weight == Weight::Bold;

        if heavy && covers(self.strong, line) {
            self.strong
        } else if heavy && covers(self.bold, line) {
            self.bold
        } else if covers(self.latin, line) {
            self.latin
        } else if covers(self.text, line) {
            self.text
        } else {
            self.spare
        }
    }

    fn style(size: f32, color: Rgba<u8>) -> SuperscriptStyle {
        SuperscriptStyle::new(size * GROWN, mixed(color, RAISED_SHADE, Rgba([0, 0, 0, 255])))
    }

    pub(super) fn line(size: f32) -> f32 {
        size * LEAD
    }

    pub(super) fn width(&self, weight: Weight, size: f32, line: &str) -> f32 {
        back(Self::style(size, COLOR_TEXT).measure(self.face(weight, line), line) as f32).ceil()
    }

    pub(super) fn widest<'t>(&self, weight: Weight, size: f32, lines: impl IntoIterator<Item = &'t str>) -> f32 {
        lines.into_iter().map(|line| self.width(weight, size, line)).fold(0.0, f32::max)
    }
}

pub(super) struct Board {
    pub(super) image: RgbaImage,
    pub(super) at: i32,
    pub(super) foot: i32,
    sections: usize,
}

impl Board {
    pub(super) fn open<'a>(width: f32, rows: f32, head: &Head, font: &'a Glyphs<'a>, title: &Title<'a>) -> Self {
        let wide = px(width.ceil()) as u32;
        let mut image = RgbaImage::from_pixel(wide, px(rows) as u32, COLOR_BACKGROUND);
        let padding = px(CONTENT_PADDING);
        let rule = head.foot() + px(SECTION_GAP);

        head.draw(&mut image, font, title);
        draw_filled_rect_mut(&mut image, Rect::at(padding, rule).of_size(wide - padding as u32 * 2, px(RULE_THICKNESS) as u32), COLOR_RULE);

        Self { image, at: rule + px(RULE_THICKNESS) + px(SECTION_GAP), foot: head.foot(), sections: 0 }
    }

    pub(super) fn tag(&mut self, font: &Glyphs<'_>, text: &str, least: usize) -> i32 {
        if text.is_empty() {
            return 0;
        }

        let scale = pt(INFO_TEXT_SIZE);
        let padding = px(CONTENT_PADDING);
        let line = px(rise(INFO_TEXT_SIZE));
        let lines: Vec<&str> = text.lines().collect();
        let rows = lines.len().max(least) as i32;
        let spare = (rows - lines.len() as i32) * line / 2;
        let widest = lines.iter().map(|held| text_size(scale, font, held).0).max().unwrap_or(0);
        let wide = widest as i32 + px(TAG_PADDING_X) * 2;
        let tall = line * rows + px(TAG_PADDING_Y) * 2;
        let left = self.image.width() as i32 - padding - wide;
        let cell = CellShape::new(Rect::at(left, padding).of_size(wide.max(1) as u32, tall.max(1) as u32), px(RADIUS_SM), px(BORDER_WIDTH));

        draw_bordered_rect_mut(&mut self.image, cell, COLOR_INPUT, COLOR_INPUT_BORDER);

        for (row, held) in lines.iter().enumerate() {
            let top = padding + px(TAG_PADDING_Y) + spare + line * row as i32;
            let band = CellShape::new(Rect::at(left, top).of_size(wide.max(1) as u32, line.max(1) as u32), 0, 0);

            draw_centered_text(&mut self.image, COLOR_TEXT, band, scale, font, held);
        }

        wide
    }

    pub(super) fn orbs(&mut self, faces: &[OrbFace], room: i32) {
        let Some(count) = i32::try_from(faces.len()).ok().filter(|count| *count > 0) else {
            return;
        };
        let whole = px(orb_tile(ORB_SIZE));
        let natural = whole * count + px(ORB_GAP) * (count - 1);
        let room = if room > 0 { room.min(natural) } else { natural };
        let tile = whole.min(room);
        let step = if count > 1 { (room - tile) / (count - 1) } else { 0 };
        let top = self.foot - tile;
        let left = self.image.width() as i32 - px(CONTENT_PADDING) - room;

        for (at, face) in faces.iter().enumerate() {
            self.seat(face, (left + step * at as i32, top), tile, px(ORB_SIZE) * tile / whole.max(1));
        }
    }

    pub(super) fn socketed(&mut self, face: &OrbFace, at: (f32, f32), orb: f32) {
        self.seat(face, (px(at.0), px(at.1)), px(orb_tile(orb)), px(orb));
    }

    fn seat(&mut self, face: &OrbFace, at: (i32, i32), tile: i32, orb: i32) {
        let rim = (tile as f32 * layout::ORB_RIM / layout::ORB_TILE).round().max(1.0) as u32;
        let edge = mark_colors(Mark::Hit).filter(|_| face.lit).map_or(COLOR_INPUT_BORDER, |(upper, _)| upper);
        let hollow = mixed(COLOR_BACKGROUND, 1.0 - layout::ORB_SHADE, Rgba([0, 0, 0, 255]));
        let art = autocrop(face.image.clone());
        let longest = art.width().max(art.height()).max(1) as f32;
        let fitted = |side: u32| {
            let scaled = ((side as f32 * orb as f32 / longest).round() as i32).max(1);

            (scaled - (tile - scaled).rem_euclid(2)).max(1)
        };
        let (wide, tall) = (fitted(art.width()), fitted(art.height()));
        let mut picture = safe_resize(art, wide as u32, tall as u32);

        if face.dimmed {
            darken(&mut picture);
        }

        self.reach(at.1 + tile);
        imageops::overlay(&mut self.image, &socket(tile.max(1) as u32, rim, edge, hollow), i64::from(at.0), i64::from(at.1));
        imageops::overlay(&mut self.image, &picture, i64::from(at.0 + (tile - wide) / 2), i64::from(at.1 + (tile - tall) / 2));
    }

    pub(super) fn bare(width: f32, rows: f32) -> Self {
        let wide = px(width.ceil()) as u32;

        Self { image: RgbaImage::from_pixel(wide, px(rows) as u32, COLOR_BACKGROUND), at: 0, foot: 0, sections: 0 }
    }

    fn set(&mut self, kind: &Type<'_, '_>, at: (f32, i32), weight: Weight, size: f32, color: Rgba<u8>, line: &str) {
        let style = Type::style(size, color);

        self.reach(at.1 + style.base.y.ceil() as i32);
        style.draw(&mut self.image, color, px(at.0), at.1, kind.face(weight, line), line);
    }

    pub(super) fn cap(kind: &Type<'_, '_>, weight: Weight, size: f32, line: &str) -> f32 {
        ink_bounds(kind.face(weight, line), Type::style(size, COLOR_TEXT).base, BASELINE_REFERENCE).map_or(0.0, |(top, bottom)| back(bottom - top))
    }

    pub(super) fn rest(&mut self, kind: &Type<'_, '_>, at: (f32, f32), weight: Weight, size: f32, color: Rgba<u8>, line: &str) {
        let low = ink_bounds(kind.face(weight, line), Type::style(size, color).base, BASELINE_REFERENCE).map_or(0.0, |(_, bottom)| bottom);

        self.set(kind, (at.0, px(at.1) - low.round() as i32), weight, size, color, line);
    }

    pub(super) fn middle(&mut self, kind: &Type<'_, '_>, band: (f32, f32, f32), weight: Weight, size: f32, color: Rgba<u8>, line: &str) {
        let (top, bottom) = ink_bounds(kind.face(weight, line), Type::style(size, color).base, BASELINE_REFERENCE).unwrap_or((0.0, 0.0));
        let lift = ((px(band.2) as f32 - (bottom - top)) / 2.0 - top).round() as i32;

        self.set(kind, (band.0, px(band.1) + lift), weight, size, color, line);
    }

    pub(super) fn close(self) -> RgbaImage {
        let height = ((self.at + px(CONTENT_PADDING)).max(1) as u32).min(self.image.height());

        framed(&imageops::crop_imm(&self.image, 0, 0, self.image.width(), height).to_image())
    }

    pub(super) fn width(&self) -> f32 {
        back(self.image.width() as f32)
    }

    pub(super) fn span(&self) -> f32 {
        self.width() - CONTENT_PADDING * 2.0
    }

    pub(super) fn top(&self) -> f32 {
        back(self.at as f32)
    }

    pub(super) fn advance(&mut self, by: f32) {
        self.at += px(by);
    }

    fn reach(&mut self, bottom: i32) {
        let needed = bottom.max(0) as u32;

        if needed <= self.image.height() {
            return;
        }

        let mut grown = RgbaImage::from_pixel(self.image.width(), needed.max(self.image.height() * GROWTH), COLOR_BACKGROUND);

        imageops::replace(&mut grown, &self.image, 0, 0);
        self.image = grown;
    }

    pub(super) fn section(&mut self, kind: &Type<'_, '_>, title: Option<&str>) {
        if self.sections > 0 {
            self.advance(SECTION_BREAK);
        }

        self.sections += 1;

        let Some(title) = title else {
            return;
        };

        self.write(kind, (CONTENT_PADDING, self.top()), Weight::Regular, HEADING_SIZE, COLOR_TEXT, title);
        self.advance(Type::line(HEADING_SIZE) + HEADING_GAP);
    }

    pub(super) fn heading_width(kind: &Type<'_, '_>, title: &str) -> f32 {
        kind.width(Weight::Regular, HEADING_SIZE, title)
    }

    pub(super) fn write(&mut self, kind: &Type<'_, '_>, at: (f32, f32), weight: Weight, size: f32, color: Rgba<u8>, line: &str) {
        let font = kind.face(weight, line);
        let style = Type::style(size, color);
        let tall = px(Type::line(size));

        self.reach(px(at.1) + tall);
        style.draw(&mut self.image, color, px(at.0), px(at.1) + line_offset(font, style.base, tall), font, line);
    }

    pub(super) fn paragraph<'t>(&mut self, kind: &Type<'_, '_>, size: f32, lines: impl IntoIterator<Item = &'t str>) {
        for line in lines {
            self.write(kind, (CONTENT_PADDING, self.top()), Weight::Regular, size, COLOR_TEXT, line);
            self.advance(Type::line(size));
        }
    }

    fn rect(frame: (f32, f32, f32, f32)) -> Rect {
        Rect::at(px(frame.0), px(frame.1)).of_size((px(frame.0 + frame.2) - px(frame.0)).max(1) as u32, (px(frame.1 + frame.3) - px(frame.1)).max(1) as u32)
    }

    pub(super) fn fill(&mut self, frame: (f32, f32, f32, f32), radius: f32, color: Rgba<u8>) {
        self.reach(px(frame.1 + frame.3));
        draw_rounded_rect_mut(&mut self.image, Self::rect(frame), px(radius), color);
    }

    pub(super) fn outline(&mut self, frame: (f32, f32, f32, f32), radius: f32, border: f32, fill: Rgba<u8>, edge: Rgba<u8>) {
        self.reach(px(frame.1 + frame.3));
        draw_bordered_rect_mut(&mut self.image, CellShape::new(Self::rect(frame), px(radius), px(border)), fill, edge);
    }

    pub(super) fn shade(&mut self, frame: (f32, f32, f32, f32), radius: f32, color: Rgba<u8>) {
        let rect = Self::rect(frame);
        let mut layer = RgbaImage::new(rect.width(), rect.height());

        draw_rounded_rect_mut(&mut layer, Rect::at(0, 0).of_size(rect.width(), rect.height()), px(radius), color);
        self.reach(px(frame.1 + frame.3));
        imageops::overlay(&mut self.image, &layer, i64::from(rect.left()), i64::from(rect.top()));
    }

    pub(super) fn stamp(&mut self, picture: &RgbaImage, frame: (f32, f32, f32, f32)) {
        let left = px(frame.0) + (px(frame.2) - picture.width() as i32) / 2;
        let top = px(frame.1) + (px(frame.3) - picture.height() as i32) / 2;

        self.reach(px(frame.1 + frame.3));
        imageops::overlay(&mut self.image, picture, i64::from(left), i64::from(top));
    }
}
