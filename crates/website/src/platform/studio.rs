use serde::{Deserialize, Serialize};

use super::{Fetched, bulk};

#[derive(Serialize, Deserialize)]
pub enum StudioCommand {
    Held,
    Open(String),
    Keep {
        set: String,
        #[serde(with = "bulk::files")]
        files: Fetched,
        gone: Vec<Box<str>>,
    },
    Rename { from: String, to: String },
    Drop(String),
}

#[derive(Serialize, Deserialize, Default)]
pub struct StudioShelf {
    pub sets: Vec<String>,
    #[serde(with = "bulk::files")]
    pub files: Fetched,
    pub lasting: bool,
    pub refused: Option<String>,
}
