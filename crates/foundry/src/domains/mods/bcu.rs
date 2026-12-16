use std::fmt;
use std::fs;
use std::io::Cursor;
use std::path::Path;

use codex::bcu::cryptology;
use codex::bcu::layout::{Base, Layout, Rig, Track};
use codex::graphics::rig::Model;
use codex::graphics::tools::crash::{self, Encoding, Fault, Side, Sited};
use codex::graphics::tools::property;
use image::{imageops, ImageFormat, RgbaImage};
use tracing::{debug, error, info, warn};

use crate::domains::studio::Aim;
use crate::systems::animation::authoring::{Imgcut, Maanim, Mamodel};
use crate::Vfs;

use super::create;

const SHEET_EXT: &str = "png";
const CUTS_EXT: &str = "imgcut";
const MODEL_EXT: &str = "mamodel";
const ANIM_EXT: &str = "maanim";

const ICON_FRAME: &str = "uni.imgcut";

const SCALE: i32 = 8;
const SCALES: [i32; 3] = [8, 9, 10];
const WHOLE_SCALE: i32 = 53;

const NO_PART: i32 = -1;

pub const WRONG_PASSWORD: &str = "Incorrect password";

pub struct Probe {
    bytes: Vec<u8>,
    checksum: [u8; 16],
}

impl fmt::Debug for Probe {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Probe").field("bytes", &self.bytes.len()).finish()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Left {
    pub souls: usize,
    pub backgrounds: usize,
    pub castles: usize,
    pub musics: usize,
    pub replays: usize,
}

pub struct Pack {
    pub rigs: Vec<Rig>,
    pub left: Left,
}

impl fmt::Debug for Pack {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Pack").field("rigs", &self.rigs.len()).field("left", &self.left).finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    pub grave: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub files: Vec<(String, Vec<u8>)>,
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    pub files: usize,
    pub notes: Vec<Note>,
}

impl Probe {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|err| {
            error!(path = %path.display(), "Failed to read a BCU pack: {}", err);
            err.to_string()
        })?;

        let checksum = cryptology::extract_password_checksum(&bytes, false).map_err(|err| {
            warn!(path = %path.display(), "The file is not a BCU pack: {}", err);
            "This is not a BCU pack".to_string()
        })?;

        Ok(Self { bytes, checksum })
    }

    pub fn protected(&self) -> bool {
        cryptology::protected(&self.checksum)
    }

    pub fn unlocks(&self, password: &str) -> bool {
        cryptology::unlocks(password, &self.checksum)
    }

    pub fn open(&self, password: &str) -> Result<Pack, String> {
        if !self.unlocks(password) {
            return Err(WRONG_PASSWORD.to_string());
        }

        let opened = cryptology::decrypt(&self.bytes, &cryptology::derive_decryption_key(password)).map_err(|err| {
            error!("Failed to open a BCU pack: {}", err);
            err.to_string()
        })?;

        let layout = Layout::sort(opened);
        let (rigs, souls): (Vec<Rig>, Vec<Rig>) = layout.rigs.into_iter().partition(|rig| rig.base == Base::Animation);

        let left = Left {
            souls: souls.len(),
            backgrounds: layout.backgrounds,
            castles: layout.castles,
            musics: layout.musics,
            replays: layout.replays,
        };

        info!(rigs = rigs.len(), souls = left.souls, backgrounds = left.backgrounds, castles = left.castles, musics = left.musics, "Opened a BCU pack");

        Ok(Pack { rigs, left })
    }
}

impl Left {
    pub fn lines(self) -> Vec<String> {
        [
            (self.souls, "soul"),
            (self.backgrounds, "background"),
            (self.castles, "castle"),
            (self.musics, "music track"),
            (self.replays, "replay"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, noun)| match count {
            1 => format!("1 {noun}"),
            _ => format!("{count} {noun}s"),
        })
        .collect()
    }
}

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

fn encoding(found: Encoding) -> &'static str {
    match found {
        Encoding::Webp => "a WebP image",
        Encoding::Jpeg => "a JPEG image",
        Encoding::Gif => "a GIF image",
        Encoding::Bmp => "a bitmap image",
        _ => "not a PNG image",
    }
}

