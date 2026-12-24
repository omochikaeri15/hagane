use std::io::Cursor;

use codex::chapter::map::{MapLayout, MapLayoutSection};
use image::{ImageFormat, RgbaImage};

pub const LAYOUT_CEILING: u32 = 1000;

const MAPS_PER_CATEGORY: u32 = 500;
const ROWS_PER_MAP: u32 = 100;
const SAVED_STAGES: u32 = 12;
const ITEM_REWARD_STAGES: u32 = 12;
const SCORE_REWARD_STAGES: u32 = 15;
const ITEM_REWARD_SETS: u32 = 400;
const SCORE_REWARD_SETS: u32 = 200;
const HEADER_LINES: usize = 2;
const ART_BY_LAYOUT: [u32; 3] = [22, 27, 30];
const TALLIED: &str = "RE";

pub fn stage_room(prefix: &str, table: &str) -> u32 {
    let saved = match prefix {
        "V" | "M" => 50,
        "DM" => 49,
        "D" => 48,
        "A" | "CA" | "Q" => 30,
        "B" => 15,
        "H" => 8,
        "L" => ROWS_PER_MAP,
        _ => SAVED_STAGES,
    };

    let header = table.lines().next().unwrap_or_default();
    let mut room = saved;

    if cell(header, COMMA, 1).is_some_and(|set| set < ITEM_REWARD_SETS) {
        room = room.min(ITEM_REWARD_STAGES);
    }

    if cell(header, COMMA, 2).is_some_and(|set| set < SCORE_REWARD_SETS) {
        room = room.min(SCORE_REWARD_STAGES);
    }

    room
}

pub fn map_room(prefix: &str) -> Option<u32> {
    matches!(prefix, "N" | "NA" | "ND").then_some(MAPS_PER_CATEGORY)
}

pub fn tallied(prefix: &str) -> bool {
    prefix == TALLIED
}

pub fn tally(table: &str) -> Option<usize> {
    let count = cell(table.lines().nth(1)?, COMMA, 0)?;

    usize::try_from(count).ok()
}

pub fn stage_rows(table: &str) -> usize {
    table
        .lines()
        .skip(HEADER_LINES)
        .take_while(|line| line.split(COMMA).next().and_then(|first| first.trim().parse::<i64>().ok()).is_some_and(|first| first != -1))
        .count()
}

pub fn drawn_by_layout(layout: u32) -> bool {
    ART_BY_LAYOUT.contains(&layout)
}

pub fn next_after(taken: &[u32]) -> u32 {
    taken.iter().max().map_or(0, |last| last + 1)
}

const PLATE_WIDTH: u32 = 256;
const PLATE_HEIGHT: u32 = 64;

const COMMA: char = ',';
const TAB: char = '\t';

pub struct Asset {
    pub name: String,
    pub bytes: Vec<u8>,
}

pub fn blank_map_plate(name: &str) -> Asset {
    Asset { name: name.to_owned(), bytes: blank_png(PLATE_WIDTH, PLATE_HEIGHT) }
}

pub fn blank_stage_plate(name: &str) -> Vec<Asset> {
    vec![blank_map_plate(name), stage_cut(name)]
}

pub fn stage_cut(name: &str) -> Asset {
    Asset { name: cut_name(name), bytes: imgcut(name, PLATE_WIDTH, PLATE_HEIGHT) }
}

pub fn cut_name(png: &str) -> String {
    match png.strip_suffix(".png") {
        Some(stem) => format!("{stem}.imgcut"),
        None => format!("{png}.imgcut"),
    }
}

fn blank_png(width: u32, height: u32) -> Vec<u8> {
    let mut held = Cursor::new(Vec::new());
    let sheet = RgbaImage::new(width, height);

    let _ = sheet.write_to(&mut held, ImageFormat::Png);

    held.into_inner()
}

fn imgcut(sheet: &str, width: u32, height: u32) -> Vec<u8> {
    format!("[imgcut]\n0\n{sheet}\n1\n0,0,{width},{height},\n").into_bytes()
}

