use std::io::Cursor;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::imageops::{self, FilterType};
use image::{ImageFormat, Rgba, RgbaImage};
use imageproc::drawing::{draw_text_mut, text_size};

use crate::common::assets;
use crate::systems::animation::authoring::Imgcut;

const BANNER_SOURCE: (u32, u32) = (85, 32);
const BANNER_CANVAS: (u32, u32) = (512, 128);
const BANNER_LEFT: u32 = 13;
const BANNER_TOP: u32 = 1;
const BANNER_SIZE: (u32, u32) = (298, 112);
const BANNER_NOTCH_TOP: u32 = 70;
const BANNER_NOTCH_RIGHT: u32 = 187;
const BANNER_MARGIN: u32 = 1;

const ASPECT_SLACK: f32 = 0.1;

const PLACEHOLDER_SIDE: u32 = 64;
const PLACEHOLDER_TAG: &str = "BCU";
const PLACEHOLDER_TEXT: f32 = 27.0;
const PLACEHOLDER_SMALLEST: f32 = 8.0;
const PLACEHOLDER_ROOM: u32 = 58;
const PLACEHOLDER_LINE: i32 = 28;
const PLACEHOLDER_RIM: i32 = 2;
const PLACEHOLDER_INK: Rgba<u8> = Rgba([0, 0, 0, 255]);
const PLACEHOLDER_FILL: Rgba<u8> = Rgba([230, 230, 230, 255]);

pub(super) struct Fitted {
    pub(super) body: Vec<u8>,
    pub(super) reshaped: Option<(u32, u32)>,
}

fn decoded(bytes: &[u8]) -> Result<RgbaImage, String> {
    image::load_from_memory(bytes).map(|held| held.to_rgba8()).map_err(|err| format!("cannot be decoded ({err})"))
}

fn encoded(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut held = Cursor::new(Vec::new());

    image.write_to(&mut held, ImageFormat::Png).map_err(|err| format!("cannot be encoded ({err})"))?;

    Ok(held.into_inner())
}

fn trimmed(icon: &RgbaImage) -> Option<RgbaImage> {
    let inked = || icon.enumerate_pixels().filter(|(_, _, pixel)| pixel[3] != 0);
    let left = inked().map(|(x, _, _)| x).min()?;
    let right = inked().map(|(x, _, _)| x).max()?;
    let top = inked().map(|(_, y, _)| y).min()?;
    let bottom = inked().map(|(_, y, _)| y).max()?;

    Some(imageops::crop_imm(icon, left, top, right - left + 1, bottom - top + 1).to_image())
}

fn fitted(art: &RgbaImage, wide: u32, tall: u32) -> (RgbaImage, u32, u32) {
    let (width, height) = (art.width() as f32, art.height() as f32);
    let lean = (width / height) / (wide as f32 / tall as f32);

    if (lean - 1.0).abs() <= ASPECT_SLACK {
        return (imageops::resize(art, wide, tall, FilterType::Lanczos3), 0, 0);
    }

    let scale = (wide as f32 / width).min(tall as f32 / height);
    let across = ((width * scale).round() as u32).clamp(1, wide);
    let down = ((height * scale).round() as u32).clamp(1, tall);

    (imageops::resize(art, across, down, FilterType::Lanczos3), (wide - across) / 2, (tall - down) / 2)
}

pub(super) fn deploy(icon: &[u8], frame: &[u8], held: &[u8]) -> Result<Fitted, String> {
    let icon = decoded(icon)?;
    let canvas = image::load_from_memory(held).map_err(|err| format!("the unit's own icon cannot be decoded ({err})"))?;
    let (width, height) = (canvas.width(), canvas.height());

    if icon.dimensions() == (width, height) {
        return Ok(Fitted { body: encoded(&icon)?, reshaped: None });
    }

    let unread = || "the game's icon frame cannot be read".to_string();
    let cut = Imgcut::parse(frame).ok().and_then(|doc| doc.cut(0).cloned()).ok_or_else(unread)?;
    let (wide, tall) = u32::try_from(cut.width).ok().zip(u32::try_from(cut.height).ok()).filter(|(wide, tall)| *wide > 0 && *tall > 0).ok_or_else(unread)?;
    let mut placed = RgbaImage::new(width, height);

    if icon.dimensions() == (wide, tall) {
        imageops::replace(&mut placed, &icon, i64::from(cut.x), i64::from(cut.y));

        return Ok(Fitted { body: encoded(&placed)?, reshaped: None });
    }

    let art = trimmed(&icon).ok_or_else(|| "has nothing drawn on it".to_string())?;
    let (art, across, down) = fitted(&art, wide, tall);

    imageops::replace(&mut placed, &art, i64::from(cut.x) + i64::from(across), i64::from(cut.y) + i64::from(down));

    Ok(Fitted { body: encoded(&placed)?, reshaped: Some(icon.dimensions()) })
}

