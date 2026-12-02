use serde::{Deserialize, Serialize};

use crate::common::columns::{self, Column};
use crate::common::stream::Reader;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapLayoutGround {
    pub red: i32,
    pub green: i32,
    pub blue: i32,
    pub dotted: i32,
    pub unknown_4: Option<i32>,
    pub rest: Vec<Option<i32>>,
}

impl MapLayoutGround {
    pub const COLUMNS: &'static [Column<Self>] = columns::columns! {
        red    : 0;
        green  : 1;
        blue   : 2;
        dotted : 3;
    };
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapLayoutPoint {
    pub x: i32,
    pub y: i32,
    pub rest: Vec<Option<i32>>,
}

impl MapLayoutPoint {
    pub const COLUMNS: &'static [Column<Self>] = columns::columns! {
        x : 0;
        y : 1;
    };
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapLayoutSection {
    pub count: i32,
    pub dotted: Option<i32>,
    pub unknown_2: Option<i32>,
    pub rest: Vec<Option<i32>>,
    pub points: Vec<MapLayoutPoint>,
}

impl MapLayoutSection {
    pub const COLUMNS: &'static [Column<Self>] = columns::columns! {
        count : 0;
    };

    pub fn stage_count(&self) -> usize {
        usize::try_from(self.count).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapLayout {
    pub ground: MapLayoutGround,
    pub sections: Vec<MapLayoutSection>,
}

impl MapLayout {
    pub fn parse(bytes: impl AsRef<[u8]>) -> Self {
        parse_inner(bytes.as_ref())
    }

    pub fn stage_count(&self, section: i32) -> Option<usize> {
        let at = usize::try_from(section).ok()?;

        self.sections.get(at).map(MapLayoutSection::stage_count)
    }
}

fn parse_inner(bytes: &[u8]) -> MapLayout {
    let content = String::from_utf8_lossy(bytes);
    let mut reader = Reader::new(&content);
    let mut layout = MapLayout::default();

    reader.row();
    columns::apply(&reader.scalars(), MapLayoutGround::COLUMNS, &mut layout.ground);
    layout.ground.unknown_4 = reader.exact(4);
    layout.ground.rest = rest(&reader, 5);

    while reader.row() && !reader.cells().is_empty() && reader.value(0) != 0 {
        let mut section = MapLayoutSection::default();

        columns::apply(&reader.scalars(), MapLayoutSection::COLUMNS, &mut section);
        section.dotted = reader.exact(1);
        section.unknown_2 = reader.exact(2);
        section.rest = rest(&reader, 3);

        for _ in 0..section.stage_count() {
            if !reader.row() {
                break;
            }

            let mut point = MapLayoutPoint::default();
            let past = columns::apply(&reader.scalars(), MapLayoutPoint::COLUMNS, &mut point);

            point.rest = rest(&reader, past);
            section.points.push(point);
        }

        layout.sections.push(section);
    }

    layout
}

fn rest(reader: &Reader<'_>, from: usize) -> Vec<Option<i32>> {
    reader.cells().iter().skip(from).map(|cell| cell.trim().parse::<i32>().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: &str = "76,93,85,1,\t//color\n2,0,\t//A\n10,20,\t//1\n30,40,\t//2\n3,\t//B\n100,100,\n200,150,\n300,200,\n//x,y\n";

    #[test]
    fn every_column_reaches_its_own_field() {
        columns::assert_one_field_per_column(MapLayoutGround::COLUMNS);
        columns::assert_one_field_per_column(MapLayoutPoint::COLUMNS);
        columns::assert_one_field_per_column(MapLayoutSection::COLUMNS);
    }

    #[test]
    fn a_section_counts_the_stages_its_head_declares() {
        let layout = MapLayout::parse(LAYOUT);

        assert_eq!((layout.ground.red, layout.ground.green, layout.ground.blue, layout.ground.dotted), (76, 93, 85, 1));
        assert_eq!(layout.ground.unknown_4, None, "a note in the fifth cell is not a number the engine takes");
        assert_eq!(layout.sections.len(), 2, "the notes after the last section end the read");
        assert_eq!((layout.sections[0].dotted, layout.sections[1].dotted), (Some(0), None));
        assert_eq!(layout.sections[1].points[2], MapLayoutPoint { x: 300, y: 200, rest: Vec::new() });
        assert_eq!(layout.sections[0].points[0].rest, [None], "a note after a point is kept in its place");
        assert_eq!((layout.stage_count(0), layout.stage_count(1)), (Some(2), Some(3)));
    }

    // Asking for a section the file never had is what throws the game out at boot
    #[test]
    fn a_missing_section_has_no_count() {
        let layout = MapLayout::parse(LAYOUT);

        assert_eq!(layout.stage_count(2), None);
        assert_eq!(layout.stage_count(-1), None);
        assert_eq!(MapLayout::parse("").stage_count(0), None);
    }

    // The engine reads as many points as the head says even past the end of the file, so the count
    // is the head's, not the rows that happen to be there
    #[test]
    fn a_short_section_still_counts_what_its_head_says() {
        let layout = MapLayout::parse("1,2,3,0\n5\n0,0\n4,4\n");

        assert_eq!(layout.sections[0].points.len(), 2);
        assert_eq!(layout.stage_count(0), Some(5));
    }

    #[test]
    fn a_blank_line_or_a_zero_ends_the_sections() {
        assert_eq!(MapLayout::parse("1,2,3,0\n1\n0,0\n\n1\n0,0\n").sections.len(), 1);
        assert_eq!(MapLayout::parse("1,2,3,0\n1\n0,0\n0\n1\n0,0\n").sections.len(), 1);
        assert_eq!(MapLayout::parse("1,2,3,0\n-2\n1\n0,0\n").stage_count(0), Some(0), "a negative count is a section with nothing on it");
    }
}
