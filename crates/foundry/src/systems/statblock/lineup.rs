use std::collections::HashMap;
use std::io::Cursor;

use codex::files::img019;
use image::{ImageFormat, Rgba, RgbaImage};

use crate::common::files::formats::SpriteSheet;
use crate::systems::combat::CustomIcon;
use crate::systems::loadout;

use super::board::*;
use super::draw::{custom_icons, get_icon_image, safe_resize};
use super::render::PageFonts;
use super::{LineupExtra, LineupPart, LineupSeat, LineupSheet, LineupTalent, LineupTreasure};

const COLOR_GOLD: Rgba<u8> = Rgba([240, 196, 60, 255]);
const COLOR_SHORT: Rgba<u8> = Rgba([241, 98, 1, 255]);
const COLOR_BLACK: Rgba<u8> = Rgba([0, 0, 0, 255]);

const CANVAS_ROWS: f32 = 1600.0;
const COLUMNS: usize = 5;
const CARD: f32 = 130.0;
const CARD_TALL: f32 = 100.0;
const CARD_GAP: f32 = 8.0;
const ROW_GAP: f32 = 10.0;

const TITLE_SIZE: f32 = 12.5;
const TITLE_FLOOR: f32 = 7.5;
const TITLE_GAP: f32 = 12.0;
const VERSION_SIZE: f32 = 6.5;

const NAME_SIZE: f32 = 8.0;
const NAME_FLOOR: f32 = 5.0;
const NAME_TOP: f32 = 2.0;
const NAME_TALL: f32 = 17.0;
const SHRINK: f32 = 0.25;
const TRAIL: &str = "...";

const BADGE_SIZE: f32 = 7.5;
const BADGE_INSET: f32 = 6.0;
const BADGE_RISE: f32 = 25.0;
const BADGE_TALL: f32 = 19.0;
const BADGE_PAD: f32 = 6.0;

const ORB: f32 = 25.0;
const ORB_STEP: f32 = 18.0;
const ORB_INSET: f32 = 5.0;
const ORB_RISE: f32 = 31.0;

const TALENT: f32 = 24.0;
const TALENT_GAP: f32 = 2.5;
const TALENT_TOP: f32 = 25.0;
const TALENT_LEVEL: f32 = 8.5;
const TALENT_REACH: f32 = 1.5;
const TALENT_DROP: f32 = 0.5;
const OUTLINE: f32 = 0.5;

const BASE_TOP: f32 = 10.0;
const TILE: f32 = 40.0;
const TILE_ART: f32 = 34.0;
const TILE_RADIUS: f32 = 5.0;
const TILE_GAP: f32 = 8.0;
const PART_LABEL: f32 = 6.0;
const PART_LABEL_BASE: f32 = 7.5;
const PART_NAME: f32 = 8.5;
const PART_NAME_FLOOR: f32 = 5.5;
const PART_NAME_BASE: f32 = 20.5;
const PART_NOTE: f32 = 6.5;
const PART_NOTE_FLOOR: f32 = 5.0;
const PART_NOTE_BASE: f32 = 35.0;
const PART_JOIN: &str = "  \u{00b7}  ";
const PART_SLOTS: f32 = 3.0;

const ITEM: f32 = 26.0;
const ITEM_GAP: f32 = 4.0;
const ITEM_TOP: f32 = 7.0;
const ITEM_SHADE: f32 = 0.55;

const EXTRA_SIZE: f32 = 6.5;
const EXTRA_TALL: f32 = 18.0;
const EXTRA_PAD: f32 = 6.0;
const EXTRA_GAP: f32 = 6.0;
const EXTRA_ROW: f32 = 24.0;

const STAT_GAP: f32 = 4.0;
const STAT_SIDE: f32 = 12.0;

const ARC_BASE: f32 = 7.5;
const ARC_TALL: f32 = 13.0;
const TECH_HEAD: &str = "Tech";

const PIP: f32 = 7.0;
const PIP_GAP: f32 = 2.0;
const PIP_RADIUS: f32 = 2.0;
const PIP_LEAD: f32 = 7.0;
const PIP_TRAIL: f32 = 6.0;
const PIP_WORTH: i32 = 100;

struct Pen<'a, 'f> {
    faces: &'a Faces<'f>,
    strong: Option<&'a Faces<'f>>,
    bold: &'a Glyphs<'f>,
    priority: &'a [String],
}

impl<'a, 'f> Pen<'a, 'f> {
    fn kind(&self, line: &str) -> Type<'a, 'f> {
        Type::of(self.faces, self.strong, self.faces.named(self.priority, line), self.bold)
    }