pub fn blank_battleground() -> Vec<u8> {
    b"0,0\n3000,1000,30,300,0,10,0,0,0\n2,1,1,8,15,100,0,9,0,100,0,0\n".to_vec()
}

pub fn blank_stage_row() -> String {
    "30,500,1,100,1,0,0,1,-1".to_owned()
}

pub fn blank_map_option(global: u32, crowns: u32) -> String {
    format!("{global},{crowns},0,100,150,200,300,0,0,0,0,0,0,0,0,0,0,1,0,")
}

pub fn blank_map_data(layout: u32, section: usize) -> Vec<u8> {
    format!("{layout},-1,-1,-1,-1,0,0\n{section}\n{}\n", blank_stage_row()).into_bytes()
}

#[derive(Clone, PartialEq, Debug)]
pub struct Section {
    pub head: usize,
    pub points: Vec<usize>,
}

pub fn sections(lines: &[String]) -> Vec<Section> {
    let mut found = Vec::new();
    let mut at = 1;

    while let Some(count) = lines.get(at).and_then(|line| cell(line, COMMA, 0)).filter(|count| *count > 0) {
        let count = usize::try_from(count).unwrap_or_default();
        let points: Vec<usize> = (at + 1..=at + count).filter(|point| *point < lines.len()).collect();

        found.push(Section { head: at, points });
        at += 1 + count;
    }

    found
}

pub fn layout_of(map_data: &str) -> Option<(u32, usize)> {
    let mut lines = map_data.lines();
    let layout = cell(lines.next()?, COMMA, 0)?;
    let section = cell(lines.next()?, COMMA, 0)?;

    Some((layout, usize::try_from(section).ok()?))
}

pub fn with_layout(map_data: &str, layout: u32, section: usize) -> String {
    let placed = with_cell(map_data, COMMA, 0, 0, &layout.to_string());

    with_cell(&placed, COMMA, 1, 0, &section.to_string())
}

pub fn forked_layout(source: &str, section: usize, stages: usize) -> Option<String> {
    let mut lines: Vec<String> = source.lines().map(str::to_owned).collect();
    let held = sections(&lines).into_iter().nth(section)?;

    let kept: Vec<String> = [0, held.head]
        .into_iter()
        .chain(held.points)
        .filter_map(|at| lines.get_mut(at).map(std::mem::take))
        .collect();

    resized_layout(&joined(kept), 0, stages)
}

pub fn resized_layout(layout: &str, section: usize, stages: usize) -> Option<String> {
    if stages == 0 {
        return None;
    }

    let mut lines: Vec<String> = layout.lines().map(str::to_owned).collect();
    let held = sections(&lines).into_iter().nth(section)?;
    let last = *held.points.last()?;

    match held.points.get(stages) {
        Some(&cut) => {
            lines.drain(cut..=last);
        }
        None => {
            let mut placed: Vec<(i64, i64)> = held.points.iter().filter_map(|at| point(lines.get(*at)?)).collect();

            let fresh: Vec<String> = (held.points.len()..stages)
                .map(|_| {
                    let next = onward(&placed);
                    placed.push(next);

                    format!("{}{COMMA}{}{COMMA}", next.0, next.1)
                })
                .collect();

            lines.splice(last + 1..last + 1, fresh);
        }
    }

    let head = lines.get(held.head).map(|line| swapped(line, COMMA, 0, &stages.to_string()))?;

    if let Some(slot) = lines.get_mut(held.head) {
        *slot = head;
    }

    Some(joined(lines))
}

fn point(line: &str) -> Option<(i64, i64)> {
    let mut cells = line.split(COMMA).map(str::trim);

    Some((cells.next()?.parse().ok()?, cells.next()?.parse().ok()?))
}

fn onward(placed: &[(i64, i64)]) -> (i64, i64) {
    match placed {
        [.., before, last] => ((2 * last.0 - before.0).max(0), (2 * last.1 - before.1).max(0)),
        [last] => *last,
        [] => (0, 0),
    }
}

