use serde::{Deserialize, Serialize};

pub const EXIT: &str = "Exit";
pub const OKAY: &str = "Okay";
pub const CONTINUE: &str = "Continue";
pub const REPORT: &str = "Report";
pub const FILE: &str = "sandbox-error.txt";
pub const MIME: &str = "text/plain";
pub const SAVED: &str = "sandbox-error.txt downloaded. Please attach this file to a repository Issue.";
pub const UNSAVED: &str = "sandbox-error.txt could not be saved";
pub const LOGLESS: &str = "Cannot report this crash because logs are disabled. Toggle logs on through Settings > General > Enable Logging.";

const STALLED_TITLE: &str = "Error Initializing Stage";
const STALLED_LEAD: &str = "Failed to initialize the stage due to the following error:";
const FAILED_TITLE: &str = "Failed to Initialize Stage";
const FAILED_LEAD: &str = "Failed to initialize stage due to the following errors:";
const FAILED_CLOSING: &str = "The stage could not be started and you will return to the Sandbox page.";
const UNKNOWN: &str = "Unknown";
const NO_MOD: &str = "Not enabled";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Stalled,
    Failed,
    Unopened,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snag {
    pub kind: Kind,
    pub error: String,
    pub missing: Vec<Box<str>>,
    pub staged: Option<(i32, i32)>,
    pub replay: bool,
}

impl Snag {
    pub fn unopened(error: String) -> Self {
        Self { kind: Kind::Unopened, error, missing: Vec::new(), staged: None, replay: true }
    }

    pub fn fatal(&self) -> bool {
        self.kind != Kind::Stalled
    }

    pub fn engine(&self) -> bool {
        self.kind != Kind::Unopened
    }

    pub fn title(&self) -> &'static str {
        if self.fatal() { FAILED_TITLE } else { STALLED_TITLE }
    }

    pub fn lead(&self) -> &'static str {
        if self.fatal() { FAILED_LEAD } else { STALLED_LEAD }
    }

    pub fn closing(&self) -> Option<&'static str> {
        self.fatal().then_some(FAILED_CLOSING)
    }
}

pub fn outdated(files: &str, replicated: &str) -> String {
    format!(
        "Your game files match version {files}, Sandbox replicates {replicated} and expects a matching workspace. \
         Please import the most recent version of cat game before reporting any errors."
    )
}

pub struct Report<'a> {
    pub platform: &'a str,
    pub replicated: &'a str,
    pub files: Option<&'a str>,
    pub modded: Option<&'a str>,
    pub snag: &'a Snag,
}

impl Report<'_> {
    pub fn text(&self) -> String {
        let snag = self.snag;
        let mut lines = vec![
            format!("Hagane {} on {}", crate::VERSION, self.platform),
            format!("Sandbox game version: {}", self.replicated),
            format!("Imported game version: {}", self.files.unwrap_or(UNKNOWN)),
            format!("Mod: {}", self.modded.unwrap_or(NO_MOD)),
        ];

        if let Some((map, stage)) = snag.staged {
            lines.push(format!("Map: {map}"));
            lines.push(format!("Stage: {stage}"));
        }

        lines.push(format!("Replay: {}", if snag.replay { "Yes" } else { "No" }));
        lines.push(String::new());
        lines.push(snag.lead().to_owned());
        lines.push(String::new());
        lines.push(snag.error.clone());

        if !snag.missing.is_empty() {
            lines.push(String::new());
            lines.push(format!("Files the game asked for that do not exist ({}):", snag.missing.len()));
            lines.extend(snag.missing.iter().map(|name| name.to_string()));
        }

        lines.push(String::new());
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Whoever reads a report has to see at a glance whether a mod was in play and which files were behind it.
    #[test]
    fn a_report_names_the_mod_the_versions_and_the_error() {
        let snag = Snag { kind: Kind::Stalled, error: "stage could not be selected".to_owned(), missing: vec!["a.csv".into()], staged: Some((3000, 4)), replay: false };
        let plain = Report { platform: "linux", replicated: "16.0.0", files: None, modded: None, snag: &snag }.text();
        let modded = Report { platform: "linux", replicated: "16.0.0", files: Some("15.7.1"), modded: Some("My Mod"), snag: &snag }.text();

        assert!(plain.contains("Mod: Not enabled") && plain.contains("Imported game version: Unknown"));
        assert!(modded.contains("Mod: My Mod") && modded.contains("Imported game version: 15.7.1"));
        assert!(modded.contains("stage could not be selected") && modded.contains("a.csv") && modded.contains("Map: 3000"));
    }

    // Only the first stop of a load can be continued past; old game files never excuse a replay that will not open.
    #[test]
    fn only_a_first_stop_offers_continue() {
        let stalled = Snag::default();
        let failed = Snag { kind: Kind::Failed, ..Snag::default() };
        let unopened = Snag::unopened("the replay is no longer held".to_owned());

        assert!(!stalled.fatal() && stalled.closing().is_none());
        assert!(failed.fatal() && failed.engine() && failed.closing().is_some());
        assert!(unopened.fatal() && !unopened.engine() && unopened.title() == failed.title());
    }
}