    fn fit(&self, weight: Weight, size: f32, floor: f32, room: f32, line: &str) -> (f32, String) {
        let kind = self.kind(line);
        let mut held = size;

        while held > floor && kind.width(weight, held, line) > room {
            held -= SHRINK;
        }

        let mut shown = line.to_owned();

        while kind.width(weight, held, &shown) > room && shown.chars().count() > TRAIL.len() + 1 {
            let kept: String = shown.trim_end_matches(TRAIL).chars().rev().skip(1).collect::<Vec<_>>().into_iter().rev().collect();

            shown = format!("{}{TRAIL}", kept.trim_end());
        }

        (held, shown)
    }
}

fn sized(picture: RgbaImage, wide: f32, tall: f32) -> RgbaImage {
    safe_resize(picture, px(wide).max(1) as u32, px(tall).max(1) as u32)
}

fn within(picture: RgbaImage, side: f32) -> RgbaImage {
    let longest = picture.width().max(picture.height()).max(1) as f32;
    let ratio = px(side) as f32 / longest;
    let size = (((picture.width() as f32 * ratio).round() as u32).max(1), ((picture.height() as f32 * ratio).round() as u32).max(1));

    safe_resize(picture, size.0, size.1)
}

fn faded(mut picture: RgbaImage) -> RgbaImage {
    for pixel in picture.pixels_mut() {
        let luma = ((0.3 * f32::from(pixel[0]) + 0.59 * f32::from(pixel[1]) + 0.11 * f32::from(pixel[2])) * ITEM_SHADE) as u8;

        *pixel = Rgba([luma, luma, luma, pixel[3]]);
    }

    picture
}

fn badge(board: &mut Board, pen: &Pen<'_, '_>, at: (f32, f32), size: f32, color: Rgba<u8>, line: &str) -> f32 {
    let kind = pen.kind(line);
    let wide = kind.width(Weight::Bold, size, line) + BADGE_PAD * 2.0;
    let tall = size / BADGE_SIZE * BADGE_TALL;

    board.outline((at.0, at.1, wide, tall), RADIUS_SM, BORDER_WIDTH, COLOR_INPUT, COLOR_INPUT_BORDER);
    board.middle(&kind, (at.0 + BADGE_PAD, at.1, tall), Weight::Bold, size, color, line);

    wide
}

fn talent(board: &mut Board, pen: &Pen<'_, '_>, held: &LineupTalent, icon: &RgbaImage, at: (f32, f32)) {
    board.stamp(icon, (at.0, at.1, TALENT, TALENT));

    if held.max_level <= 1 {
        return;
    }

    let level = held.level.to_string();
    let kind = pen.kind(&level);
    let left = at.0 + TALENT - kind.width(Weight::Bold, TALENT_LEVEL, &level) + TALENT_REACH;
    let base = at.1 + TALENT + TALENT_DROP;
    let color = if held.level >= held.max_level { COLOR_GOLD } else { COLOR_SHORT };

    for (across, down) in [(-OUTLINE, 0.0), (OUTLINE, 0.0), (0.0, -OUTLINE), (0.0, OUTLINE), (-OUTLINE, -OUTLINE), (OUTLINE, OUTLINE), (-OUTLINE, OUTLINE), (OUTLINE, -OUTLINE)] {
        board.rest(&kind, (left + across, base + down), Weight::Bold, TALENT_LEVEL, COLOR_BLACK, &level);
    }

    board.rest(&kind, (left, base), Weight::Bold, TALENT_LEVEL, color, &level);
}

fn talent_rows(seat: &LineupSeat) -> f32 {
    seat.talents.len().div_ceil(COLUMNS) as f32 * (TALENT + TALENT_GAP)
}

