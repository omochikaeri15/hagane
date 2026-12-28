#[cfg(feature = "disk")]
mod disk;

#[cfg(feature = "disk")]
pub use disk::gather;

pub const FILE: &str = "hagane-logs.txt";
pub const MIME: &str = "text/plain";
pub const HINT: &str = "Saves your logs as one file\nAttach it when you report a bug on GitHub\nNeeds Enable Logging to be on";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Saved,
    Off,
    Failed,
}

pub fn label(outcome: Option<Outcome>) -> &'static str {
    match outcome {
        None => "Download Logs",
        Some(Outcome::Saved) => "Logs Downloaded!",
        Some(Outcome::Off) => "Logging is Off!",
        Some(Outcome::Failed) => "Failed!",
    }
}
