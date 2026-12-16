use std::io::Cursor;

use codex::bcu::layout::{Rig, Track};
use codex::graphics::rig::Model;
use codex::graphics::tools::crash::{self, Fault, Side};
use codex::graphics::tools::property;
use image::{imageops, ImageFormat, RgbaImage};

use crate::domains::studio::Aim;
use crate::systems::animation::authoring::{Imgcut, Maanim, Mamodel};
use crate::Vfs;

use super::{counted, grave, plain, Converted, Note};

const SHEET_EXT: &str = "png";
const CUTS_EXT: &str = "imgcut";
const MODEL_EXT: &str = "mamodel";
const ANIM_EXT: &str = "maanim";

const ICON_FRAME: &str = "uni.imgcut";

const SCALE: i32 = 8;
const SCALES: [i32; 3] = [8, 9, 10];
const WHOLE_SCALE: i32 = 53;

const NO_PART: i32 = -1;

fn seat(track: Track, stem: &str) -> Option<String> {
    let tag = match track {
        Track::Walk => "00",
        Track::Idle => "01",
        Track::Attack => "02",
        Track::Knockback => "03",
        Track::BurrowDown => "_zombie00",
        Track::BurrowMove => "_zombie01",
        Track::BurrowUp => "_zombie02",
        Track::Soul => return None,
    };

    Some(format!("{stem}{tag}.{ANIM_EXT}"))
}

fn label(track: Track) -> &'static str {
    match track {
        Track::Walk => "Walk",
        Track::Idle => "Idle",
        Track::Attack => "Attack",
        Track::Knockback => "Knockback",
        Track::BurrowDown => "Burrow",
        Track::BurrowMove => "Burrowed",
        Track::BurrowUp => "Surface",
        Track::Soul => "Soul",
    }
}

fn optional(track: Track) -> bool {
    matches!(track, Track::BurrowDown | Track::BurrowMove | Track::BurrowUp)
}

fn side(aim: &Aim) -> Option<Side> {
    match aim {
        Aim::Cat { .. } => Some(Side::Cat),
        Aim::Enemy { .. } => Some(Side::Enemy),
        Aim::Blank | Aim::Zip(_) => None,
    }
}

fn lacking(model: &Model, side: Side) -> bool {
    crash::alignment_faults(model, side).iter().any(|sited| matches!(sited.fault, Fault::MissingAlignment { .. }))
}

fn model(bytes: &[u8], unit: i32, side: Side, notes: &mut Vec<Note>) -> Result<Mamodel, String> {
    let mut doc = Mamodel::parse(bytes).map_err(|err| format!("The model cannot be read: {err}"))?;

    doc.restamp(unit);

    let unanchored: Vec<usize> = (0..doc.offsets()).filter(|row| doc.anchor(*row) == Some(NO_PART)).collect();
    let moved = unanchored.iter().filter(|row| doc.set_anchor(**row, 0)).count();

    if moved > 0 {
        plain(notes, format!("Model: {} named no part, pointed at part 0 as BCU reads it", counted(moved, "offset row")));
    }

    let mut added = 0;

    while lacking(doc.model(), side) && doc.add_offset().is_some() {
        added += 1;
    }

    if added > 0 {
        plain(notes, format!("Model: added {} the game reads", counted(added, "empty offset row")));
    }

    let mut faults = crash::model_faults(doc.model());

    faults.extend(crash::sheet_faults(doc.model(), unit));
    faults.extend(crash::alignment_faults(doc.model(), side));
    grave(notes, "Model", &faults);

    Ok(doc)
}

