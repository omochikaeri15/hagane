use codex::bcu::manifest::{Background, BUILT_IN_EFFECTS};
use codex::graphics::backdrop::{effects_name, EffectsFile};
use codex::graphics::tools::crash;

use super::{grave, plain, Converted, Note, Slot};

pub(super) const TABLE: &str = "bg.csv";
const SHEET_EXT: &str = "png";
const HEADER_LINES: usize = 1;
const DELIMITER: char = ',';

const CUT_LIST: i32 = 1;
const OWN_IMAGE: i32 = -1;

pub(super) const EFFECT_PREFIX: &str = "bg";
const CLEARED: &[u8] = br#"{"data":[]}"#;

const SWATCHES: usize = 4;
const CHANNELS: usize = 3;
const LAYERS: usize = 2;

const OGG_MAGIC: &[u8; 4] = b"OggS";

fn row(id: u32, held: &Background) -> Option<Vec<String>> {
    let shaped = |rows: &[Vec<i32>], count: usize| rows.len() == count && rows.iter().all(|row| row.len() == CHANNELS);

    if !shaped(&held.cs, SWATCHES) {
        return None;
    }

    let mut cells = vec![id.to_string()];

    cells.extend(held.cs.iter().flatten().map(i32::to_string));
    cells.push(CUT_LIST.to_string());
    cells.push(i32::from(held.top).to_string());

    let Some(layers) = held.overlay.as_deref().filter(|layers| shaped(layers, LAYERS)) else {
        return Some(cells);
    };

    let single = layers[0] == layers[1];

    cells.push(OWN_IMAGE.to_string());

    for layer in layers.iter().take(if single { 1 } else { LAYERS }) {
        cells.extend(layer.iter().map(i32::to_string));
        cells.push(held.overlay_alpha.to_string());
    }

    Some(cells)
}

fn rewritten(table: &[u8], id: u32, cells: &[String]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(table).ok()?;
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();

    let at = lines.iter().enumerate().skip(HEADER_LINES).find_map(|(at, line)| {
        let lead = line.split(DELIMITER).next()?.trim();

        (lead.parse::<u32>().ok() == Some(id)).then_some(at)
    })?;

    let held = lines[at];
    let ending = &held[held.trim_end_matches(['\r', '\n']).len()..];
    let rebuilt = format!("{}{ending}", cells.join(&DELIMITER.to_string()));

    lines[at] = &rebuilt;

    Some(lines.concat().into_bytes())
}

pub(super) fn background(table: Option<&[u8]>, slot: &Slot, image: &[u8], held: Option<&Background>) -> Converted {
    let mut notes = Vec::new();
    let mut files = vec![(format!("{}.{SHEET_EXT}", slot.stem), image.to_vec())];

    grave(&mut notes, "Image", &crash::image_faults(image));

    let Some(held) = held else {
        plain(&mut notes, "Colors: the pack lists none for it, the game's row stays".to_owned());
        return Converted { files, notes };
    };

    match (row(slot.id, held), table) {
        (Some(cells), Some(table)) => match rewritten(table, slot.id, &cells) {
            Some(body) => files.push((TABLE.to_owned(), body)),
            None => plain(&mut notes, format!("Colors: {TABLE} has no row {}, left out", slot.id)),
        },
        (None, _) => plain(&mut notes, "Colors: the pack's are not four colors, the game's row stays".to_owned()),
        (_, None) => plain(&mut notes, format!("Colors: the game has no {TABLE}, left out")),
    }

    Converted { files, notes }
}

pub(super) fn castle(slot: &Slot, image: &[u8]) -> Converted {
    let mut notes = Vec::new();

    grave(&mut notes, "Image", &crash::image_faults(image));

    Converted { files: vec![(format!("{}.{SHEET_EXT}", slot.stem), image.to_vec())], notes }
}

pub(super) fn music(slot: &Slot, track: &[u8]) -> Converted {
    let mut notes = Vec::new();

    if !track.starts_with(OGG_MAGIC) {
        notes.push(Note { text: "Track: not an Ogg file, the game cannot play it".to_owned(), grave: true });
    }

    Converted { files: vec![(slot.file.clone(), track.to_vec())], notes }
}

pub(super) fn effect_id(name: &str) -> Option<u32> {
    let digits = name.strip_prefix(EFFECT_PREFIX)?.strip_suffix(".json")?;
    let id = digits.parse::<u32>().ok()?;

    (effects_name(id) == name).then_some(id)
}

pub(super) fn wanted(effect: i32, renumbered: bool, listed: &[u32]) -> Option<u32> {
    let id = effect.checked_sub(BUILT_IN_EFFECTS).and_then(|at| usize::try_from(at).ok())?;

    match renumbered {
        true => listed.get(id).copied(),
        false => u32::try_from(effect).ok(),
    }
}

