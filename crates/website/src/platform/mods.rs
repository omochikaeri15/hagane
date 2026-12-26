use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::bulk;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub title: String,
    pub author: String,
    pub version: String,
    pub package: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ModCommand {
    Held,
    Upload { name: String, file: u32 },
    New { title: String },
    Enable(Box<str>),
    Disable,
    Delete(Box<str>),
    Describe { id: Box<str>, details: Details },
    Backup(Box<str>),
    Restore(Box<str>),
    Export { id: Box<str>, title: String, level: i32 },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModInfo {
    pub id: Box<str>,
    pub title: String,
    pub author: String,
    pub version: String,
    pub package: String,
    pub description: String,
    pub files: usize,
    pub bytes: u64,
    pub backed: bool,
    #[serde(with = "bulk::spare")]
    pub icon: Option<Arc<[u8]>>,
}

impl ModInfo {
    pub fn details(&self) -> Details {
        Details { title: self.title.clone(), author: self.author.clone(), version: self.version.clone(), package: self.package.clone(), description: self.description.clone() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mounted {
    pub names: Vec<Box<str>>,
    pub withheld: Vec<Box<str>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModState {
    pub held: Vec<ModInfo>,
    pub enabled: Option<Box<str>>,
    pub revision: u64,
    pub mount: Option<Mounted>,
    pub lasting: bool,
    pub download: Option<String>,
}
