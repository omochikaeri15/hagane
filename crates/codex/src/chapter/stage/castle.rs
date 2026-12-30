use crate::chapter::Category;
use crate::common::scrub;
use crate::common::stream::Reader;

pub const TABLE: &str = "enemyCastleDataLegend.csv";
pub const LEAD: &str = "rc";

const END: i32 = -999;
const PLAIN_WIDTH: usize = 2;
const VARIANT_CELL: usize = 3;

pub fn sheet_name(id: u32) -> String {
    format!("{LEAD}{id:03}.png")
}

pub fn cuts_name(variant: i32) -> String {
    format!("castle_{LEAD}{variant:02}.imgcut")
}

pub fn variant(table: impl AsRef<[u8]>, place: u32) -> i32 {
    variant_inner(table.as_ref(), place)
}

fn variant_inner(table: &[u8], place: u32) -> i32 {
    let text = scrub(table);
    let mut reader = Reader::new(&text);
    let mut at = 0;

    while reader.row() && reader.value(0) != END {
        if at == place {
            return if reader.cells().len() > PLAIN_WIDTH { reader.value(VARIANT_CELL) } else { 0 };
        }

        at += 1;
    }

    0
}

impl Category {
    pub fn lists_castle(&self) -> bool {
        !matches!(self, Self::EmpireOfCats | Self::IntoTheFuture | Self::CatsOfTheCosmos | Self::ZombieOutbreaks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The game names the cut list from the table row at the stage's place, and a row past the end or the -999 line is variant 0.
    #[test]
    fn the_cut_list_follows_the_row_at_the_stage_place() {
        let table = "0,0,100,0\n0,0,100,2\n5,5\n-999\n0,0,100,7\n";

        assert_eq!(variant(table, 1), 2);
        assert_eq!(variant(table, 2), 0, "a two cell row has no variant");
        assert_eq!(variant(table, 4), 0, "nothing is read past the end line");
        assert_eq!((sheet_name(5), cuts_name(2)), ("rc005.png".to_owned(), "castle_rc02.imgcut".to_owned()));
    }

    // A main saga stage and its outbreak draw the saga's own castle by where the stage sits, so their file names none.
    #[test]
    fn only_stages_outside_the_sagas_name_their_castle() {
        assert!(Category::StoriesOfLegend.lists_castle());
        assert!(Category::Unknown("XX".to_owned()).lists_castle());
        assert!(!Category::IntoTheFuture.lists_castle());
        assert!(!Category::ZombieOutbreaks.lists_castle());
    }
}
