use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use image::imageops::{self, FilterType};
use rayon::prelude::*;
use codex::chapter::stage::castle;
use codex::graphics::rig::SpriteSheet;
use tracing::warn;

use crate::Vfs;

use super::background::Still;

fn numbered(name: &str) -> Option<u32> {
    let digits: String = name.strip_prefix(castle::LEAD)?.chars().take_while(char::is_ascii_digit).collect();

    digits.parse().ok()
}

fn held(vfs: &Vfs, name: &str) -> Result<Arc<[u8]>, String> {
    let path = vfs.find(name).ok_or_else(|| format!("{name} is not within the mount"))?;

    vfs.source(&path).read().map_err(|err| format!("{name} could not be read: {err}"))
}

pub fn ids(vfs: &Vfs) -> Vec<u32> {
    let listed: BTreeSet<u32> = vfs.glob(castle::LEAD).iter().filter_map(|name| numbered(name)).collect();

    listed.into_iter().filter(|id| vfs.find(castle::sheet_name(*id).as_str()).is_some()).collect()
}

pub fn variant(vfs: &Vfs, place: u32) -> i32 {
    held(vfs, castle::TABLE).map_or(0, |table| castle::variant(table, place))
}

pub fn still(vfs: &Vfs, id: u32, variant: i32, height: u32) -> Result<Still, String> {
    let png = held(vfs, &castle::sheet_name(id))?;
    let cuts = held(vfs, &castle::cuts_name(variant))?;
    let sheet = SpriteSheet::parse(&png, &cuts).map_err(|err| err.to_string())?;
    let cut = sheet.cuts.first().ok_or("the cut list is empty")?;
    let image = image::load_from_memory(&png).map_err(|err| err.to_string())?.to_rgba8();
    let (left, top) = (cut.x.max(0) as u32, cut.y.max(0) as u32);
    let wide = (cut.width.max(0) as u32).min(image.width().saturating_sub(left));
    let tall = (cut.height.max(0) as u32).min(image.height().saturating_sub(top));

    if wide == 0 || tall == 0 {
        return Err("the first cut holds no pixels".to_owned());
    }

    let height = height.max(1);
    let width = ((wide as f32 * height as f32 / tall as f32).round() as u32).max(1);
    let drawn = imageops::resize(&imageops::crop_imm(&image, left, top, wide, tall).to_image(), width, height, FilterType::Triangle);

    Ok(Still { id, width, height, pixels: drawn.into_raw() })
}

pub fn stills(vfs: &Vfs, ids: &[u32], variant: i32, height: u32, emit: impl Fn(Still) + Sync, abort: &AtomicBool) {
    ids.par_iter().for_each(|id| {
        if abort.load(Ordering::Relaxed) {
            return;
        }

        match still(vfs, *id, variant, height) {
            Ok(drawn) => emit(drawn),
            Err(err) => warn!(id, "Enemy base still could not be drawn: {}", err),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::numbered;

    // A regional copy carries the same id as the plain sheet, and the cut list is not a castle.
    #[test]
    fn a_castle_sheet_is_numbered_by_its_leading_digits() {
        assert_eq!(numbered("rc005.png"), Some(5));
        assert_eq!(numbered("rc012_en.png"), Some(12));
        assert_eq!(numbered("rc.png"), None);
        assert_eq!(numbered("castle_rc00.imgcut"), None);
    }
}