fn seat(board: &mut Board, pen: &Pen<'_, '_>, held: &LineupSeat, icons: &[RgbaImage], at: (f32, f32)) {
    let (left, top) = at;

    match held.icon.as_ref().and_then(picture) {
        Some(found) => board.stamp(&sized(found, CARD, CARD_TALL), (left, top, CARD, CARD_TALL)),
        None => {
            let kind = pen.kind(&held.id);

            board.outline((left, top, CARD, CARD_TALL), RADIUS_SM, BORDER_WIDTH, COLOR_INPUT, COLOR_INPUT_BORDER);
            board.middle(&kind, (left + (CARD - kind.width(Weight::Bold, NAME_SIZE, &held.id)) / 2.0, top, CARD_TALL), Weight::Bold, NAME_SIZE, COLOR_TEXT_WEAK, &held.id);
        }
    }

    let spread = ORB + ORB_STEP * held.orbs.len().saturating_sub(1) as f32;
    let rim = (orb_tile(ORB) - ORB) / 2.0;

    for (index, face) in held.orbs.iter().enumerate() {
        board.socketed(face, (left + CARD - ORB_INSET - spread + ORB_STEP * index as f32 - rim, top + CARD_TALL - ORB_RISE - rim), ORB);
    }

    badge(board, pen, (left + BADGE_INSET, top + CARD_TALL - BADGE_RISE), BADGE_SIZE, COLOR_TEXT, &format!("Lv{}", held.level));

    let (size, shown) = pen.fit(Weight::Bold, NAME_SIZE, NAME_FLOOR, CARD, &held.name);
    let kind = pen.kind(&shown);

    board.middle(&kind, (left + (CARD - kind.width(Weight::Bold, size, &shown)) / 2.0, top + CARD_TALL + NAME_TOP, NAME_TALL), Weight::Bold, size, COLOR_TEXT, &shown);

    for (line, (row, pictures)) in held.talents.chunks(COLUMNS).zip(icons.chunks(COLUMNS)).enumerate() {
        let used = row.len() as f32 * (TALENT + TALENT_GAP) - TALENT_GAP;

        for (index, (shown, icon)) in row.iter().zip(pictures).enumerate() {
            talent(board, pen, shown, icon, (left + (CARD - used) / 2.0 + index as f32 * (TALENT + TALENT_GAP), top + CARD_TALL + TALENT_TOP + line as f32 * (TALENT + TALENT_GAP)));
        }
    }
}

fn part(board: &mut Board, pen: &Pen<'_, '_>, held: &LineupPart, at: (f32, f32), room: f32) {
    let (left, top) = at;
    let words = left + TILE + TILE_GAP;
    let label = held.label.to_uppercase();
    let (size, shown) = pen.fit(Weight::Bold, PART_NAME, PART_NAME_FLOOR, room - TILE - TILE_GAP, &held.name);
    let (small, note) = pen.fit(Weight::Regular, PART_NOTE, PART_NOTE_FLOOR, room - TILE - TILE_GAP, &format!("Lv{}{PART_JOIN}{}", held.level, held.effect));

    board.outline((left, top, TILE, TILE), TILE_RADIUS, BORDER_WIDTH, COLOR_INPUT, COLOR_INPUT_BORDER);

    if let Some(art) = held.art.as_ref().and_then(picture) {
        board.stamp(&within(art, TILE_ART), (left, top, TILE, TILE));
    }

    board.rest(&pen.kind(&label), (words, top + PART_LABEL_BASE), Weight::Bold, PART_LABEL, COLOR_TEXT_WEAK, &label);
    board.rest(&pen.kind(&shown), (words, top + PART_NAME_BASE), Weight::Bold, size, COLOR_TEXT, &shown);
    board.rest(&pen.kind(&note), (words, top + PART_NOTE_BASE), Weight::Regular, small, COLOR_SUPERSCRIPT, &note);
}

fn pills<T>(board: &mut Board, held: &[T], top: f32, wide: impl Fn(&T) -> f32, draw: impl Fn(&mut Board, &T, (f32, f32))) -> f32 {
    let (left, room) = (CONTENT_PADDING, board.span());
    let (mut at, mut down) = (left, top);

    for pill in held {
        let wide = wide(pill) + EXTRA_PAD * 2.0;

        if at + wide > left + room && at > left {
            at = left;
            down += EXTRA_ROW;
        }

        board.outline((at, down, wide, EXTRA_TALL), RADIUS_SM, BORDER_WIDTH, COLOR_INPUT, COLOR_INPUT_BORDER);
        draw(board, pill, (at + EXTRA_PAD, down));
        at += wide + EXTRA_GAP;
    }

    if held.is_empty() { 0.0 } else { down - top + EXTRA_ROW }
}

fn sides(pen: &Pen<'_, '_>, held: &LineupExtra) -> (f32, f32) {
    (pen.kind(&held.name).width(Weight::Bold, EXTRA_SIZE, &held.name), pen.kind(&held.value).width(Weight::Bold, EXTRA_SIZE, &held.value))
}

