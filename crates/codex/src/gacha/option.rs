use std::fmt;

use serde::{Deserialize, Serialize};

use crate::common::columns::{self, Column};
use crate::common::file;

const SEPARATOR: char = '\t';
const RARE_TICKET: i32 = 21;
const PLATINUM_TICKET: i32 = 29;
const LEGEND_TICKET: i32 = 145;
const UNSET: i32 = -1;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GatyaOptionError {
    EmptyFile,
}

impl fmt::Display for GatyaOptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyFile => write!(f, "The provided file bytes contained no gacha option rows."),
        }
    }
}

impl std::error::Error for GatyaOptionError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatyaOption {
    pub set_id: i32,
    pub banner_on: i32,
    pub ticket_item: i32,
    pub anime_id: i32,
    pub button_cut_id: i32,
    pub series_id: i32,
    pub menu_cut_id: i32,
    pub chara_id: i32,
    pub wait_on: i32,
    pub image_id: i32,
    pub rest: Vec<Option<i32>>,
}

impl Default for GatyaOption {
    fn default() -> Self {
        Self {
            set_id: -1,
            banner_on: -1,
            ticket_item: -1,
            anime_id: -1,
            button_cut_id: -1,
            series_id: -1,
            menu_cut_id: -1,
            chara_id: -1,
            wait_on: -1,
            image_id: -1,
            rest: Vec::new(),
        }
    }
}

impl GatyaOption {
    pub const COLUMNS: &'static [Column<Self>] = columns::columns! {
        absent -1;
        set_id        : 0;
        banner_on     : 1;
        ticket_item   : 2;
        anime_id      : 3;
        button_cut_id : 4;
        series_id     : 5;
        menu_cut_id   : 6;
        chara_id      : 7;
        wait_on       : 8;
        image_id      : 9;
    };

    pub fn parse<B: AsRef<[u8]>>(bytes: B) -> Result<Vec<Self>, GatyaOptionError> {
        parse_inner(bytes.as_ref())
    }

    pub fn is_platinum(&self) -> bool {
        self.ticket_item == PLATINUM_TICKET
    }

    pub fn is_legend(&self) -> bool {
        self.ticket_item == LEGEND_TICKET
    }

    pub fn takes_rare_ticket(&self) -> bool {
        self.ticket_item == RARE_TICKET
    }

    pub fn art(&self) -> i32 {
        if self.image_id == UNSET { self.set_id } else { self.image_id }
    }

    fn from_line(line: &str) -> Self {
        let parts: Vec<&str> = line.split(SEPARATOR).map(str::trim).collect();
        let mut row = Self::default();
        let width = columns::apply(&parts, Self::COLUMNS, &mut row);

        row.rest = parts.iter().skip(width).map(|part| part.parse::<i32>().ok()).collect();
        row
    }
}

fn parse_inner(bytes: &[u8]) -> Result<Vec<GatyaOption>, GatyaOptionError> {
    let text = file::scrub(bytes);

    let rows: Vec<GatyaOption> = text
        .lines()
        .map(|line| file::uncommented(line).trim_end())
        .filter(|line| line.split(SEPARATOR).next().is_some_and(|first| first.trim().parse::<i32>().is_ok()))
        .map(GatyaOption::from_line)
        .collect();

    if rows.is_empty() {
        return Err(GatyaOptionError::EmptyFile);
    }

    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "GatyaSetID\tBannerON_OFF\tItemID_Ticket\tanimeID\tbtnCutID\tseriesID\tmenuCutID\tCharaID\twaitmaanimON_OFF\timgID";

    #[test]
    fn every_column_reaches_a_field_of_its_own() {
        columns::assert_one_field_per_column(GatyaOption::COLUMNS);
    }

    #[test]
    fn a_row_lands_column_for_column_under_its_header() {
        let rows = GatyaOption::parse(format!("{HEADER}\n86\t0\t29\t0\t0\t21\t1\t-1\t0\t-1\n551\t0\t145\t0\t0\t46\t1\t-1\t0\t-1")).unwrap();

        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].set_id, rows[0].ticket_item, rows[0].series_id), (86, 29, 21));
        assert!(rows[0].is_platinum() && !rows[0].is_legend());
        assert!(rows[1].is_legend());
        assert_eq!(rows[0].art(), 86, "no image of its own shows the set's");
        assert!(rows[0].rest.is_empty());
    }
}