pub fn borrowed_art(images: &str, source: u32, layout: u32) -> String {
    let row = line_of(images, TAB, 0, source).and_then(|at| images.lines().nth(at));

    let Some(row) = row else {
        return format!("{layout}{TAB}{source}");
    };

    let mut cells: Vec<String> = row.split(TAB).map(str::to_owned).collect();
    let art = cells.get(1).and_then(|held| held.trim().parse::<u32>().ok()).unwrap_or(source);

    cells.resize(cells.len().max(2), String::new());

    if let [id, image, ..] = cells.as_mut_slice() {
        *id = layout.to_string();
        *image = art.to_string();
    }

    cells.join(&TAB.to_string())
}

pub fn with_art(images: &str, layout: u32, row: &str) -> String {
    if let Some(at) = line_of(images, TAB, 0, layout) {
        let mut lines: Vec<String> = images.lines().map(str::to_owned).collect();

        if let Some(slot) = lines.get_mut(at) {
            *slot = row.to_owned();
        }

        return joined(lines);
    }

    appended(images, TAB, row)
}

pub fn appended(body: &str, delimiter: char, row: &str) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let at = lines
        .iter()
        .rposition(|line| line.split(delimiter).count() >= 2)
        .map_or(lines.len(), |last| last + 1);

    with_line(body, at, row)
}

pub fn section_len(layout: &str, section: usize) -> Option<usize> {
    MapLayout::parse(layout).sections.get(section).map(MapLayoutSection::stage_count)
}

pub fn crowns_of(options: &str, global: u32) -> u32 {
    line_of(options, COMMA, 0, global)
        .and_then(|at| options.lines().nth(at))
        .and_then(|row| cell(row, COMMA, 1))
        .filter(|crowns| *crowns > 0)
        .unwrap_or(1)
}

pub fn without_art(images: &str, layout: u32) -> String {
    line_of(images, TAB, 0, layout).map_or_else(|| images.to_owned(), |at| without_line(images, at))
}

pub fn renumbered(sibling: &str, map: u32, stage: Option<u32>) -> Option<String> {
    let (stem, extension) = sibling.rsplit_once('.')?;
    let held = runs(stem);

    let mut rebuilt = stem.to_owned();
    let wanted = [Some(map), stage];

    for (at, (start, width)) in held.iter().enumerate().rev() {
        let Some(Some(value)) = wanted.get(at) else { continue };

        rebuilt.replace_range(*start..start + width, &format!("{value:0width$}", width = width));
    }

    held.first().map(|_| format!("{rebuilt}.{extension}"))
}

fn runs(stem: &str) -> Vec<(usize, usize)> {
    let glyphs: Vec<(usize, char)> = stem.char_indices().collect();
    let mut held = Vec::new();
    let mut at = 0;

    while at < glyphs.len() {
        if !glyphs[at].1.is_ascii_digit() {
            at += 1;
            continue;
        }

        let start = glyphs[at].0;
        let first = at;

        while at < glyphs.len() && glyphs[at].1.is_ascii_digit() {
            at += 1;
        }

        held.push((start, at - first));
    }

    held
}

pub fn line_of(body: &str, delimiter: char, at: usize, id: u32) -> Option<usize> {
    body.lines().position(|line| cell(line, delimiter, at) == Some(id))
}

pub fn with_line(body: &str, at: usize, text: &str) -> String {
    let mut lines: Vec<String> = body.lines().map(str::to_owned).collect();

    while lines.len() < at {
        lines.push(String::new());
    }

    lines.insert(at.min(lines.len()), text.to_owned());

    joined(lines)
}

pub fn without_line(body: &str, at: usize) -> String {
    let mut lines: Vec<String> = body.lines().map(str::to_owned).collect();

    if at < lines.len() {
        lines.remove(at);
    }

    joined(lines)
}

pub fn blanked_line(body: &str, at: usize) -> String {
    let mut lines: Vec<String> = body.lines().map(str::to_owned).collect();

    if let Some(held) = lines.get_mut(at) {
        held.clear();
    }

    joined(lines)
}

pub fn blanked_cell(body: &str, delimiter: char, line: usize, cell: usize) -> String {
    with_cell(body, delimiter, line, cell, "")
}

