mod account;
mod catalog;
mod events;
mod plan;
mod promise;
mod search;
mod tally;
pub mod versions;

use crate::common::game::region::Region;
use crate::Vfs;

pub use account::{Account, Failure};
pub use catalog::{calendar, date_stamp, day, days_in, moment, now, Catalog, Listing, Section, Special};
pub use events::{check, refresh, Refreshed};
pub use plan::{doubles, run as plan, switches, Aim, Bill, Budget, Goal, Market, Planned, Priority, Pull, Reserve, Shortfall, Step, Venue};
pub use promise::Promise;
pub use search::{run as search, Found};
pub use tally::{accepts, tally, Charge, Resource, Tally};

const TABLES: [&str; 13] = [
    "GatyaDataSetR1.csv",
    "GatyaDataSetR2.csv",
    "GatyaDataSetR3.csv",
    "GatyaDataSetN1.csv",
    "GatyaDataSetN2.csv",
    "GatyaDataSetN3.csv",
    "GatyaDataSetE1.csv",
    "GatyaDataSetE2.csv",
    "GatyaDataSetE3.csv",
    "GatyaData_Option_SetR.tsv",
    "GatyaData_Option_SetN.tsv",
    "GatyaData_Option_SetE.tsv",
    "GatyaData_Option_ChanceAnimation.tsv",
];

pub fn has_game_data(vfs: &Vfs) -> bool {
    TABLES.iter().all(|name| vfs.find(*name).is_some())
}

pub fn region_of(priority: &[String]) -> Region {
    priority
        .iter()
        .find_map(|code| match code.as_str() {
            "ja" => Some(Region::Ja),
            "tw" => Some(Region::Tw),
            "ko" => Some(Region::Ko),
            "en" | "es" | "de" | "fr" | "it" | "th" => Some(Region::En),
            _ => None,
        })
        .unwrap_or(Region::En)
}

const fn file_code(region: Region) -> &'static str {
    match region {
        Region::Ja => "ja",
        Region::En => "en",
        Region::Tw => "tw",
        Region::Ko => "ko",
    }
}

const fn client_code(region: Region) -> &'static str {
    match region {
        Region::Ja => "ja",
        Region::En => "en",
        Region::Tw => "tw",
        Region::Ko => "kr",
    }
}