fn track(kind: Track, bytes: &[u8], model: &Model, side: Side, notes: &mut Vec<Note>) -> Option<Vec<u8>> {
    let heading = label(kind);

    let mut doc = Maanim::parse(bytes)
        .inspect_err(|err| notes.push(Note { text: format!("{heading}: cannot be read, left out ({err})"), grave: true }))
        .ok()?;

    if optional(kind) && doc.tracks().is_empty() {
        return None;
    }

    let scaled = |doc: &Maanim, part: i32| doc.tracks().iter().any(|held| held.part == part && SCALES.contains(&held.kind));

    let whole: Vec<usize> = (0..doc.tracks().len()).filter(|at| doc.tracks()[*at].kind == WHOLE_SCALE).collect();
    let (mut turned, mut stuck) = (0, 0);

    for at in whole {
        let part = doc.tracks()[at].part;

        if scaled(&doc, part) {
            stuck += 1;
            continue;
        }

        if let Some(held) = doc.edit(at) {
            held.kind = SCALE;
            turned += 1;
        }
    }

    let foreign = doc.tracks().iter().filter(|held| held.kind != WHOLE_SCALE && property::property(held.kind).is_none()).count();

    if turned > 0 {
        plain(notes, format!("{heading}: {} written as the game's scale", counted(turned, "whole scale channel")));
    }

    if stuck > 0 {
        plain(notes, format!("{heading}: {} beside a scale, only BCU draws that", counted(stuck, "whole scale channel")));
    }

    if foreign > 0 {
        plain(notes, format!("{heading}: {} only BCU draws, left as it is", counted(foreign, "channel")));
    }

    let anim = doc.shared();
    let mut faults = crash::anim_faults(&anim, model);

    if kind == Track::Attack {
        faults.extend(crash::attack_faults(&anim, side));
    }

    grave(notes, heading, &faults);

    Some(if turned > 0 { doc.write() } else { bytes.to_vec() })
}

fn framed(icon: &[u8], frame: &[u8], held: &[u8]) -> Result<Vec<u8>, String> {
    let icon = image::load_from_memory(icon).map_err(|err| format!("cannot be decoded ({err})"))?.to_rgba8();
    let canvas = image::load_from_memory(held).map_err(|err| format!("the unit's own icon cannot be decoded ({err})"))?;
    let (width, height) = (canvas.width(), canvas.height());

    if icon.dimensions() == (width, height) {
        return encoded(&icon);
    }

    let cut = Imgcut::parse(frame).ok().and_then(|doc| doc.cut(0).cloned()).ok_or_else(|| "the game's icon frame cannot be read".to_string())?;
    let fits = u32::try_from(cut.width).ok() == Some(icon.width()) && u32::try_from(cut.height).ok() == Some(icon.height());

    if !fits {
        return Err(format!("is {}x{} and the game's is {}x{}", icon.width(), icon.height(), cut.width, cut.height));
    }

    let mut placed = RgbaImage::new(width, height);

    imageops::replace(&mut placed, &icon, i64::from(cut.x), i64::from(cut.y));
    encoded(&placed)
}

fn encoded(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut held = Cursor::new(Vec::new());

    image.write_to(&mut held, ImageFormat::Png).map_err(|err| format!("cannot be encoded ({err})"))?;

    Ok(held.into_inner())
}

