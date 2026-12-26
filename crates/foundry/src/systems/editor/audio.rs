use std::path::{Path, PathBuf};

use tracing::{info, warn};

use crate::domains::mods;
use crate::Vfs;

use super::panel::{Action, Guard, Node, Paint, Panel, Tone, View, SYNC_LABEL};
use super::{Mark, Pick, Sources};

pub const UPLOAD_LABEL: &str = "Upload New Sound";
pub const MISSING_LABEL: &str = "No sound yet";
pub const KILOBYTE: u64 = 1024;
const UPLOAD: u32 = 0;
const IDLE: u32 = 1;
const PLAY_LABEL: &str = "Play";
const STOP_LABEL: &str = "Stop";
const MOD_LABEL: &str = "Playing from the mod";
const GAME_LABEL: &str = "Playing from the game";

pub(super) const TITLE: &str = "Sound";

pub(super) const EXTENSIONS: [&str; 2] = ["ogg", "caf"];

pub struct Format {
    pub picks: &'static [&'static str],
    pub magic: &'static [u8],
    kind: &'static str,
}

pub const FORMATS: [Format; 2] = [Format { picks: &["ogg"], magic: b"OggS", kind: "audio/ogg" }, Format { picks: &["caf"], magic: b"caff", kind: "audio/x-caf" }];

#[derive(Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub file: String,
    pub game: Option<PathBuf>,
    pub target_mod: String,
}

pub fn plan(label: String, file: String, game: Option<PathBuf>, target_mod: String) -> Plan {
    Plan { label, file, game, target_mod }
}

pub fn planned(sources: &Sources<'_>, pick: &Pick, target: &str) -> Plan {
    plan(pick.label.clone(), pick.file.clone(), sources.vault.vfs.pristine(pick.file.as_str()), target.to_owned())
}

pub fn mod_copy(plan: &Plan, vfs: &Vfs) -> Option<PathBuf> {
    mods::find(vfs, &plan.target_mod, Path::new(&plan.file))
}

pub fn format(file: &str) -> Option<&'static Format> {
    let (_, held) = file.rsplit_once('.')?;

    FORMATS.iter().find(|format| format.picks.iter().any(|known| held.eq_ignore_ascii_case(known)))
}

pub fn fits(file: &str, bytes: &[u8]) -> bool {
    format(file).is_some_and(|wanted| bytes.starts_with(wanted.magic))
}

pub fn mark(plan: &Plan, vfs: &Vfs) -> Mark {
    let Some(held) = mod_copy(plan, vfs) else {
        return Mark::Same;
    };

    let ours = vfs.read(&held).ok();
    let theirs = plan.game.as_deref().and_then(|game| vfs.read(game).ok());

    Mark::of(ours, theirs)
}

pub fn put(plan: &Plan, bytes: &[u8], vfs: &Vfs) -> Option<PathBuf> {
    let placed = mods::lodge(vfs, &plan.target_mod, &plan.file, bytes).inspect_err(|err| warn!(file = plan.file, "Sound editor could not write into the mod: {}", err)).ok()?;

    if let Err(err) = vfs.publish(&plan.target_mod, &placed) {
        warn!(path = %placed.display(), "Sound editor wrote a file the index would not take: {}", err);
    }

    info!(path = %placed.display(), "Sound editor placed a sound into the mod");

    Some(placed)
}

pub fn restored(plan: &Plan, vfs: &Vfs) -> bool {
    let Some(game) = plan.game.as_deref() else {
        warn!(file = plan.file, "Sound editor has no game copy to sync from");

        return false;
    };

    vfs.read(game).ok().and_then(|bytes| put(plan, &bytes, vfs)).is_some()
}

pub struct Bench {
    plan: Plan,
    held: Option<Vec<u8>>,
    owned: bool,
    failed: bool,
}

pub fn panel(plan: Plan, vfs: &Vfs) -> Box<dyn Panel> {
    let mut bench = Bench { plan, held: None, owned: false, failed: false };

    bench.refresh(vfs);

    Box::new(bench)
}

impl Bench {
    fn refresh(&mut self, vfs: &Vfs) {
        let owned = mod_copy(&self.plan, vfs);

        self.owned = owned.is_some();
        self.held = owned.or_else(|| self.plan.game.clone()).and_then(|path| vfs.read(&path).ok()).map(|bytes| bytes.to_vec());
    }
}

impl Panel for Bench {
    fn view(&self) -> View {
        let plan = &self.plan;
        let size = self.held.as_ref().map_or(0, |bytes| bytes.len() as u64);
        let known = format(&plan.file);
        let accept = known.map_or_else(String::new, |format| format.picks.iter().map(|pick| format!(".{pick}")).collect::<Vec<_>>().join(","));
        let upload = Node::upload(UPLOAD, UPLOAD_LABEL, accept).guarded(if self.owned { Guard::Long } else { Guard::Free }).tag("big fill");
        let sync = match plan.game.is_some() {
            true => Node::sync().tag("fill"),
            false => Node::button(IDLE, SYNC_LABEL, Paint::Danger).live(false).tag("big fill"),
        };
        let playable = self.held.clone().filter(|_| known.is_some());
        let facts = match playable.is_some() {
            false => Node::missing(MISSING_LABEL).tag("notice"),
            true => Node::column(vec![
                Node::text(format!("{} ({} KB)", plan.file, size.div_ceil(KILOBYTE))).tag("notice"),
                Node::toned(if self.owned { MOD_LABEL } else { GAME_LABEL }, Tone::Muted),
            ])
            .tag("loose facts"),
        };
        let player = Node::player(playable, known.map_or("", |format| format.kind), PLAY_LABEL, STOP_LABEL);

        View {
            title: plan.label.clone(),
            family: "audio".to_owned(),
            failed: self.failed,
            body: Some(Node::column(vec![Node::row(vec![upload, sync]), Node::card(vec![facts]).tag("frame"), player]).tag("body")),
            ..View::default()
        }
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        let Action::Given(UPLOAD, bytes) = action else {
            return;
        };

        if !fits(&self.plan.file, &bytes) {
            warn!(file = self.plan.file, "Sound editor refused an upload that is not the format the file holds");
            self.failed = true;

            return;
        }

        self.failed = put(&self.plan, &bytes, vfs).is_none();
        self.refresh(vfs);
    }

    fn restore(&mut self, vfs: &Vfs) -> bool {
        self.failed = !restored(&self.plan, vfs);
        self.refresh(vfs);

        !self.failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upload_must_be_the_format_the_file_holds() {
        assert!(fits("012.ogg", b"OggS\0\x02"));
        assert!(fits("snd003.CAF", b"caff\0\x01"));
        // A renamed file would reach the game as noise or a crash.
        assert!(!fits("012.ogg", b"caff\0\x01"));
        assert!(!fits("012.wav", b"RIFF"));
    }
}
