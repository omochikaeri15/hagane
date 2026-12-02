use crate::chapter::Category;
use crate::common::stream::Reader;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageCount {
    Chapter,
    Pool,
    Tally,
    Layout,
    Unread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapCount {
    Named,
    Open,
}

impl Category {
    pub fn stage_count(&self) -> StageCount {
        match self {
            Self::EmpireOfCats | Self::IntoTheFuture | Self::CatsOfTheCosmos | Self::ZombieOutbreaks => StageCount::Chapter,
            Self::Labyrinth => StageCount::Pool,
            Self::ExtraStages => StageCount::Tally,
            Self::Unknown(_) => StageCount::Unread,
            _ => StageCount::Layout,
        }
    }

    pub fn map_count(&self) -> MapCount {
        match self {
            Self::StoriesOfLegend | Self::UncannyLegends | Self::ZeroLegends => MapCount::Named,
            _ => MapCount::Open,
        }
    }

    pub fn stage_table(&self, map: u32) -> String {
        format!("MapStageData{}_{map:03}.csv", self.map_prefix())
    }

    pub fn map_names(&self) -> String {
        format!("StageName_R{}.csv", self.map_prefix())
    }
}

pub fn named_maps(bytes: impl AsRef<[u8]>) -> usize {
    named_maps_inner(bytes.as_ref())
}

fn named_maps_inner(bytes: &[u8]) -> usize {
    let content = String::from_utf8_lossy(bytes);
    let mut reader = Reader::new(&content);
    let mut count = 0;

    while reader.row() && !reader.cells().is_empty() {
        count += 1;
    }

    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_category_names_the_files_its_lists_come_from() {
        assert_eq!(Category::UncannyLegends.stage_table(7), "MapStageDataNA_007.csv");
        assert_eq!(Category::ExtraStages.stage_table(5), "MapStageDataRE_005.csv");
        assert_eq!(Category::ZeroLegends.map_names(), "StageName_RND.csv");
        assert_eq!(Category::EventStages.map_count(), MapCount::Open, "event maps open on the server's schedule");
        assert_eq!(Category::Labyrinth.stage_count(), StageCount::Pool, "the labyrinth draws from every stage it has");
    }

    #[test]
    fn the_map_list_stops_at_the_first_empty_line() {
        assert_eq!(named_maps("a,b\nc,d\r\ne\n\nf\n"), 3);
        assert_eq!(named_maps("a\nb"), 2);
        assert_eq!(named_maps(""), 0);
    }
}
