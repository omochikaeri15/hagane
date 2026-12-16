use codex::bcu::manifest::{Background, Castle, Music};
use codex::graphics::tools::crash;

use super::{grave, plain, Converted, Note, Slot};

pub(super) const TABLE: &str = "bg.csv";
const SHEET_EXT: &str = "png";
const HEADER_LINES: usize = 1;
const DELIMITER: char = ',';

const CUT_LIST: i32 = 1;
const OWN_IMAGE: i32 = -1;
const NO_EFFECT: i32 = -1;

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

    if held.effect != NO_EFFECT {
        plain(&mut notes, "Effect: the game ties effects to its own backgrounds, left out".to_owned());
    }

    Converted { files, notes }
}

pub(super) fn castle(slot: &Slot, image: &[u8], held: Option<&Castle>) -> Converted {
    let mut notes = Vec::new();

    grave(&mut notes, "Image", &crash::image_faults(image));

    if held.is_some() {
        plain(&mut notes, "Boss spawn: the game keeps its own point for this castle".to_owned());
    }

    Converted { files: vec![(format!("{}.{SHEET_EXT}", slot.stem), image.to_vec())], notes }
}

pub(super) fn music(slot: &Slot, track: &[u8], held: Option<&Music>) -> Converted {
    let mut notes = Vec::new();

    if !track.starts_with(OGG_MAGIC) {
        notes.push(Note { text: "Track: not an Ogg file, the game cannot play it".to_owned(), grave: true });
    }

    if held.is_some_and(|held| held.loop_point > 0) {
        plain(&mut notes, "Loop point: only BCU has one, the track plays from its start".to_owned());
    }

    Converted { files: vec![(slot.file.clone(), track.to_vec())], notes }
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

        let noise = music(&Slot { stem: "snd005".to_owned(), file: "snd005.ogg".to_owned(), id: 5 }, b"RIFF", None);

        assert!(noise.notes[0].grave);
    }
}
