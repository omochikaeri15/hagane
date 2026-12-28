use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::common::files::formats::{fitting_cut, imgcut};
use crate::{Source, Vault, Vfs};

const SHEET_IMAGE: &str = ".png";

struct Layer {
    png: Source,
    cut: Option<Source>,
    stem: String,
}

fn layers(vfs: &Vfs, name: &str) -> Vec<Layer> {
    vfs.list(&format!("{name}{SHEET_IMAGE}"))
        .into_iter()
        .map(|png| {
            let stem = png.file_stem().map_or_else(|| name.to_owned(), |stem| stem.to_string_lossy().into_owned());
            let cut = vfs.locate(&format!("{stem}.imgcut")).or_else(|| vfs.locate(&format!("{name}.imgcut"))).map(|cut| vfs.source(&cut));

            Layer { png: vfs.source(&png), cut, stem }
        })
        .collect()
}

fn drawable(png: &Source, cut: &Source) -> BTreeSet<usize> {
    let Some(sheet) = imgcut::parse(png, cut) else {
        return BTreeSet::new();
    };
    let Some(image) = sheet.image_data.as_ref() else {
        return BTreeSet::new();
    };

    sheet
        .cuts
        .iter()
        .enumerate()
        .filter(|(_, cut)| fitting_cut(cut, image.width(), image.height()).is_some())
        .map(|(icon, _)| icon)
        .collect()
}

fn layered(vfs: &Vfs, traced: &BTreeSet<PathBuf>) -> BTreeSet<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();

    for name in traced.iter().filter_map(|path| path.file_name()?.to_str()) {
        if let Some(base) = vfs.stripped(name).filter(|base| base.ends_with(SHEET_IMAGE)) {
            *seen.entry(base).or_default() += 1;
        }
    }

    seen.into_iter().filter(|(_, layers)| *layers > 1).filter_map(|(base, _)| base.strip_suffix(SHEET_IMAGE).map(str::to_owned)).collect()
}

fn shadowed(vfs: &Vfs, traced: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    let mut shadowed = BTreeSet::new();

    for sheet in layered(vfs, traced) {
        let mut covered: BTreeSet<usize> = BTreeSet::new();

        for layer in layers(vfs, &sheet) {
            let Some(cut) = layer.cut.as_ref() else {
                continue;
            };
            let icons = drawable(&layer.png, cut);

            if icons.is_subset(&covered) {
                let own = cut.path.file_stem().and_then(|stem| stem.to_str()) == Some(layer.stem.as_str());

                if own {
                    shadowed.insert(cut.path.clone());
                }

                shadowed.insert(layer.png.path);
            } else {
                covered.extend(icons);
            }
        }
    }

    shadowed
}

pub fn kept(vault: &Vault) -> Vec<(Box<str>, PathBuf)> {
    let traced = vault.vfs.traced();
    let shadowed = shadowed(&vault.vfs, &traced);

    traced
        .into_iter()
        .filter(|path| !shadowed.contains(path))
        .filter_map(|path| Some((Box::from(path.file_name()?.to_str()?), path)))
        .collect()
}
