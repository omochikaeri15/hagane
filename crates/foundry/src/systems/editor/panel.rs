use serde::{Deserialize, Serialize};

use crate::domains::settings::EditorMode;
use crate::Vfs;

use super::{artwork, audio, ground, captions, catfruit, cuts, dungeon, evolve, filter, gift, group, ledger, logins, maplayout, preset, records, roster, sheet, treasure, Mark, Pane, Pick, Reader, Sources};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blob(pub Vec<u8>);

impl std::fmt::Debug for Blob {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sum = self.0.iter().fold(0xcbf2_9ce4_8422_2325u64, |sum, byte| (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));

        write!(formatter, "Blob({} bytes, {sum:016x})", self.0.len())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tone {
    #[default]
    Plain,
    Heading,
    Label,
    Note,
    Hint,
    Danger,
    Muted,
    Faint,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paint {
    #[default]
    Primary,
    Danger,
    Success,
    Neutral,
    Inert,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shell {
    #[default]
    Outlined,
    Muted,
    Danger,
    Plain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Guard {
    #[default]
    Free,
    Short,
    Long,
    Mark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scene {
    Backdrop,
    Castle(i32),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Piece {
    Column(Vec<Node>),
    Row(Vec<Node>),
    Wrap(Vec<Node>),
    Card(Shell, Vec<Node>),
    Scroll(Vec<Node>),
    List { entries: Vec<Entry>, empty: String },
    Text(String, Tone),
    Input { id: u32, value: String, hint: String, submit: Option<u32> },
    Pick { id: u32, options: Vec<String>, current: Option<usize>, blank: String },
    Switch { id: u32, on: bool, label: String },
    Button { id: u32, label: String, paint: Paint, live: bool, guard: Guard },
    Upload { id: u32, label: String, accept: String, paint: Paint, guard: Guard },
    Slider { id: u32, value: i32, low: i32, high: i32 },
    Sync,
    Search(String),
    Picture(Blob),
    Stage { id: u32, picture: Option<Blob>, plate: Option<Blob>, live: bool, shroud: Vec<(i32, i32)>, edged: bool, lens: Option<Lens> },
    Step { id: u32, label: String, live: bool },
    Icon { id: u32, file: String },
    Tile { id: u32, file: Option<String>, label: String, paint: Paint },
    Haul { id: u32, grip: String, rows: Vec<Node> },
    Player { bytes: Option<Blob>, kind: String, play: String, stop: String },
    Gallery { id: u32, scene: Scene, shots: Vec<u32>, held: Option<u32> },
    Deck { song: u32, file: String },
    Space,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lens {
    pub rate: u32,
    pub floor: i32,
    pub ceiling: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub key: String,
    pub node: Node,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub piece: Piece,
    pub tag: String,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub title: String,
    pub family: String,
    pub body: Option<Node>,
    pub over: Option<Box<View>>,
    pub shut: Option<u32>,
    pub failed: bool,
    pub lapse: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Typed(u32, String),
    Toggled(u32),
    Picked(u32, usize),
    Pressed(u32),
    Given(u32, Vec<u8>),
    Dragged(u32, i32, i32),
    Rolled(u32, i32),
    Moved(u32, usize, usize),
    Sized(u32, u32, u32),
    Lapsed,
}

pub const REMOVE_LABEL: &str = "Remove";
pub const SYNC_LABEL: &str = "Sync With \"game\"";
pub const CONFIRM_LABEL: &str = "Are You Sure?";
pub const CONFIRM_SHORT_LABEL: &str = "Confirm?";
pub const FAILURE_LABEL: &str = "Failed!";
pub const SEARCH_HINT: &str = "Search Field...";
pub const CONFIRM_MARK: &str = "?";
pub const STAGE_GRAIN: i32 = 16;

pub trait Panel {
    fn view(&self) -> View;
    fn act(&mut self, vfs: &Vfs, action: Action);
    fn restore(&mut self, vfs: &Vfs) -> bool;
}

impl From<Piece> for Node {
    fn from(piece: Piece) -> Self {
        Self { piece, tag: String::new(), note: None }
    }
}

impl Node {
    pub fn column(items: Vec<Node>) -> Self {
        Piece::Column(items).into()
    }

    pub fn row(items: Vec<Node>) -> Self {
        Piece::Row(items).into()
    }

    pub fn wrap(items: Vec<Node>) -> Self {
        Piece::Wrap(items).into()
    }

    pub fn card(items: Vec<Node>) -> Self {
        Piece::Card(Shell::Outlined, items).into()
    }

    pub fn shell(shell: Shell, items: Vec<Node>) -> Self {
        Piece::Card(shell, items).into()
    }

    pub fn scroll(items: Vec<Node>) -> Self {
        Piece::Scroll(items).into()
    }

    pub fn list(entries: Vec<Entry>, empty: impl Into<String>) -> Self {
        Piece::List { entries, empty: empty.into() }.into()
    }

    pub fn text(value: impl Into<String>) -> Self {
        Piece::Text(value.into(), Tone::Plain).into()
    }

    pub fn heading(value: impl Into<String>) -> Self {
        Piece::Text(value.into(), Tone::Heading).into()
    }

    pub fn label(value: impl Into<String>) -> Self {
        Piece::Text(value.into(), Tone::Label).into()
    }

    pub fn remark(value: impl Into<String>) -> Self {
        Piece::Text(value.into(), Tone::Note).into()
    }

    pub fn toned(value: impl Into<String>, tone: Tone) -> Self {
        Piece::Text(value.into(), tone).into()
    }

    pub fn input(id: u32, value: impl Into<String>) -> Self {
        Piece::Input { id, value: value.into(), hint: String::new(), submit: None }.into()
    }

    pub fn pick(id: u32, options: Vec<String>, current: Option<usize>) -> Self {
        Piece::Pick { id, options, current, blank: String::new() }.into()
    }

    pub fn switch(id: u32, on: bool, label: impl Into<String>) -> Self {
        Piece::Switch { id, on, label: label.into() }.into()
    }

    pub fn button(id: u32, label: impl Into<String>, paint: Paint) -> Self {
        Piece::Button { id, label: label.into(), paint, live: true, guard: Guard::Free }.into()
    }

    pub fn upload(id: u32, label: impl Into<String>, accept: impl Into<String>) -> Self {
        Piece::Upload { id, label: label.into(), accept: accept.into(), paint: Paint::Primary, guard: Guard::Free }.into()
    }

    pub fn slider(id: u32, value: i32, low: i32, high: i32) -> Self {
        Piece::Slider { id, value, low, high }.into()
    }

    pub fn sync() -> Self {
        Piece::Sync.into()
    }

    pub fn search(hint: impl Into<String>) -> Self {
        Piece::Search(hint.into()).into()
    }

    pub fn picture(bytes: Vec<u8>) -> Self {
        Piece::Picture(Blob(bytes)).into()
    }

    pub fn stage(id: u32, picture: Option<Vec<u8>>, live: bool) -> Self {
        Piece::Stage { id, picture: picture.map(Blob), plate: None, live, shroud: Vec::new(), edged: false, lens: None }.into()
    }

    pub(super) fn step(id: u32, label: impl Into<String>, live: bool) -> Self {
        Piece::Step { id, label: label.into(), live }.into()
    }

    pub fn player(bytes: Option<Vec<u8>>, kind: impl Into<String>, play: impl Into<String>, stop: impl Into<String>) -> Self {
        Piece::Player { bytes: bytes.map(Blob), kind: kind.into(), play: play.into(), stop: stop.into() }.into()
    }

    pub fn gallery(id: u32, scene: Scene, shots: Vec<u32>, held: Option<u32>) -> Self {
        Piece::Gallery { id, scene, shots, held }.into()
    }

    pub fn deck(song: u32, file: impl Into<String>) -> Self {
        Piece::Deck { song, file: file.into() }.into()
    }

    pub fn icon(id: u32, file: impl Into<String>) -> Self {
        Piece::Icon { id, file: file.into() }.into()
    }

    pub fn tile(id: u32, file: Option<String>, label: impl Into<String>) -> Self {
        Piece::Tile { id, file, label: label.into(), paint: Paint::Neutral }.into()
    }

    pub fn haul(id: u32, grip: impl Into<String>, rows: Vec<Node>) -> Self {
        Piece::Haul { id, grip: grip.into(), rows }.into()
    }

    pub fn space() -> Self {
        Piece::Space.into()
    }

    pub fn missing(label: impl Into<String>) -> Self {
        Node::toned(label, Tone::Danger).tag("center")
    }

    pub fn vacant(label: impl Into<String>) -> Self {
        Node::toned(label, Tone::Muted).tag("center")
    }

    pub fn remove(id: u32) -> Self {
        Node::button(id, REMOVE_LABEL, Paint::Danger).guarded(Guard::Short).tag("small")
    }

    pub fn framed(listing: Node, foot: Vec<Node>) -> Self {
        let frame = Node::card(vec![Node::scroll(vec![listing])]).tag("frame");
        let last = match foot.is_empty() {
            true => Node::sync(),
            false => Node::row(foot.into_iter().chain([Node::sync()]).collect()).tag("foot"),
        };

        Node::column(vec![frame, last]).tag("body")
    }

    pub fn tag(mut self, tag: &str) -> Self {
        if !self.tag.is_empty() {
            self.tag.push(' ');
        }

        self.tag.push_str(tag);
        self
    }

    pub fn hinted(mut self, shown: impl Into<String>) -> Self {
        if let Piece::Input { hint, .. } = &mut self.piece {
            *hint = shown.into();
        }

        self
    }

    pub fn submits(mut self, pressed: u32) -> Self {
        if let Piece::Input { submit, .. } = &mut self.piece {
            *submit = Some(pressed);
        }

        self
    }

    pub fn blanked(mut self, shown: impl Into<String>) -> Self {
        if let Piece::Pick { blank, .. } = &mut self.piece {
            *blank = shown.into();
        }

        self
    }

    pub fn guarded(mut self, held: Guard) -> Self {
        if let Piece::Button { guard, .. } | Piece::Upload { guard, .. } = &mut self.piece {
            *guard = held;
        }

        self
    }

    pub fn painted(mut self, held: Paint) -> Self {
        if let Piece::Button { paint, .. } | Piece::Upload { paint, .. } | Piece::Tile { paint, .. } = &mut self.piece {
            *paint = held;
        }

        self
    }

    pub(super) fn plated(mut self, held: Option<Vec<u8>>) -> Self {
        if let Piece::Stage { plate, .. } = &mut self.piece {
            *plate = held.map(Blob);
        }

        self
    }

    pub(super) fn lensed(mut self, held: Option<Lens>) -> Self {
        if let Piece::Stage { lens, .. } = &mut self.piece {
            *lens = held;
        }

        self
    }

    pub(super) fn shrouded(mut self, corners: Vec<(i32, i32)>, outlined: bool) -> Self {
        if let Piece::Stage { shroud, edged, .. } = &mut self.piece {
            *shroud = corners;
            *edged = outlined;
        }

        self
    }

    pub fn live(mut self, held: bool) -> Self {
        if let Piece::Button { live, .. } = &mut self.piece {
            *live = held;
        }

        self
    }

    pub fn noted(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

impl Entry {
    pub fn of(key: impl Into<String>, node: Node) -> Self {
        Self { key: key.into(), node }
    }
}

impl View {
    pub fn framed(title: impl Into<String>, family: &str, failed: bool, listing: Node) -> Self {
        Self { title: title.into(), family: family.to_owned(), failed, body: Some(Node::framed(listing, Vec::new())), ..Self::default() }
    }
}

pub fn offered(pane: Pane) -> bool {
    matches!(pane, Pane::Artwork(_) | Pane::Audio | Pane::Ground | Pane::Captions(_) | Pane::Gift | Pane::Cuts | Pane::Evolve | Pane::Roster(_) | Pane::Ledger(_) | Pane::Records(_) | Pane::Sheet(_) | Pane::Logins | Pane::MapLayout | Pane::Treasure | Pane::Catfruit | Pane::Group | Pane::Filter | Pane::Dungeon | Pane::Preset)
}

pub fn open(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<Box<dyn Panel>> {
    let vfs = &sources.vault.vfs;

    match pick.pane {
        Pane::Captions(layout) => captions::planned(sources, pick, target, layout, values).and_then(|plan| captions::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Gift => gift::planned(sources, pick, target, values).and_then(|plan| gift::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Cuts => cuts::planned(sources, pick, target).and_then(|plan| cuts::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Evolve => evolve::planned(sources, pick, target, values).and_then(|plan| evolve::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Roster(tier) => roster::planned(sources, pick, target, tier, values).and_then(|plan| roster::panel(plan, vfs)),
        Pane::Ledger(kind) => ledger::planned(sources, pick, target, kind, values).and_then(|plan| ledger::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Records(book) => records::planned(sources, pick, target, book, values).and_then(|plan| records::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Sheet(kind) => sheet::planned(sources, pick, target, kind, values).and_then(|plan| sheet::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Logins => logins::planned(sources, pick, target, values).and_then(|plan| logins::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::MapLayout => Some(maplayout::planned(sources, pick, target, values)).and_then(|plan| maplayout::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Treasure => treasure::planned(sources, pick, target, values).and_then(|plan| treasure::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Catfruit => catfruit::planned(sources, pick, target, values).and_then(|plan| catfruit::panel(plan, vfs)),
        Pane::Group => group::planned(sources, pick, target, values).and_then(|plan| group::panel(plan, vfs)),
        Pane::Filter => filter::planned(sources, pick, target, values).and_then(|plan| filter::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Dungeon => dungeon::planned(sources, pick, target, values).and_then(|plan| dungeon::Draft::load(plan, vfs)).map(|draft| Box::new(draft) as Box<dyn Panel>),
        Pane::Preset => preset::planned(sources, pick, target, values).and_then(|plan| preset::panel(plan, vfs)),
        Pane::Ground => ground::planned(sources, pick, target, values).and_then(|plan| ground::panel(sources, plan, vfs)),
        Pane::Artwork(_) => Some(artwork::panel(artwork::planned(sources, pick, target), artwork::lettering(sources, pick), artwork::sprite(sources, pick), vfs)),
        Pane::Audio => Some(audio::panel(audio::planned(sources, pick, target), vfs)),
        _ => None,
    }
}

pub fn mark(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode, reader: &mut Reader) -> Option<Mark> {
    let vfs = &sources.vault.vfs;

    match pick.pane {
        Pane::Captions(layout) => captions::planned(sources, pick, target, layout, values).map(|plan| captions::mark(&plan, vfs, reader)),
        Pane::Gift => gift::planned(sources, pick, target, values).map(|plan| gift::mark(&plan, vfs, reader)),
        Pane::Cuts => cuts::planned(sources, pick, target).map(|plan| cuts::mark(&plan, vfs, reader)),
        Pane::Evolve => evolve::planned(sources, pick, target, values).map(|plan| evolve::mark(&plan, vfs, reader)),
        Pane::Roster(tier) => roster::planned(sources, pick, target, tier, values).map(|plan| roster::mark(&plan, vfs, reader)),
        Pane::Ledger(kind) => ledger::planned(sources, pick, target, kind, values).map(|plan| ledger::mark(&plan, vfs, reader)),
        Pane::Records(book) => records::planned(sources, pick, target, book, values).map(|plan| records::mark(&plan, vfs, reader)),
        Pane::Sheet(kind) => sheet::planned(sources, pick, target, kind, values).map(|plan| sheet::mark(&plan, vfs, reader)),
        Pane::Logins => logins::planned(sources, pick, target, values).map(|plan| logins::mark(&plan, vfs, reader)),
        Pane::MapLayout => Some(maplayout::planned(sources, pick, target, values)).map(|plan| maplayout::mark(&plan, vfs, reader)),
        Pane::Treasure => treasure::planned(sources, pick, target, values).map(|plan| treasure::mark(&plan, vfs, reader)),
        Pane::Catfruit => catfruit::planned(sources, pick, target, values).map(|plan| catfruit::mark(&plan, vfs, reader)),
        Pane::Group => group::planned(sources, pick, target, values).map(|plan| group::mark(&plan, vfs, reader)),
        Pane::Filter => filter::planned(sources, pick, target, values).map(|plan| filter::mark(&plan, vfs, reader)),
        Pane::Dungeon => dungeon::planned(sources, pick, target, values).map(|plan| dungeon::mark(&plan, vfs, reader)),
        Pane::Preset => preset::planned(sources, pick, target, values).map(|plan| preset::mark(&plan, vfs, reader)),
        Pane::Ground => ground::planned(sources, pick, target, values).map(|plan| ground::mark(&plan, vfs, reader)),
        Pane::Artwork(_) => Some(artwork::mark(&artwork::planned(sources, pick, target), vfs)),
        Pane::Audio => Some(audio::mark(&audio::planned(sources, pick, target), vfs)),
        _ => None,
    }
}

pub fn reset(sources: &Sources<'_>, pick: &Pick, target: &str, values: EditorMode) -> Option<bool> {
    let vfs = &sources.vault.vfs;

    match pick.pane {
        Pane::Captions(layout) => captions::planned(sources, pick, target, layout, values).map(|plan| captions::reset(plan, vfs)),
        Pane::Gift => gift::planned(sources, pick, target, values).map(|plan| gift::reset(plan, vfs)),
        Pane::Cuts => cuts::planned(sources, pick, target).map(|plan| cuts::reset(plan, vfs)),
        Pane::Evolve => evolve::planned(sources, pick, target, values).map(|plan| evolve::reset(plan, vfs)),
        Pane::Roster(tier) => roster::planned(sources, pick, target, tier, values).map(|plan| roster::reset(plan, vfs)),
        Pane::Ledger(kind) => ledger::planned(sources, pick, target, kind, values).map(|plan| ledger::reset(plan, vfs)),
        Pane::Records(book) => records::planned(sources, pick, target, book, values).map(|plan| records::reset(plan, vfs)),
        Pane::Sheet(kind) => sheet::planned(sources, pick, target, kind, values).map(|plan| sheet::reset(plan, vfs)),
        Pane::Logins => logins::planned(sources, pick, target, values).map(|plan| logins::reset(plan, vfs)),
        Pane::MapLayout => Some(maplayout::planned(sources, pick, target, values)).map(|plan| maplayout::reset(plan, vfs)),
        Pane::Treasure => treasure::planned(sources, pick, target, values).map(|plan| treasure::reset(plan, vfs)),
        Pane::Catfruit => catfruit::planned(sources, pick, target, values).map(|plan| catfruit::reset(plan, vfs)),
        Pane::Group => group::planned(sources, pick, target, values).map(|plan| group::reset(plan, vfs)),
        Pane::Filter => filter::planned(sources, pick, target, values).map(|plan| filter::reset(plan, vfs)),
        Pane::Dungeon => dungeon::planned(sources, pick, target, values).map(|plan| dungeon::reset(plan, vfs)),
        Pane::Preset => preset::planned(sources, pick, target, values).map(|plan| preset::reset(plan, vfs)),
        Pane::Ground => ground::planned(sources, pick, target, values).map(|plan| ground::reset(plan, vfs)),
        Pane::Artwork(_) => Some(artwork::restored(&artwork::planned(sources, pick, target), vfs)),
        Pane::Audio => Some(audio::restored(&audio::planned(sources, pick, target), vfs)),
        _ => None,
    }
}