fn detail(sited: &Sited) -> String {
    match sited.fault {
        Fault::ScaleUnit => "Scale unit is 0 and the game divides by it".to_owned(),
        Fault::OpacityUnit => "Opacity unit is 0 and the game divides by it".to_owned(),
        Fault::PolynomialTie { first, second, frame } => {
            format!("Keyframes {first} and {second} share frame {frame} in a curved run and the game divides by the gap")
        }
        Fault::ForeignSheet { id } => format!("A part draws from sheet {id} which the unit doesnt load"),
        Fault::AttackLength => "The attack has no length and the game divides by it".to_owned(),
        Fault::EndlessAttack => "The attack loops forever on frame 0 and the game divides by its length".to_owned(),
        Fault::MissingAlignment { row } => format!("Offset row {row} is missing and the game reads a null pointer"),
        Fault::StrayAlignment { row, part } => format!("Offset row {row} names part {part} which the model doesnt hold"),
        Fault::ForeignImage { found } => format!("The sprite sheet is {} and the game only decodes PNG", encoding(found)),
        _ => "The game faults on this rig".to_owned(),
    }
}

fn grave(notes: &mut Vec<Note>, heading: &str, faults: &[Sited]) {
    notes.extend(faults.iter().map(|sited| Note { text: format!("{heading}: {}", detail(sited)), grave: true }));
}

fn plain(notes: &mut Vec<Note>, text: String) {
    notes.push(Note { text, grave: false });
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
        plain(notes, format!("Model: {moved} offset rows named no part, pointed at part 0 as BCU reads them"));
    }

    let mut added = 0;

    while lacking(doc.model(), side) && doc.add_offset().is_some() {
        added += 1;
    }

    if added > 0 {
        plain(notes, format!("Model: added {added} empty offset rows the game reads"));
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
        plain(notes, format!("{heading}: {turned} whole scale channels written as the game's scale"));
    }

    if stuck > 0 {
        plain(notes, format!("{heading}: {stuck} whole scale channels sit beside a scale and only BCU draws them"));
    }

    if foreign > 0 {
        plain(notes, format!("{heading}: {foreign} channels only BCU draws were left as they are"));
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

pub fn convert(vfs: &Vfs, rig: &Rig, aim: &Aim) -> Result<Converted, String> {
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

pub fn install(vfs: &Vfs, mod_name: &str, rig: &Rig, aim: &Aim) -> Result<Landed, String> {
    let converted = convert(vfs, rig, aim)?;

    for (name, body) in &converted.files {
        create(mod_name, name, body).map_err(|err| {
            error!(mod_name, file = %name, "Failed to write a converted BCU file: {}", err);
            format!("{name} could not be written: {err}")
        })?;
    }

    debug!(mod_name, rig = %rig.name, files = converted.files.len(), notes = converted.notes.len(), "Installed a BCU rig onto a unit");

    Ok(Landed { files: converted.files.len(), notes: converted.notes })
}

#[cfg(test)]
mod tests {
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
        let converted = convert(&Vfs::detached(), &rig(), &aim).expect("converted");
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
        let converted = convert(&Vfs::detached(), &rig(), &aim).expect("converted");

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
        let converted = convert(&Vfs::detached(), &broken, &aim).expect("converted");
        let graves: Vec<&str> = converted.notes.iter().filter(|note| note.grave).map(|note| note.text.as_str()).collect();

        assert_eq!(graves.len(), 3, "{graves:?}");
        assert!(graves[0].starts_with("Sheet: The sprite sheet is a WebP image"));
        assert!(graves[1].starts_with("Model: Scale unit is 0"));
        assert!(graves[2].starts_with("Attack: the rig has none"));
    }

    #[test]
    fn a_target_that_is_not_a_unit_is_refused() {
        assert!(convert(&Vfs::detached(), &rig(), &Aim::Zip("dog".to_owned())).is_err());
        assert!(convert(&Vfs::detached(), &rig(), &Aim::Blank).is_err());
    }
}