pub(super) fn unit(vfs: &Vfs, rig: &Rig, aim: &Aim) -> Result<Converted, String> {
    let (Some(stem), Some(unit), Some(side)) = (aim.stem(), aim.unit(), side(aim)) else {
        return Err("The target names no unit".to_string());
    };

    let (Some(sheet), Some(cuts), Some(raw)) = (rig.sheet.as_deref(), rig.cuts.as_deref(), rig.model.as_deref()) else {
        return Err("The rig is missing its sheet, cut list or model".to_string());
    };

    let mut notes = Vec::new();
    let mut files = Vec::new();

    grave(&mut notes, "Sheet", &crash::image_faults(sheet));
    files.push((format!("{stem}.{SHEET_EXT}"), sheet.to_vec()));

    let named = format!("{stem}.{SHEET_EXT}");
    let mut list = Imgcut::parse(cuts).map_err(|err| format!("The cut list cannot be read: {err}"))?;

    list.set_sheet(&named);
    files.push((format!("{stem}.{CUTS_EXT}"), list.write()));

    let doc = model(raw, unit, side, &mut notes)?;

    files.push((format!("{stem}.{MODEL_EXT}"), doc.write()));

    for (kind, bytes) in &rig.tracks {
        let Some(name) = seat(*kind, &stem) else {
            continue;
        };

        if let Some(body) = track(*kind, bytes, doc.model(), side, &mut notes) {
            files.push((name, body));
        }
    }

    if rig.track(Track::Attack).is_none() {
        notes.push(Note { text: "Attack: the rig has none and the game divides by its length".to_owned(), grave: true });
    }

    if side == Side::Cat
        && let Some(icon) = rig.deploy_icon.as_deref()
    {
        let name = format!("uni{stem}00.{SHEET_EXT}");

        match vfs.load(ICON_FRAME).zip(vfs.load(&name)).map(|(frame, held)| framed(icon, &frame, &held)) {
            Some(Ok(body)) => files.push((name, body)),
            Some(Err(reason)) => plain(&mut notes, format!("Deploy icon: {reason}, left out")),
            None => plain(&mut notes, "Deploy icon: the unit has no icon in the game to match, left out".to_owned()),
        }
    }

    if rig.display_icon.is_some() {
        plain(&mut notes, "Display icon: the game has no file of its shape, left out".to_owned());
    }

    Ok(Converted { files, notes })
}


pub(super) fn soul(rig: &Rig, stem: &str) -> Result<Converted, String> {
    let (Some(sheet), Some(cuts), Some(raw), Some(motion)) = (rig.sheet.as_deref(), rig.cuts.as_deref(), rig.model.as_deref(), rig.track(Track::Soul)) else {
        return Err("The soul is missing its sheet, cut list, model or animation".to_string());
    };

    let mut notes = Vec::new();
    let mut files = Vec::new();

    grave(&mut notes, "Sheet", &crash::image_faults(sheet));
    files.push((format!("{stem}.{SHEET_EXT}"), sheet.to_vec()));

    let named = format!("{stem}.{SHEET_EXT}");
    let mut list = Imgcut::parse(cuts).map_err(|err| format!("The cut list cannot be read: {err}"))?;

    list.set_sheet(&named);
    files.push((format!("{stem}.{CUTS_EXT}"), list.write()));

    let doc = Mamodel::parse(raw).map_err(|err| format!("The model cannot be read: {err}"))?;

    grave(&mut notes, "Model", &crash::model_faults(doc.model()));
    files.push((format!("{stem}.{MODEL_EXT}"), raw.to_vec()));

    if let Some(body) = track(Track::Soul, motion, doc.model(), Side::Either, &mut notes) {
        files.push((format!("{stem}.{ANIM_EXT}"), body));
    }

    Ok(Converted { files, notes })
}

#[cfg(test)]
mod tests {
    use codex::bcu::layout::Base;

    use super::*;

    const CUTS: &[u8] = b"[imgcut]\n0\ndog\n2\n0,0,8,8,head\n8,0,8,8,body\n";
    const MODEL: &[u8] = b"[mamodel]\n3\n2\n-1,-1,0,0,0,0,0,0,1000,1000,0,1000,0,root\n0,0,1,1,0,0,0,0,1000,1000,0,1000,0,body\n1000,3600,1000\n1\n-1,0,0,0,0,0,base\n";
    const WALK: &[u8] = b"[maanim]\n1\n2\n1,53,-1,0,0,grow\n2\n0,1000,0,0,\n10,1200,0,0,\n1,4,-1,0,0,slide\n2\n0,0,0,0,\n10,5,0,0,\n";
    const ATTACK: &[u8] = b"[maanim]\n1\n1\n1,4,1,0,0,lunge\n2\n0,0,0,0,\n12,9,0,0,\n";
    const EMPTY: &[u8] = b"[maanim]\n1\n0\n";
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