pub(super) fn effect(slot: u32, want: Option<u32>, known: &[u32], read: impl Fn(&str) -> Option<Vec<u8>>) -> (Vec<(String, Vec<u8>)>, Vec<Note>) {
    let own = effects_name(slot);
    let mut notes = Vec::new();

    let want = want.filter(|id| {
        let found = read(&effects_name(*id)).is_some();

        if !found {
            plain(&mut notes, format!("Effect: the game has no {}, left out", effects_name(*id)));
        }

        found
    });

    if want == Some(slot) {
        return (Vec::new(), notes);
    }

    let held = read(&own);

    let body = match (want, held.as_deref()) {
        (Some(id), _) => format!(r#"{{"id":{id}}}"#).into_bytes(),
        (None, Some(_)) => CLEARED.to_vec(),
        (None, None) => return (Vec::new(), notes),
    };

    let mut files = Vec::new();

    if let Some(held) = held {
        for id in known.iter().filter(|id| **id != slot) {
            let name = effects_name(*id);
            let leans = read(&name).and_then(|bytes| EffectsFile::parse(bytes).ok()).is_some_and(|parsed| parsed == EffectsFile::Redirect(slot as i32));

            if leans {
                plain(&mut notes, format!("Effect: {name} borrowed this slot's effect and keeps its own copy"));
                files.push((name, held.clone()));
            }
        }
    }

    files.push((own, body));

    (files, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    const TABLE_BODY: &str = "id,sky\n0,1,1,1,2,2,2,3,3,3,4,4,4,0,0\r\n7,9,9,9,9,9,9,9,9,9,9,9,9,3,0,5\r\n8,1,1,1,2,2,2,3,3,3,4,4,4,0,0\n";

    fn slot(id: u32) -> Slot {
        Slot { stem: format!("bg{id:03}"), file: format!("bg{id:03}.png"), id }
    }

    fn pack(overlay: Option<Vec<Vec<i32>>>) -> Background {
        Background {
            cs: vec![vec![10, 11, 12], vec![20, 21, 22], vec![30, 31, 32], vec![40, 41, 42]],
            overlay,
            overlay_alpha: 51,
            top: false,
            ..Background::default()
        }
    }

    // A pack's background is always cut by the second cut list and draws its own image,
    // so the row drops whatever image the game's row borrowed.
    #[test]
    fn a_background_rewrites_only_its_own_row() {
        let converted = background(Some(TABLE_BODY.as_bytes()), &slot(7), PNG, Some(&pack(None)));
        let names: Vec<&str> = converted.files.iter().map(|(name, _)| name.as_str()).collect();

        assert_eq!(names, ["bg007.png", "bg.csv"]);
        assert_eq!(
            String::from_utf8_lossy(&converted.files[1].1),
            "id,sky\n0,1,1,1,2,2,2,3,3,3,4,4,4,0,0\r\n7,10,11,12,20,21,22,30,31,32,40,41,42,1,0\r\n8,1,1,1,2,2,2,3,3,3,4,4,4,0,0\n"
        );
        assert!(converted.notes.is_empty());
    }

    #[test]
    fn an_overlay_is_written_once_when_both_layers_match() {
        let same = row(7, &pack(Some(vec![vec![1, 2, 3], vec![1, 2, 3]]))).expect("a row");
        let split = row(7, &pack(Some(vec![vec![1, 2, 3], vec![4, 5, 6]]))).expect("a row");

        assert_eq!(same[15..], ["-1", "1", "2", "3", "51"]);
        assert_eq!(split[15..], ["-1", "1", "2", "3", "51", "4", "5", "6", "51"]);
    }

    #[test]
    fn what_cannot_be_written_is_said() {
        let rowless = background(Some(TABLE_BODY.as_bytes()), &slot(99), PNG, Some(&pack(None)));

        assert_eq!(rowless.files.len(), 1);
        assert!(rowless.notes[0].text.contains("no row 99"));

        let bare = background(None, &slot(7), PNG, None);

        assert!(bare.notes[0].text.contains("lists none"));

        let noise = music(&Slot { stem: "snd005".to_owned(), file: "snd005.ogg".to_owned(), id: 5 }, b"RIFF");

        assert!(noise.notes[0].grave);
    }

    fn files<'a>(read: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<Vec<u8>> + 'a {
        move |name| read.iter().find(|(held, _)| *held == name).map(|(_, body)| body.as_bytes().to_vec())
    }

    #[test]
    fn an_effect_number_is_read_as_the_pack_saved_it() {
        let listed = [102, 103, 110];

        assert_eq!(wanted(-1, false, &listed), None);
        assert_eq!(wanted(4, false, &listed), None);
        assert_eq!(wanted(164, false, &listed), Some(164));
        assert_eq!(wanted(11, true, &listed), Some(103));
        assert_eq!(wanted(20, true, &listed), None);
        assert_eq!(effect_id("bg007.json"), Some(7));
        assert_eq!(effect_id("bg1032.json"), Some(1032));
        assert_eq!(effect_id("bg7.json"), None);
        assert_eq!(effect_id("bg.csv"), None);
    }

    // The game looks a background's effect up by the background's own number and follows a
    // redirect, so the slot points at the pack's effect, and a background that leaned on the
    // slot's old effect is handed a copy before the slot changes under it.
    #[test]
    fn a_slot_takes_the_packs_effect_and_nobody_loses_theirs() {
        let held = [
            ("bg007.json", r#"{"data":[{"count":{"value":1}}]}"#),
            ("bg164.json", r#"{"data":[]}"#),
            ("bg206.json", r#"{"id":7}"#),
            ("bg207.json", r#"{"id":173}"#),
        ];
        let known = [7, 164, 206, 207];
        let (written, notes) = effect(7, Some(164), &known, files(&held));
        let shown: Vec<(&str, String)> = written.iter().map(|(name, body)| (name.as_str(), String::from_utf8_lossy(body).into_owned())).collect();

        assert_eq!(shown, [("bg206.json", held[0].1.to_owned()), ("bg007.json", r#"{"id":164}"#.to_owned())]);
        assert!(notes[0].text.contains("bg206.json"));

        let (cleared, _) = effect(7, None, &known, files(&held));

        assert_eq!(cleared.last().map(|(name, body)| (name.as_str(), body.as_slice())), Some(("bg007.json", CLEARED)));
        assert!(effect(9, None, &known, files(&held)).0.is_empty());
        assert!(effect(7, Some(7), &known, files(&held)).0.is_empty());

        let (missing, notes) = effect(9, Some(500), &known, files(&held));

        assert!(missing.is_empty());
        assert!(notes[0].text.contains("bg500.json"));
    }
}