pub fn with_cell(body: &str, delimiter: char, line: usize, cell: usize, text: &str) -> String {
    let mut lines: Vec<String> = body.lines().map(str::to_owned).collect();

    while lines.len() <= line {
        lines.push(String::new());
    }

    if let Some(held) = lines.get_mut(line) {
        *held = swapped(held, delimiter, cell, text);
    }

    joined(lines)
}

fn swapped(line: &str, delimiter: char, cell: usize, text: &str) -> String {
    let mut fields: Vec<&str> = line.split(delimiter).collect();

    fields.resize(fields.len().max(cell + 1), "");

    if let Some(slot) = fields.get_mut(cell) {
        *slot = text;
    }

    fields.join(&delimiter.to_string())
}

pub fn without_cell(body: &str, delimiter: char, line: usize, cell: usize) -> String {
    let mut lines: Vec<String> = body.lines().map(str::to_owned).collect();

    let Some(held) = lines.get_mut(line) else {
        return joined(lines);
    };

    let mut fields: Vec<String> = held.split(delimiter).map(str::to_owned).collect();

    if cell < fields.len() {
        fields.remove(cell);
    }

    *held = fields.join(&delimiter.to_string());

    joined(lines)
}

fn cell(line: &str, delimiter: char, at: usize) -> Option<u32> {
    line.split(delimiter).nth(at)?.trim().parse().ok()
}

fn joined(lines: Vec<String>) -> String {
    let mut body = lines.join("\n");
    body.push('\n');

    body
}

#[cfg(test)]
mod tests {
    use super::*;

    // The name of a new file is lifted from one that already exists, so a category whose
    // stage prefix differs from its map prefix keeps working.
    #[test]
    fn a_sibling_names_the_new_file() {
        assert_eq!(renumbered("stageRN000_00.csv", 4, Some(7)).as_deref(), Some("stageRN004_07.csv"));
        assert_eq!(renumbered("stageRN048_12.csv", 100, Some(3)).as_deref(), Some("stageRN100_03.csv"));
        assert_eq!(renumbered("MapStageDataN_000.csv", 12, None).as_deref(), Some("MapStageDataN_012.csv"));
    }

    #[test]
    fn a_name_with_no_stage_field_is_left_short() {
        assert_eq!(renumbered("mapname000_v_en.png", 9, Some(4)).as_deref(), Some("mapname009_v_en.png"));
        assert_eq!(renumbered("Map_option.csv", 3, None), None, "a name with no number cannot be renumbered");
    }

    #[test]
    fn a_localized_plate_keeps_its_suffix() {
        assert_eq!(
            renumbered("mapsn000_00_v_en.png", 3, Some(11)).as_deref(),
            Some("mapsn003_11_v_en.png"),
        );
        assert_eq!(renumbered("mapname000_v_en.png", 9, None).as_deref(), Some("mapname009_v_en.png"));
    }

    #[test]
    fn a_cut_answers_to_its_own_sheet() {
        assert_eq!(cut_name("mapsn003_11_v_en.png"), "mapsn003_11_v_en.imgcut");

        let held = String::from_utf8(imgcut("a.png", 8, 4)).expect("the cut is text");

        assert!(held.starts_with("[imgcut]\n0\na.png\n1\n"), "{held}");
        assert!(held.contains("0,0,8,4,"), "{held}");
    }

    // The battle draws a stage plate's first cut unchecked, so a stage plate needs its cut file.
    // A map plate is drawn as a whole sheet and the game never asks for one.
    #[test]
    fn only_a_stage_plate_carries_a_cut() {
        let stage = blank_stage_plate("mapsn000_00_v_en.png");
        let names: Vec<&str> = stage.iter().map(|held| held.name.as_str()).collect();

        assert_eq!(names, ["mapsn000_00_v_en.png", "mapsn000_00_v_en.imgcut"]);
        assert_eq!(blank_map_plate("mapname000_v_en.png").name, "mapname000_v_en.png");

        let decoded = image::load_from_memory(&stage[0].bytes).expect("the placeholder should decode");

        assert_eq!(decoded.width(), PLATE_WIDTH);
        assert_eq!(decoded.height(), PLATE_HEIGHT);
    }