fn extra(board: &mut Board, pen: &Pen<'_, '_>, held: &LineupExtra, at: (f32, f32), room: (f32, f32)) {
    let cell = at.0 + room.0 + EXTRA_PAD;
    let wide = room.1 + EXTRA_PAD * 2.0;
    let worth = sides(pen, held).1;

    board.fill((cell, at.1, wide, EXTRA_TALL), RADIUS_SM, COLOR_INPUT_BORDER);
    board.fill((cell, at.1, RADIUS_SM, EXTRA_TALL), 0.0, COLOR_INPUT_BORDER);
    board.middle(&pen.kind(&held.name), (at.0, at.1, EXTRA_TALL), Weight::Bold, EXTRA_SIZE, COLOR_SUPERSCRIPT, &held.name);
    board.middle(&pen.kind(&held.value), (cell + (wide - worth) / 2.0, at.1, EXTRA_TALL), Weight::Bold, EXTRA_SIZE, COLOR_TEXT, &held.value);
}

fn divide(board: &mut Board, bottom: f32) -> f32 {
    let rule = bottom + ROW_GAP;

    board.fill((CONTENT_PADDING, rule, board.span(), RULE_THICKNESS), 0.0, COLOR_RULE);

    rule + RULE_THICKNESS + BASE_TOP
}

fn head(board: &mut Board, pen: &Pen<'_, '_>, line: &str, top: f32) -> f32 {
    let shown = line.to_uppercase();

    board.rest(&pen.kind(&shown), (CONTENT_PADDING, top + ARC_BASE), Weight::Bold, PART_LABEL, COLOR_TEXT_WEAK, &shown);

    top + ARC_TALL
}

fn strip(held: &LineupTreasure) -> f32 {
    held.pips.len().max(1) as f32 * (PIP + PIP_GAP) - PIP_GAP
}

fn partial(held: &LineupTreasure) -> Option<String> {
    held.pips.iter().any(|pip| pip % PIP_WORTH != 0).then(|| format!("{}%", held.pips.iter().sum::<i32>()))
}

fn treasure(board: &mut Board, pen: &Pen<'_, '_>, held: &LineupTreasure, at: (f32, f32)) {
    let first = at.0 + pen.kind(&held.name).width(Weight::Bold, EXTRA_SIZE, &held.name) + PIP_LEAD;
    let top = at.1 + (EXTRA_TALL - PIP) / 2.0;

    board.middle(&pen.kind(&held.name), (at.0, at.1, EXTRA_TALL), Weight::Bold, EXTRA_SIZE, COLOR_SUPERSCRIPT, &held.name);

    for (index, pip) in held.pips.iter().enumerate() {
        let left = first + index as f32 * (PIP + PIP_GAP);

        board.fill((left, top, PIP, PIP), PIP_RADIUS, COLOR_RULE);

        match (*pip).clamp(0, PIP_WORTH) {
            0 => {}
            PIP_WORTH => board.fill((left, top, PIP, PIP), PIP_RADIUS, COLOR_GOLD),
            part => {
                let tall = PIP * part as f32 / PIP_WORTH as f32;

                board.fill((left, top + PIP - tall, PIP, tall), (tall / 2.0).min(PIP_RADIUS / 2.0), COLOR_SHORT);
            }
        }
    }

    if let Some(short) = partial(held) {
        board.middle(&pen.kind(&short), (first + strip(held) + PIP_TRAIL, at.1, EXTRA_TALL), Weight::Bold, EXTRA_SIZE, COLOR_SHORT, &short);
    }
}