fn notch(y: u32) -> u32 {
    BANNER_NOTCH_RIGHT.saturating_sub(y.saturating_sub(BANNER_NOTCH_TOP))
}

pub(super) fn banner(icon: &[u8]) -> Result<Vec<u8>, String> {
    let mut icon = decoded(icon)?;

    if icon.dimensions() == BANNER_CANVAS {
        return encoded(&icon);
    }

    if icon.dimensions() != BANNER_SOURCE {
        return Err(format!("is {}x{} and BCU's are {}x{}", icon.width(), icon.height(), BANNER_SOURCE.0, BANNER_SOURCE.1));
    }

    for row in 0..BANNER_SOURCE.1 {
        let lowest = BANNER_TOP + (row + 1) * BANNER_SIZE.1 / BANNER_SOURCE.1 - 1;

        if lowest < BANNER_NOTCH_TOP {
            continue;
        }

        let kept = (notch(lowest).saturating_sub(BANNER_LEFT) * BANNER_SOURCE.0 / BANNER_SIZE.0).saturating_sub(BANNER_MARGIN).min(BANNER_SOURCE.0 - 1);
        let ink = *icon.get_pixel(kept, row);

        for column in kept + 1..BANNER_SOURCE.0 {
            icon.put_pixel(column, row, ink);
        }
    }

    let grown = imageops::resize(&icon, BANNER_SIZE.0, BANNER_SIZE.1, FilterType::CatmullRom);
    let mut placed = RgbaImage::new(BANNER_CANVAS.0, BANNER_CANVAS.1);

    imageops::replace(&mut placed, &grown, i64::from(BANNER_LEFT), i64::from(BANNER_TOP));

    for y in BANNER_NOTCH_TOP..BANNER_TOP + BANNER_SIZE.1 {
        for x in notch(y) + 1..BANNER_LEFT + BANNER_SIZE.0 {
            placed.put_pixel(x, y, Rgba([0, 0, 0, 0]));
        }
    }

    encoded(&placed)
}

