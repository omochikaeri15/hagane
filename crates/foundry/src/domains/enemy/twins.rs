use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::Vfs;

use super::scanner::EnemyEntry;

type Picture = ((u32, u32), Vec<u8>);

pub struct Twins {
    icons: Vec<(u32, PathBuf)>,
    files: HashSet<String>,
    groups: Vec<Vec<u32>>,
    seats: HashMap<u32, usize>,
}

fn picture(vfs: &Vfs, path: &Path) -> Option<Picture> {
    let decoded = image::load_from_memory(&vfs.read(path).ok()?).ok()?.into_rgba8();

    Some((decoded.dimensions(), decoded.into_raw()))
}

fn roster(enemies: &HashMap<u32, EnemyEntry>) -> Vec<(u32, &Path)> {
    let mut icons: Vec<(u32, &Path)> = enemies.values().filter_map(|enemy| Some((enemy.id, enemy.icon_path.as_deref()?))).collect();

    icons.sort_unstable();
    icons
}

fn groups<'a>(icons: impl IntoIterator<Item = (u32, &'a Path)>, vfs: &Vfs) -> Vec<Vec<u32>> {
    let mut shared: HashMap<Picture, Vec<u32>> = HashMap::new();

    for (id, path) in icons {
        if let Some(picture) = picture(vfs, path) {
            shared.entry(picture).or_default().push(id);
        }
    }

    let mut found: Vec<Vec<u32>> = shared.into_values().filter(|ids| ids.len() > 1).collect();

    found.sort_unstable();
    found
}

impl Twins {
    pub(crate) fn find(enemies: &HashMap<u32, EnemyEntry>, vfs: &Vfs) -> Self {
        let icons = roster(enemies);
        let files = icons.iter().filter_map(|(_, path)| Some(path.file_name()?.to_str()?.to_ascii_lowercase())).collect();
        let groups = groups(icons.iter().copied(), vfs);
        let seats = groups.iter().enumerate().flat_map(|(seat, ids)| ids.iter().map(move |id| (*id, seat))).collect();

        Self { icons: icons.into_iter().map(|(id, path)| (id, path.to_path_buf())).collect(), files, groups, seats }
    }

    pub(crate) fn covers(&self, enemies: &HashMap<u32, EnemyEntry>) -> bool {
        roster(enemies).into_iter().eq(self.icons.iter().map(|(id, path)| (*id, path.as_path())))
    }

    pub(crate) fn reads(&self, filename: &str) -> bool {
        self.files.contains(&filename.to_ascii_lowercase())
    }

    pub fn of(&self, id: u32) -> impl Iterator<Item = u32> {
        self.seats.get(&id).and_then(|seat| self.groups.get(*seat)).into_iter().flatten().copied().filter(move |other| *other != id)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::Arc;

    use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

    use crate::Memory;

    use super::*;

    fn png(picture: DynamicImage) -> Arc<[u8]> {
        let mut bytes = Vec::new();

        picture.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png).unwrap();
        Arc::from(bytes)
    }

    #[test]
    fn enemies_with_the_same_picture_are_twins_however_it_was_saved() {
        // Same pixels, saved once without an alpha channel and once with, so the bytes differ
        let plain = png(DynamicImage::ImageRgb8(RgbImage::from_pixel(2, 2, Rgb([200, 40, 40]))));
        let keyed = png(DynamicImage::ImageRgba8(RgbaImage::from_pixel(2, 2, Rgba([200, 40, 40, 255]))));
        let other = png(DynamicImage::ImageRgba8(RgbaImage::from_pixel(2, 2, Rgba([40, 40, 200, 255]))));
        let broken: Arc<[u8]> = Arc::from(&b"not a picture"[..]);
        let vfs = Vfs::with_priority(&[]);

        assert_ne!(plain, keyed);
        vfs.create(Memory { key: "game", files: vec![("a.png".into(), plain), ("b.png".into(), keyed), ("c.png".into(), other), ("d.png".into(), Arc::clone(&broken)), ("e.png".into(), broken)] }).unwrap();

        let paths: Vec<PathBuf> = ["a.png", "b.png", "c.png", "d.png", "e.png"].iter().map(|name| vfs.find(*name).unwrap()).collect();
        let cast = [(7, 0), (9, 1), (11, 2), (13, 3), (15, 4)];

        // Two files that will not open show no icon at all, so they are never twins
        assert_eq!(groups(cast.iter().map(|(id, at)| (*id, paths[*at].as_path())), &vfs), [[7, 9]]);
    }
}