    // The engine faults on a malformed file as readily as on a missing one, so every blank
    // this module writes is read back through codex's own parser.
    #[test]
    fn a_blank_battleground_loads_with_one_spawn() {
        use codex::chapter::stage::Battleground;

        use codex::chapter::stage::BossType;

        let held = Battleground::parse(blank_battleground(), None).expect("the blank should parse");

        assert_eq!(held.entries.len(), 1, "a new stage is born with one enemy, not none");
        assert!(held.width > 0, "and a battlefield with a width");

        // The file stores half frames, so these are the frames the editor shows
        let doge = &held.entries[0];

        assert_eq!(doge.enemy_id, 0);
        assert_eq!((doge.start_frame, doge.respawn_min, doge.respawn_max), (2, 16, 30));
        assert_eq!((doge.base_hp_perc, doge.layer_min, doge.layer_max), (100, 0, 9));
        assert_eq!((doge.magnification, doge.atk_magnification), (100, 100));
        assert_eq!(doge.boss_type, BossType::None);
    }

    #[test]
    fn a_blank_map_table_loads_with_one_stage() {
        use codex::chapter::stage::MapStageData;

        let made = blank_map_data(56, 0);
        let held = MapStageData::parse(&made, None).expect("the blank should parse");

        assert_eq!(held.entries.len(), 1, "a table with no stage rows is an EmptyFile to codex");

        // The header names the layout the stage count comes from, never the map itself
        let body = String::from_utf8(made).expect("the table is text");

        assert_eq!(layout_of(&body), Some((56, 0)));
    }

    #[test]
    fn a_blank_option_row_fills_every_published_column() {
        let held = blank_map_option(3000, 4);
        let cells: Vec<&str> = held.split(',').collect();

        assert_eq!(cells.first().copied(), Some("3000"));
        assert_eq!(cells.get(1).copied(), Some("4"), "zero crowns leaves the map with no crown to play on");
        assert_eq!(cells.len(), 20, "Map_option's header names twenty columns");
    }

    const LAYOUT: &str = "76,93,85,1,\t//color\n2,\t//A\n10,20,\t//1\n30,40,\t//2\n3,\t//B\n100,100,\n200,150,\n300,200,\n//x,y\n";

    #[test]
    fn a_section_reads_its_count_of_points_and_stops_at_the_note() {
        let lines: Vec<String> = LAYOUT.lines().map(str::to_owned).collect();
        let found = sections(&lines);

        assert_eq!(found.len(), 2);
        assert_eq!(found[0].points, [2, 3]);
        assert_eq!(found[1].head, 4);
        assert_eq!(found[1].points, [5, 6, 7]);
        assert_eq!((section_len(LAYOUT, 0), section_len(LAYOUT, 1), section_len(LAYOUT, 2)), (Some(2), Some(3), None));
    }

    // A shared section is never edited in place, so a map that gains a stage takes its own
    // copy of the path, one point longer, carrying on in the direction the path was heading.
    #[test]
    fn a_fork_keeps_the_path_and_grows_it_onward() {
        let forked = forked_layout(LAYOUT, 1, 4).expect("section B exists");
        let lines: Vec<String> = forked.lines().map(str::to_owned).collect();
        let found = sections(&lines);

        assert_eq!(found.len(), 1, "the fork holds the one section its map uses");
        assert_eq!(lines[0], "76,93,85,1,\t//color", "and keeps the ground color");
        assert_eq!(lines[1], "4,\t//B", "the count says how many points follow");
        assert_eq!(&lines[2..], ["100,100,", "200,150,", "300,200,", "400,250,"]);

        let shrunk = resized_layout(&forked, 0, 3).expect("the fork has a section");

        assert_eq!(shrunk, "76,93,85,1,\t//color\n3,\t//B\n100,100,\n200,150,\n300,200,\n");
        assert_eq!(resized_layout(&forked, 0, 0), None, "a section with no points stops the game at boot");
    }