pub(super) fn placeholder(id: i32) -> Result<Vec<u8>, String> {
    let font = FontRef::try_from_slice(assets::FONT_LATIN_BOLD).map_err(|err| format!("the placeholder's font cannot be read ({err})"))?;
    let lines = [PLACEHOLDER_TAG.to_owned(), id.to_string()];
    let mut canvas = RgbaImage::new(PLACEHOLDER_SIDE, PLACEHOLDER_SIDE);
    let first = (PLACEHOLDER_SIDE as i32 - PLACEHOLDER_LINE * lines.len() as i32) / 2;

    let laid: Vec<(i32, i32, PxScale, &str)> = lines
        .iter()
        .enumerate()
        .map(|(at, line)| {
            let mut size = PLACEHOLDER_TEXT;

            while size > PLACEHOLDER_SMALLEST && text_size(PxScale::from(size), &font, line).0 > PLACEHOLDER_ROOM {
                size -= 1.0;
            }

            let scale = PxScale::from(size);
            let across = (PLACEHOLDER_SIDE as i32 - text_size(scale, &font, line).0 as i32) / 2;
            let down = first + PLACEHOLDER_LINE * at as i32 + ((PLACEHOLDER_LINE as f32 - font.as_scaled(scale).height()) / 2.0).round() as i32;

            (across, down, scale, line.as_str())
        })
        .collect();

    for (across, down, scale, line) in &laid {
        for nudge_x in -PLACEHOLDER_RIM..=PLACEHOLDER_RIM {
            for nudge_y in -PLACEHOLDER_RIM..=PLACEHOLDER_RIM {
                draw_text_mut(&mut canvas, PLACEHOLDER_INK, across + nudge_x, down + nudge_y, *scale, &font, line);
            }
        }
    }

    for (across, down, scale, line) in &laid {
        draw_text_mut(&mut canvas, PLACEHOLDER_FILL, *across, *down, *scale, &font, line);
    }

    encoded(&canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: &[u8] = b"[imgcut]\n0\nuni.png\n1\n9,21,110,85,icon\n";

    fn png(width: u32, height: u32, paint: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        encoded(&RgbaImage::from_fn(width, height, |x, y| Rgba(paint(x, y)))).expect("encoded")
    }

    fn read(bytes: &[u8]) -> RgbaImage {
        decoded(bytes).expect("decoded")
    }

    // An icon of the frame's own size is placed untouched, padding and all.
    #[test]
    fn an_icon_of_the_right_size_is_only_framed() {
        let icon = png(110, 85, |x, _| if x < 4 { [0, 0, 0, 0] } else { [200, 10, 10, 255] });
        let fitted = deploy(&icon, FRAME, &png(128, 128, |_, _| [0, 0, 0, 0])).expect("fitted");
        let placed = read(&fitted.body);

        assert!(fitted.reshaped.is_none());
        assert_eq!(placed.dimensions(), (128, 128));
        assert_eq!(placed.get_pixel(9, 21)[3], 0);
        assert_eq!(placed.get_pixel(13, 21).0, [200, 10, 10, 255]);
        assert_eq!(placed.get_pixel(118, 105).0, [200, 10, 10, 255]);
        assert_eq!(placed.get_pixel(119, 105)[3], 0);
    }

    // A taller icon loses its padding and is brought to the frame's size; one of another shape
    // keeps its proportions and sits in the middle.
    #[test]
    fn an_icon_of_another_size_is_trimmed_and_fitted() {
        let canvas = png(128, 128, |_, _| [0, 0, 0, 0]);
        let tall = png(114, 94, |x, y| if (2..112).contains(&x) && (2..92).contains(&y) { [10, 200, 10, 255] } else { [0, 0, 0, 0] });
        let fitted = deploy(&tall, FRAME, &canvas).expect("fitted");
        let placed = read(&fitted.body);

        assert_eq!(fitted.reshaped, Some((114, 94)));
        assert_eq!(placed.get_pixel(9, 21)[3], 255);
        assert_eq!(placed.get_pixel(118, 105)[3], 255);
        assert_eq!(placed.get_pixel(8, 21)[3], 0);
        assert_eq!(placed.get_pixel(64, 106)[3], 0);

        let wide = png(98, 56, |_, _| [10, 10, 200, 255]);
        let placed = read(&deploy(&wide, FRAME, &canvas).expect("fitted").body);

        assert_eq!(placed.get_pixel(64, 21)[3], 0);
        assert_eq!(placed.get_pixel(9, 63)[3], 255);
        assert_eq!(placed.get_pixel(118, 63)[3], 255);
        assert_eq!(placed.get_pixel(64, 105)[3], 0);
    }

    // BCU bakes a black corner into its small banner; the game's is three and a half times the
    // size on a wide sheet with that corner left clear.
    #[test]
    fn a_banner_is_grown_onto_the_games_sheet_without_its_black_corner() {
        let small = png(85, 32, |x, y| if y >= 20 && x + y >= 70 { [0, 0, 0, 255] } else { [250, 250, 250, 255] });
        let placed = read(&banner(&small).expect("converted"));

        assert_eq!(placed.dimensions(), (512, 128));
        assert_eq!(placed.get_pixel(100, 50).0, [250, 250, 250, 255]);
        assert_eq!(placed.get_pixel(310, 60)[3], 255);
        assert_eq!(placed.get_pixel(311, 60)[3], 0);
        assert_eq!(placed.get_pixel(250, 100)[3], 0);
        assert_eq!(placed.get_pixel(12, 50)[3], 0);
        assert_eq!(placed.get_pixel(100, 113)[3], 0);

        for y in 70..113 {
            let edge = placed.get_pixel(notch(y), y);

            assert!(edge[3] == 255 && edge[0] > 200, "row {y} keeps a dark edge: {edge:?}");
        }

        assert!(banner(&png(64, 50, |_, _| [0, 0, 0, 255])).is_err());
    }

    #[test]
    fn a_placeholder_carries_its_number() {
        let seven = read(&placeholder(7).expect("drawn"));
        let long = read(&placeholder(1234).expect("drawn"));

        assert_eq!(seven.dimensions(), (64, 64));
        assert!(seven.pixels().any(|pixel| pixel.0 == PLACEHOLDER_FILL.0));
        assert!(seven.pixels().any(|pixel| pixel[3] == 0));
        assert_ne!(seven.as_raw(), long.as_raw());
        assert!((0..64).all(|y| long.get_pixel(0, y)[3] == 0 && long.get_pixel(63, y)[3] == 0));
    }
}