pub fn build_lineup_image(
    priority: &[String],
    layers: &[SpriteSheet],
    item_layers: &[SpriteSheet],
    data: &LineupSheet,
    fonts: &PageFonts<'_>,
) -> Result<RgbaImage, String> {
    let faces = Faces::load(&fonts.text)?;
    let strong = Faces::strong(&fonts.text)?;
    let bold = Glyphs::bold(fonts.bold)?;
    let pen = Pen { faces: &faces, strong: strong.as_ref(), bold: &bold, priority };
    let custom: HashMap<CustomIcon, RgbaImage> = custom_icons();
    let width = CONTENT_PADDING * 2.0 + CARD * COLUMNS as f32 + CARD_GAP * (COLUMNS as f32 - 1.0);
    let mut board = Board::bare(width, CANVAS_ROWS);
    let span = board.span();

    let version = format!("v{}", data.version);
    let version_kind = pen.kind(&version);
    let version_wide = version_kind.width(Weight::Regular, VERSION_SIZE, &version);
    let (size, shown) = pen.fit(Weight::Bold, TITLE_SIZE, TITLE_FLOOR, span - version_wide - TITLE_GAP, &data.name);

    let title = pen.kind(&shown);
    let base = CONTENT_PADDING + Board::cap(&title, Weight::Bold, TITLE_SIZE, &shown);
    let rule = base + SECTION_GAP;

    board.rest(&title, (CONTENT_PADDING, base), Weight::Bold, size, COLOR_TEXT, &shown);
    board.rest(&version_kind, (CONTENT_PADDING + span - version_wide, base), Weight::Regular, VERSION_SIZE, COLOR_TEXT_WEAK, &version);
    board.fill((CONTENT_PADDING, rule, span, RULE_THICKNESS), 0.0, COLOR_RULE);

    let mut top = rule + RULE_THICKNESS + SECTION_GAP;

    for row in data.seats.chunks(COLUMNS) {
        let talents = row.iter().map(talent_rows).fold(0.0, f32::max);

        for (index, held) in row.iter().enumerate() {
            let icons: Vec<RgbaImage> = held.talents.iter().map(|talent| get_icon_image(&talent.item, layers, &custom, px(TALENT) as u32)).collect();

            seat(&mut board, &pen, held, &icons, (CONTENT_PADDING + index as f32 * (CARD + CARD_GAP), top));
        }

        top += CARD_TALL + TALENT_TOP + talents + ROW_GAP;
    }

    board.fill((CONTENT_PADDING, top, span, RULE_THICKNESS), 0.0, COLOR_RULE);
    top += BASE_TOP;

    let items = img019::ITEMS as f32 * (ITEM + ITEM_GAP) - ITEM_GAP;
    let room = data.extras.iter().map(|held| sides(&pen, held)).fold((0.0f32, 0.0f32), |most, held| (most.0.max(held.0), most.1.max(held.1)));
    let stats = if data.extras.is_empty() { 0.0 } else { room.0 + room.1 + EXTRA_PAD * 4.0 + STAT_SIDE };
    let each = (span - items - TILE_GAP - stats) / PART_SLOTS;

    for (index, held) in data.parts.iter().enumerate() {
        part(&mut board, &pen, held, (CONTENT_PADDING + index as f32 * each, top), each - TILE_GAP);
    }

    for index in 0..img019::ITEMS {
        let used = data.powerups.get(index).copied().unwrap_or(false);
        let cut = |first: usize| item_layers.iter().find_map(|layer| layer.crop(first + index));
        let found = if used { cut(img019::ITEM_ON) } else { cut(img019::ITEM_OFF).map(faded) };

        if let Some(found) = found {
            board.stamp(&sized(found, ITEM, ITEM), (CONTENT_PADDING + span - items + index as f32 * (ITEM + ITEM_GAP), top + ITEM_TOP, ITEM, ITEM));
        }
    }

    for (index, held) in data.extras.iter().enumerate() {
        let (left, down) = (CONTENT_PADDING + span - items - stats, top + index as f32 * (EXTRA_TALL + STAT_GAP));

        board.outline((left, down, stats - STAT_SIDE, EXTRA_TALL), RADIUS_SM, BORDER_WIDTH, COLOR_INPUT, COLOR_INPUT_BORDER);
        extra(&mut board, &pen, held, (left + EXTRA_PAD, down), room);
    }

    let mut bottom = top + TILE;

    if !data.techs.is_empty() {
        let down = divide(&mut board, bottom);
        let down = head(&mut board, &pen, TECH_HEAD, down);
        let wide = |held: &LineupExtra| {
            let (named, worth) = sides(&pen, held);

            named + EXTRA_PAD * 2.0 + worth
        };

        bottom = down + pills(&mut board, &data.techs, down, wide, |board, held, at| extra(board, &pen, held, at, sides(&pen, held))) - (EXTRA_ROW - EXTRA_TALL);
    }

    if !data.treasures.is_empty() {
        let mut down = divide(&mut board, bottom);

        for arc in &data.treasures {
            let wide = |held: &LineupTreasure| {
                let short = partial(held).map_or(0.0, |short| PIP_TRAIL + pen.kind(&short).width(Weight::Bold, EXTRA_SIZE, &short));

                pen.kind(&held.name).width(Weight::Bold, EXTRA_SIZE, &held.name) + PIP_LEAD + strip(held) + short
            };

            down = head(&mut board, &pen, &arc.head, down);
            down += pills(&mut board, &arc.sets, down, wide, |board, held, at| treasure(board, &pen, held, at));
        }

        bottom = down - (EXTRA_ROW - EXTRA_TALL);
    }

    board.advance(bottom - board.top());

    Ok(board.close())
}

pub fn lineup_png(image: &RgbaImage, data: &LineupSheet) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();

    image.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png).map_err(|err| err.to_string())?;

    loadout::embed(&bytes, &data.text).ok_or_else(|| "The image could not carry the lineup".to_owned())
}