    #[test]
    fn a_new_layout_borrows_its_source_art() {
        let images = "MapID\t画像番号\t1:MapPNG\n45\t-1\t0\t1738\t793\n46\t-1\t0\n47\t45\t0\t1738\t793";

        assert_eq!(borrowed_art(images, 45, 56), "56\t45\t0\t1738\t793");
        assert_eq!(borrowed_art(images, 47, 57), "57\t45\t0\t1738\t793", "a borrowed image is followed to its owner");
        assert_eq!(borrowed_art(images, 9, 58), "58\t9", "a layout with no row keeps its own art");

        let gapped = format!("{images}\n\n");
        let placed = with_art(&gapped, 56, "56\t45");

        assert_eq!(placed.lines().nth(4), Some("56\t45"), "a blank line ends the game's read, so the row goes above it");
        assert_eq!(without_art(&placed, 56), format!("{images}\n\n"));
    }

    #[test]
    fn a_map_header_points_at_its_layout() {
        let body = "14,-1,-1,-1,-1,    //map\n1,\t\t//pattern\n60,1140,31,0,3,1,0,1,-1,\n";

        assert_eq!(layout_of(body), Some((14, 1)));
        assert_eq!(with_layout(body, 56, 0), "56,-1,-1,-1,-1,    //map\n0,\t\t//pattern\n60,1140,31,0,3,1,0,1,-1,\n");
    }

    #[test]
    fn a_row_lands_without_disturbing_its_neighbors() {
        let body = "a\nb\nc\n";

        assert_eq!(with_line(body, 1, "x"), "a\nx\nb\nc\n");
        assert_eq!(without_line(body, 1), "a\nc\n");
        assert_eq!(with_line(body, 5, "x"), "a\nb\nc\n\n\nx\n", "a gap is padded, never skipped");
    }

    // A stage name is a cell of its map's line, so it widens that line rather than adding one.
    // Closing a line up would move every row below it into the seat above, which reads as the
    // map keeping its name while its contents shift.
    #[test]
    fn emptying_a_row_leaves_every_later_row_where_it_was() {
        let body = "map0\nmap1\nmap2\n";

        assert_eq!(blanked_line(body, 1), "map0\n\nmap2\n");
        assert_eq!(without_line(body, 1), "map0\nmap2\n", "the compacting form still exists for id keyed tables");
        assert_eq!(blanked_cell("a|b|c\n", '|', 0, 1), "a||c\n");
    }

    #[test]
    fn a_cell_widens_its_own_line_only() {
        let body = "one|two\nthree\n";

        assert_eq!(with_cell(body, '|', 0, 2, "new"), "one|two|new\nthree\n");
        assert_eq!(with_cell(body, '|', 1, 2, "new"), "one|two\nthree||new\n");
        assert_eq!(without_cell(body, '|', 0, 0), "two\nthree\n");
    }

    #[test]
    fn a_row_is_found_by_the_id_it_carries() {
        let body = "stageID,x\n0,a\n7,b\n";

        assert_eq!(line_of(body, ',', 0, 7), Some(2));
        assert_eq!(line_of(body, ',', 0, 9), None);
    }

    #[test]
    fn a_map_counts_its_room_and_rows_the_way_the_game_does() {
        let story = "14,-1,-1,-1,-1,    //map\n1,\t//pattern\n60,1140,31,0,3,1,0,1,-1,\t//1\n60,1140,3,0,3,1,0,1,-1,\n\n//notes\n";
        let scored = "16,-1,7,-1,-1,\n0,\n20,600,3,99,31,20,1133,1,-1,\n";

        assert_eq!(stage_rows(story), 2, "the rows stop at the blank line before the notes");
        assert_eq!(stage_room("N", story), 12);
        assert_eq!(stage_room("A", story), 30);
        assert_eq!(stage_room("A", scored), 15, "a score reward set holds fifteen stages");
        assert_eq!(tally("4,-1,-1\n3,\n"), Some(3));
        assert_eq!(next_after(&[0, 1, 3]), 4, "stages are counted by position, so a new one never fills a gap");
        assert_eq!(next_after(&[]), 0);
    }
}