    fn rig() -> Rig {
        Rig {
            name: "dog".to_owned(),
            base: Base::Animation,
            sheet: Some(PNG.to_vec()),
            cuts: Some(CUTS.to_vec()),
            model: Some(MODEL.to_vec()),
            tracks: vec![
                (Track::Walk, WALK.to_vec()),
                (Track::Attack, ATTACK.to_vec()),
                (Track::BurrowDown, EMPTY.to_vec()),
            ],
            deploy_icon: None,
            display_icon: None,
        }
    }

    fn body<'a>(converted: &'a Converted, name: &str) -> &'a str {
        let (_, bytes) = converted.files.iter().find(|(held, _)| held == name).expect("the file was written");

        std::str::from_utf8(bytes).expect("text")
    }

    // The game names every file after the unit, draws only parts stamped with that unit,
    // and a cat reads two offset rows where BCU is happy with one that points nowhere.
    #[test]
    fn a_rig_lands_under_the_units_names_with_what_the_game_needs() {
        let aim = Aim::Cat { id: 44, form: 2, name: String::new() };
        let converted = unit(&Vfs::detached(), &rig(), &aim).expect("converted");
        let names: Vec<&str> = converted.files.iter().map(|(name, _)| name.as_str()).collect();

        assert_eq!(names, ["044_s.png", "044_s.imgcut", "044_s.mamodel", "044_s00.maanim", "044_s02.maanim"]);
        assert!(body(&converted, "044_s.imgcut").contains("\n044_s.png\n"));

        let model = Model::parse(body(&converted, "044_s.mamodel")).expect("a model");

        assert_eq!(model.parts.iter().map(|part| part.id).collect::<Vec<i32>>(), [-1, 44]);
        assert_eq!(model.alignment.iter().map(|row| row.part).collect::<Vec<i32>>(), [0, 0]);
        assert!(converted.notes.iter().all(|note| !note.grave), "{:?}", converted.notes);
    }

    // BCU's whole scale channel is the game's scale channel when nothing else scales the part.
    #[test]
    fn a_whole_scale_channel_becomes_the_games_scale() {
        let aim = Aim::Enemy { id: 7, name: String::new() };
        let converted = unit(&Vfs::detached(), &rig(), &aim).expect("converted");

        assert!(body(&converted, "007_e00.maanim").contains("1,8,-1,0,0,grow"));
        assert_eq!(converted.files[4].1, ATTACK, "an untouched track is written as it came");
    }

    #[test]
    fn what_would_crash_the_game_is_named() {
        let mut broken = rig();

        broken.model = Some(String::from_utf8_lossy(MODEL).replace("1000,3600,1000", "0,3600,1000").into_bytes());
        broken.tracks.retain(|(kind, _)| *kind != Track::Attack);
        broken.sheet = Some(b"RIFF\x10\0\0\0WEBPVP8 ".to_vec());

        let aim = Aim::Enemy { id: 7, name: String::new() };
        let converted = unit(&Vfs::detached(), &broken, &aim).expect("converted");
        let graves: Vec<&str> = converted.notes.iter().filter(|note| note.grave).map(|note| note.text.as_str()).collect();

        assert_eq!(graves.len(), 3, "{graves:?}");
        assert!(graves[0].starts_with("Sheet: It is a WebP image"));
        assert!(graves[1].starts_with("Model: Scale unit is 0"));
        assert!(graves[2].starts_with("Attack: the rig has none"));
    }

    #[test]
    fn a_target_that_is_not_a_unit_is_refused() {
        assert!(unit(&Vfs::detached(), &rig(), &Aim::Zip("dog".to_owned())).is_err());
        assert!(unit(&Vfs::detached(), &rig(), &Aim::Blank).is_err());
    }
}
