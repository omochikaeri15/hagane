use std::path::{Path, PathBuf};
use std::sync::Arc;

use tracing::{info, warn};

use codex::graphics::rig::{Animation, Rig};

use crate::domains::{cat, enemy, mods};
use crate::systems::animation::{Loop, Motion, MotionSet, Placement, Rigging, NO_OFFSET};
use crate::{Source, Vfs};

use super::nameplate::{self, Kind};
use super::portrait::{self, Plate, Pose, Preview, Sitting, Square, Style, Subject};
use super::panel::{Action, Guard, Lens, Node, Paint, Panel, Shell, Tone, View, CONFIRM_LABEL, FAILURE_LABEL, STAGE_GRAIN, SYNC_LABEL};
use super::{Art, Mark, Pane, Pick, Sources, SEPARATOR};

pub const UPLOAD_LABEL: &str = "Upload New PNG";
pub const MISSING_LABEL: &str = "No image yet";
pub const PNG_EXTENSIONS: &[&str] = &["png"];
pub const PNG_ACCEPT: &str = ".png,image/png";
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
pub const UPLOAD: u32 = 0;
const WORDS: u32 = 2;
const GENERATE: u32 = 4;
const SUBMIT: u32 = 5;
const FRAME: u32 = 11;
const ZOOM: u32 = 12;
const TINT: u32 = 15;
const GLOW: u32 = 16;
const CREATE: u32 = 18;
pub const OPEN: u32 = 20;
const SHUT: u32 = 21;
const STAGE: u32 = 22;
const ZOOM_SLIDE: u32 = 23;
const IDLE: u32 = 24;
const ORIENT: u32 = 25;
const BACK: u32 = 26;
const AHEAD: u32 = 27;
const OFFSET: u32 = 28;
const MOTIONS: u32 = 1000;
const SPRITE_HEADING: &str = "Create With Sprite";
const ZOOM_LABEL: &str = "Zoom:";
const ZOOM_UNIT: &str = "%";
const BARE_LABEL: &str = "No Tint";
const DARK_LABEL: &str = "No Glow";
const GLOW_LABEL: &str = "Yellow Glow";
const CREATE_LABEL: &str = "Create";
const CREATED_LABEL: &str = "Created!";
const ORIENT_LABEL: &str = "Orient";
const BACK_LABEL: &str = "\u{25C0}";
const AHEAD_LABEL: &str = "\u{25B6}";
const OVER_LABEL: &str = "/";
const UNBOUND_LABEL: &str = "???";
const FRAME_HINT: &str = "0";
const STILL_BOUND: &str = "0";
const MISSING_NOTICE: &str = "Missing essential files needed to load Entity";
const PERCENT: f32 = 100.0;
const DEPLOY_SCALE: f32 = 3.0;
const BANNER_SCALE: f32 = 2.0;
const ENEMY_SPAN: f32 = 220.0;
const ZOOM_MIN: f32 = 0.1;
const ZOOM_MAX: f32 = 10.0;
const ZOOM_RATE: f32 = 0.0016;
const LENS_GRAIN: f32 = 1_000_000.0;
const SLIDE_STEPS: f32 = 500.0;
const ROOM: (u32, u32) = (670, 376);
const ROOM_LIMIT: u32 = 2048;
const COLUMNS: usize = 4;
const ROWS: usize = 2;
const SEATS: usize = 8;
const BOUND_CEILING: i32 = 999_999;
const PRINTS: [(usize, &str); 5] = [(9, ""), (10, "fine1"), (11, "fine2"), (12, "fine3"), (28, "fine4")];
const SMALLEST_PRINT: &str = "fine5";
const TEXT_HEADING: &str = "Create With Text";
const INPUT_HINT: &str = "Type a name";
const GENERATE_LABEL: &str = "Generate";
const GENERATED_LABEL: &str = "Generated!";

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

pub fn mark(plan: &Plan, vfs: &Vfs) -> Mark {
    let Some(held) = mod_copy(plan, vfs) else {
        return Mark::Same;
    };

    let ours = vfs.read(&held).ok();
    let theirs = plan.game.as_deref().and_then(|game| vfs.read(game).ok());

    Mark::of(ours, theirs)
}

pub fn put(plan: &Plan, bytes: &[u8], vfs: &Vfs) -> Option<PathBuf> {
    let placed = mods::lodge(vfs, &plan.target_mod, &plan.file, bytes).inspect_err(|err| warn!(file = plan.file, "Image editor could not write into the mod: {}", err)).ok()?;

    if let Err(err) = vfs.publish(&plan.target_mod, &placed) {
        warn!(path = %placed.display(), "Image editor wrote a file the index would not take: {}", err);
    }

    info!(path = %placed.display(), "Image editor placed an image into the mod");

    Some(placed)
}

pub fn restored(plan: &Plan, vfs: &Vfs) -> bool {
    let Some(game) = plan.game.as_deref() else {
        warn!(file = plan.file, "Image editor has no game copy to sync from");

        return false;
    };

    vfs.read(game).ok().and_then(|bytes| put(plan, &bytes, vfs)).is_some()
}

pub struct Lettering {
    kind: Kind,
    name: String,
    text: String,
    shown: Option<Vec<u8>>,
}

pub fn lettering(sources: &Sources<'_>, pick: &Pick) -> Option<Lettering> {
    let registry = sources.registry;
    let (kind, name) = match pick.pane {
        Pane::Artwork(Art::MapBanner) => (Kind::Map, pick.map.as_ref().and_then(|map| registry.maps.get(map)).map(|map| map.name.clone())),
        Pane::Artwork(Art::StageBanner) => (Kind::Stage, pick.stage.as_ref().and_then(|stage| registry.stages.get(stage)).map(|stage| stage.name.clone())),
        _ => return None,
    };

    Some(Lettering { kind, name: name.unwrap_or_default(), text: String::new(), shown: None })
}

impl Lettering {
    fn write(&mut self, typed: &str) {
        self.text = nameplate::accepted(self.kind, typed);
        self.shown = nameplate::draw(self.kind, &self.text).as_ref().and_then(nameplate::encode);
    }

    fn begin(&mut self) {
        let name = std::mem::take(&mut self.name);

        self.write(&name);
        self.name = name;
    }

    fn title(&self, file: &str) -> String {
        match self.name.is_empty() {
            true => file.to_owned(),
            false => [self.name.as_str(), file].join(SEPARATOR),
        }
    }
}

struct Shown {
    sitting: Sitting,
    room: (u32, u32),
    backdrop: Option<Vec<u8>>,
    window: Option<Vec<u8>>,
    square: Option<Square>,
}

pub struct Sprite {
    style: Style,
    name: String,
    set: MotionSet,
    seats: Vec<Option<usize>>,
    chosen: Option<usize>,
    placement: Placement,
    frame: f32,
    pan: (f32, f32),
    zoom: f32,
    typed: Option<String>,
    tinted: bool,
    glowing: bool,
    aiming: bool,
    room: (u32, u32),
    rig: Option<Arc<Rig>>,
    subject: Option<Arc<Subject>>,
    plate: Option<Arc<Plate>>,
    motion: Option<Arc<Animation>>,
    pose: Option<Pose>,
    shown: Option<Shown>,
}

fn motion(set: &MotionSet, at: usize, vfs: &Vfs) -> Option<Arc<Animation>> {
    let file = set.motions.get(at)?.file.as_ref()?;

    vfs.read(&file.path).ok().and_then(|bytes| Animation::parse(&bytes).ok()).map(Arc::new)
}

fn settle(seats: &mut Vec<Option<usize>>, from: usize, stride: usize, index: usize) {
    let free = (0..).map(|step| from + step * stride).find(|at| seats.get(*at).is_none_or(Option::is_none));

    if let Some(at) = free {
        if at >= seats.len() {
            seats.resize(at + 1, None);
        }

        seats[at] = Some(index);
    }
}

fn seats(set: &MotionSet) -> Vec<Option<usize>> {
    let mut seats = vec![None; SEATS];
    let played = || set.motions.iter().enumerate().filter(|(_, held)| held.file.is_some());
    let mut anchored: Vec<(usize, usize)> = played().filter_map(|(at, held)| Some((held.slot?, at))).collect();

    anchored.sort_by_key(|(slot, _)| *slot);

    for (slot, at) in anchored {
        settle(&mut seats, slot, 1, at);
    }

    for (at, _) in played().filter(|(_, held)| held.slot.is_none()) {
        settle(&mut seats, 0, 1, at);
    }

    for (at, held) in set.motions.iter().enumerate().filter(|(_, held)| held.file.is_none()) {
        settle(&mut seats, held.slot.unwrap_or(0), COLUMNS, at);
    }

    while !seats.len().is_multiple_of(COLUMNS) {
        seats.push(None);
    }

    seats
}

fn print(label: &str) -> &'static str {
    let glyphs = label.chars().count();

    PRINTS.iter().find(|(most, _)| glyphs <= *most).map_or(SMALLEST_PRINT, |(_, print)| print)
}

pub fn sprite(sources: &Sources<'_>, pick: &Pick) -> Option<Sprite> {
    let vfs = &sources.vault.vfs;
    let form = pick.form;
    let cat = || sources.cats.iter().find(|held| Some(held.id) == pick.cat);
    let (style, name, set) = match pick.pane {
        Pane::Artwork(Art::DeployIcon) => cat().map(|held| (Style::Deploy(form), held.display_name(form), cat::animation::motions(held, form, vfs)))?,
        Pane::Artwork(Art::Banner) => cat().map(|held| (Style::Banner(form), held.display_name(form), cat::animation::motions(held, form, vfs)))?,
        Pane::Artwork(Art::EnemyIcon) => sources.enemies.iter().find(|held| Some(held.id) == pick.enemy).map(|held| (Style::Enemy, held.display_name(), enemy::animation::motions(held, vfs)))?,
        _ => return None,
    };
    let set = portrait::poses(set);

    (!set.motions.is_empty()).then(|| Sprite::fresh(style, name, set))
}

impl Sprite {
    fn fresh(style: Style, name: String, set: MotionSet) -> Sprite {
        Sprite {
            style,
            name,
            seats: seats(&set),
            set,
            chosen: None,
            placement: Placement::default(),
            frame: 0.0,
            pan: (0.0, 0.0),
            zoom: 1.0,
            typed: None,
            tinted: true,
            glowing: true,
            aiming: true,
            room: ROOM,
            rig: None,
            subject: None,
            plate: None,
            motion: None,
            pose: None,
            shown: None,
        }
    }

    fn begin(&mut self, vfs: &Vfs) {
        let read = |source: &Source| vfs.read(&source.path).inspect_err(|err| warn!(path = %source.path.display(), "The sprite maker could not read a rig file: {}", err)).ok();
        let parsed = |rigging: &Rigging| {
            Rig::parse(read(&rigging.png)?, read(&rigging.cut)?, read(&rigging.model)?).inspect_err(|err| warn!(rig = rigging.id, "The sprite maker could not parse a rig: {}", err)).ok()
        };

        self.chosen = self.seats.iter().find_map(|seat| *seat);
        self.placement = Placement::default();
        self.frame = 0.0;
        self.pan = (0.0, 0.0);
        self.zoom = 1.0;
        self.typed = None;
        self.tinted = true;
        self.glowing = true;
        self.aiming = true;
        self.rig = self.chosen.and_then(|at| self.set.motions.get(at)).and_then(|held| parsed(&held.rig)).map(Arc::new);

        let rest = portrait::resting(&self.set).and_then(|source| read(&source)).and_then(|bytes| Animation::parse(&bytes).ok()).map(Arc::new);

        self.subject = self.rig.as_ref().map(|rig| Arc::new(Subject::new(Arc::clone(rig), rest)));
        self.plate = Plate::load(self.style).map(Arc::new);
        self.motion = self.chosen.and_then(|at| motion(&self.set, at, vfs));
        self.pose = None;
        self.shown = None;
        self.clamp();
        self.refresh();
    }

    fn clear(&mut self) {
        self.rig = None;
        self.subject = None;
        self.plate = None;
        self.motion = None;
        self.pose = None;
        self.shown = None;
    }

    fn scale(&self) -> f32 {
        match self.style {
            Style::Deploy(_) => DEPLOY_SCALE,
            Style::Banner(_) => BANNER_SCALE,
            Style::Enemy => ENEMY_SPAN / self.style.size().0 as f32,
        }
    }

    fn lens(&self) -> Lens {
        let reach = |limit: f32| (limit / self.zoom).ln() / ZOOM_RATE;

        Lens { rate: (ZOOM_RATE * LENS_GRAIN).round() as u32, floor: reach(ZOOM_MIN).ceil().min(0.0) as i32, ceiling: reach(ZOOM_MAX).floor().max(0.0) as i32 }
    }

    fn sight(&self) -> portrait::View {
        portrait::View { x: -self.pan.0, y: -self.pan.1, zoom: self.zoom / self.scale() }
    }

    fn aim(&mut self, sight: portrait::View) {
        self.pan = (-sight.x, -sight.y);
        self.zoom = (sight.zoom * self.scale()).clamp(ZOOM_MIN, ZOOM_MAX);
        self.typed = None;
    }

    fn percent(&self, zoom: f32) -> f32 {
        zoom / self.scale() * PERCENT
    }

    fn magnify(&mut self, percent: f32) {
        self.zoom = (percent / PERCENT * self.scale()).clamp(ZOOM_MIN, ZOOM_MAX);
    }

    fn type_zoom(&mut self, typed: &str) {
        let typed = typed.replace(',', ".");

        if typed.is_empty() {
            self.typed = Some(typed);

            return;
        }

        let Some(percent) = typed.parse::<f32>().ok().filter(|percent| percent.is_finite() && *percent >= 0.0) else {
            return;
        };

        self.typed = (percent <= self.percent(ZOOM_MAX)).then_some(typed);

        if percent > 0.0 {
            self.magnify(percent);
        }
    }

    fn zoom_hint(&self) -> String {
        format!("{:.1}", self.percent(self.zoom))
    }

    fn current(&self) -> Option<&Motion> {
        self.chosen.and_then(|at| self.set.motions.get(at))
    }

    fn looping(&self) -> Loop {
        self.current().map_or(Loop::Frames, |held| held.looping)
    }

    fn modeled(&self) -> bool {
        self.current().is_some_and(|held| held.file.is_none())
    }

    fn bound(&self) -> Option<i32> {
        self.motion.as_ref().map_or(Some(0), |anim| self.looping().bound(anim))
    }

    fn limits(&self) -> (f32, Option<f32>) {
        if self.modeled() {
            return (0.0, Some(0.0));
        }

        let first = self.motion.as_ref().map_or(0, |anim| self.looping().first(anim));
        let least = (first as f32).max(0.0);

        (least, self.bound().map(|bound| (bound.max(0) as f32).max(least)))
    }

    fn clamp(&mut self) {
        let (least, most) = self.limits();

        self.frame = most.map_or(self.frame.max(least), |most| self.frame.clamp(least, most));
    }

    fn step(&mut self, by: f32) {
        let (least, most) = self.limits();
        let stepped = self.frame + by;

        self.frame = if stepped < least {
            most.unwrap_or(least)
        } else if most.is_some_and(|most| stepped > most) {
            least
        } else {
            stepped
        };
    }

    fn seated(&self) -> i32 {
        self.motion.as_ref().map_or(self.frame, |anim| self.looping().seat(anim, self.frame)).floor() as i32
    }

    fn rows(&self) -> usize {
        self.rig.as_ref().map_or(0, |rig| rig.model.alignment.len())
    }

    fn offset(&self) -> Option<usize> {
        self.placement.offset(self.rows())
    }

    fn offsets(&self) -> Vec<String> {
        let named = |row: Option<usize>| self.set.offsets.iter().find(|held| held.row == row).map(|held| held.name);
        let bare = named(None).unwrap_or(NO_OFFSET).to_owned();

        std::iter::once(bare).chain((0..self.rows()).map(|row| named(Some(row)).map_or_else(|| format!("Row {row}"), str::to_owned))).collect()
    }

    fn repose(&mut self) {
        let (Some(rig), Some(subject)) = (self.rig.as_ref(), self.subject.as_ref()) else {
            self.pose = None;

            return;
        };
        let (frame, offset) = (self.seated(), self.offset());

        if self.pose.as_ref().is_none_or(|pose| !pose.holds(rig, self.motion.as_ref(), frame, offset)) {
            self.pose = Some(Pose::new(self.style, Arc::clone(subject), self.motion.clone(), frame, offset));
        }
    }

    fn sitting(&self) -> Option<Sitting> {
        Some(Sitting { style: self.style, pose: self.pose.clone()?, plate: self.plate.clone(), view: self.sight(), tinted: self.tinted, glowing: self.glowing })
    }

    fn refresh(&mut self) {
        self.repose();

        let Some(mut sitting) = self.sitting() else {
            self.shown = None;

            return;
        };

        if self.aiming {
            self.aiming = false;
            self.aim(sitting.clone().aimed().view);
            sitting.view = self.sight();
        }

        let (scale, room) = (self.scale(), self.room);
        let backdrop = |sitting: &Sitting| sitting.backdrop(scale, room.0, room.1).as_ref().and_then(portrait::proof);
        let (backdrop, window, square) = match self.shown.take() {
            Some(shown) if shown.sitting.matches(&sitting) => {
                let still = shown.room == room && shown.sitting.view == sitting.view;

                (if still { shown.backdrop } else { backdrop(&sitting) }, shown.window, shown.square)
            }
            _ => match sitting.preview() {
                Preview::Window(image) => (backdrop(&sitting), portrait::proof(&image), None),
                Preview::Box(square) => (backdrop(&sitting), None, square),
            },
        };

        self.shown = Some(Shown { sitting, room, backdrop, window, square });
    }

    fn outline(&self, square: Option<Square>) -> Vec<(i32, i32)> {
        let grain = STAGE_GRAIN as f32;
        let seat = |x: f32, y: f32| ((x * grain).round() as i32, (y * grain).round() as i32);

        if self.style == Style::Enemy {
            let place = |x: f32, y: f32| seat((x + self.pan.0) * self.zoom, (y + self.pan.1) * self.zoom);

            return square.map_or_else(Vec::new, |square| {
                let (right, bottom) = (square.x + square.side, square.y + square.side);

                vec![place(square.x, square.y), place(right, square.y), place(right, bottom), place(square.x, bottom)]
            });
        }

        let window = self.style.window();
        let (across, down, scale) = (window.width as f32 / 2.0, window.height as f32 / 2.0, self.scale());

        self.style.outline().into_iter().map(|(x, y)| seat((x - across) * scale, (y - down) * scale)).collect()
    }

    fn deck(&self) -> Node {
        let loaded = self.rig.is_some();
        let running = loaded && self.chosen.is_some();
        let tiles = self
            .seats
            .iter()
            .map(|seat| match seat.and_then(|at| Some((at, self.set.motions.get(at)?))) {
                Some((at, held)) => {
                    let label = held.label();
                    let print = print(&label);
                    let paint = if self.chosen == Some(at) { Paint::Primary } else { Paint::Neutral };
                    let tile = Node::button(MOTIONS + at as u32, label, paint).tag("motion");

                    if print.is_empty() { tile } else { tile.tag(print) }
                }
                None => Node::space().tag("motion vacant"),
            })
            .collect();
        let grid = Node::wrap(tiles).tag(if self.seats.len() > COLUMNS * ROWS { "motions scrolls" } else { "motions" });
        let count = (self.frame.trunc() as i32).to_string();
        let most = match (self.modeled(), self.bound()) {
            (true, _) => STILL_BOUND.to_owned(),
            (false, Some(bound)) if bound <= BOUND_CEILING => bound.to_string(),
            (false, _) => UNBOUND_LABEL.to_owned(),
        };
        let frames = match running {
            true => Node::input(FRAME, count.clone()).hinted(FRAME_HINT).tag("frames"),
            false => Node::toned(count.clone(), Tone::Muted).tag("tally frames"),
        };
        let playback = Node::column(vec![
            Node::row(vec![Node::step(BACK, BACK_LABEL, running), frames, Node::step(AHEAD, AHEAD_LABEL, running)]).tag("snug"),
            Node::row(vec![Node::text(count).tag("tally"), Node::text(OVER_LABEL).tag("tally slash"), Node::text(most).tag("tally")]).tag("snug"),
        ])
        .tag("snug");
        let transport = Node::row(vec![
            Node::button(ORIENT, ORIENT_LABEL, Paint::Neutral).live(loaded).tag("orient"),
            Node::space().tag("divide"),
            playback,
            Node::space().tag("divide"),
            Node::pick(OFFSET, self.offsets(), Some(self.offset().map_or(0, |row| row + 1))).tag("offset"),
        ])
        .tag("transport");

        Node::shell(Shell::Plain, vec![grid, Node::space().tag("rule"), transport]).tag("deck")
    }

    fn strip(&self, failed: bool, made: bool, taken: bool) -> Node {
        let style = self.style;
        let seat = |percent: f32| (percent.ln() * SLIDE_STEPS).round() as i32;
        let picker = |id: u32, bare: &str, offered: Option<&str>, on: bool| match offered {
            Some(offered) => Node::pick(id, vec![bare.to_owned(), offered.to_owned()], Some(usize::from(on))).tag("fill tall"),
            None => Node::toned(bare, Tone::Muted).tag("fill idle"),
        };
        let tint = || picker(TINT, BARE_LABEL, style.tint().map(portrait::Tint::label), self.tinted);
        let mut side = Vec::new();

        if style != Style::Enemy {
            side.push(Node::row(vec![
                Node::text(ZOOM_LABEL).tag("bold"),
                Node::slider(ZOOM_SLIDE, seat(self.percent(self.zoom)), seat(self.percent(ZOOM_MIN)), seat(self.percent(ZOOM_MAX))),
                Node::input(ZOOM, self.typed.clone().unwrap_or_else(|| self.zoom_hint())).hinted(self.zoom_hint()).tag("zoom"),
                Node::text(ZOOM_UNIT),
            ]));
        }

        match style {
            Style::Enemy => {}
            Style::Deploy(_) => side.push(tint()),
            Style::Banner(_) => side.push(Node::row(vec![tint(), picker(GLOW, DARK_LABEL, style.glows().then_some(GLOW_LABEL), self.glowing)])),
        }

        let (label, paint) = match (failed, made) {
            (true, _) => (FAILURE_LABEL, Paint::Danger),
            (false, true) => (CREATED_LABEL, Paint::Success),
            (false, false) => (CREATE_LABEL, Paint::Primary),
        };

        side.push(Node::button(CREATE, label, paint).live(self.shown.is_some()).guarded(if taken { Guard::Long } else { Guard::Free }).tag("fill tall"));

        Node::row(vec![self.deck(), Node::column(side).tag("fill loose")]).tag("strip")
    }

    fn view(&self, file: &str, failed: bool, made: bool, taken: bool) -> View {
        let kind = match self.style {
            Style::Deploy(_) => "deploy",
            Style::Banner(_) => "banner",
            Style::Enemy => "enemy",
        };
        let stage = match self.shown.as_ref() {
            Some(shown) => Node::stage(STAGE, shown.backdrop.clone(), true)
                .plated(shown.window.clone())
                .shrouded(self.outline(shown.square), self.style == Style::Enemy)
                .lensed((self.style == Style::Enemy).then(|| self.lens()))
                .tag(kind),
            None => Node::column(vec![Node::text(MISSING_NOTICE)]).tag("stage-void"),
        };

        View { title: [self.name.as_str(), file].join(SEPARATOR), family: "portrait".to_owned(), body: Some(Node::column(vec![stage, self.strip(failed, made, taken)]).tag("body")), ..View::default() }
    }

    fn act(&mut self, vfs: &Vfs, action: &Action) -> bool {
        let number = |typed: &str| typed.trim().parse::<f32>().ok().filter(|value| value.is_finite());

        match action {
            Action::Pressed(id) if *id >= MOTIONS => {
                let at = (*id - MOTIONS) as usize;

                if at < self.set.motions.len() && self.chosen != Some(at) {
                    self.chosen = Some(at);
                    self.motion = motion(&self.set, at, vfs);
                }

                self.frame = 0.0;
            }
            Action::Pressed(ORIENT) => self.aiming = true,
            Action::Pressed(BACK) => self.step(-1.0),
            Action::Pressed(AHEAD) => self.step(1.0),
            Action::Typed(FRAME, typed) => match typed.trim().is_empty().then_some(0.0).or_else(|| number(typed)) {
                Some(frame) => self.frame = frame,
                None => return true,
            },
            Action::Picked(OFFSET, at) => match at.checked_sub(1) {
                None => self.placement = Placement::Bare,
                Some(row) if row < self.rows() => self.placement = Placement::Row(row),
                Some(_) => return true,
            },
            Action::Typed(ZOOM, typed) => self.type_zoom(typed),
            Action::Typed(ZOOM_SLIDE, typed) => match number(typed) {
                Some(value) => {
                    self.typed = None;
                    self.magnify((value / SLIDE_STEPS).exp());
                }
                None => return true,
            },
            Action::Dragged(STAGE, across, down) => {
                self.pan.0 += *across as f32 / self.zoom;
                self.pan.1 += *down as f32 / self.zoom;
            }
            Action::Rolled(STAGE, by) => {
                self.typed = None;
                self.zoom = (self.zoom * (*by as f32 * ZOOM_RATE).exp()).clamp(ZOOM_MIN, ZOOM_MAX);
            }
            Action::Sized(STAGE, across, down) => self.room = ((*across).min(ROOM_LIMIT), (*down).min(ROOM_LIMIT)),
            Action::Picked(TINT, at) => self.tinted = *at != 0,
            Action::Picked(GLOW, at) => self.glowing = *at != 0,
            _ => return false,
        }

        self.clamp();
        self.refresh();

        true
    }
}

pub struct Bench {
    plan: Plan,
    held: Option<Vec<u8>>,
    lettering: Option<Lettering>,
    sprite: Option<Sprite>,
    owned: bool,
    making: bool,
    asked: bool,
    made: bool,
    failed: bool,
    flash: u32,
}

pub fn panel(plan: Plan, lettering: Option<Lettering>, sprite: Option<Sprite>, vfs: &Vfs) -> Box<dyn Panel> {
    let mut bench = Bench { plan, held: None, lettering, sprite, owned: false, making: false, asked: false, made: false, failed: false, flash: 0 };

    bench.refresh(vfs);

    Box::new(bench)
}

impl Bench {
    fn refresh(&mut self, vfs: &Vfs) {
        let owned = mod_copy(&self.plan, vfs);

        self.owned = owned.is_some();
        self.held = owned.or_else(|| self.plan.game.clone()).and_then(|path| vfs.read(&path).ok()).map(|bytes| bytes.to_vec());
    }

    fn lettered(&self, held: &Lettering) -> View {
        let (label, paint) = match (self.failed, self.asked, self.made) {
            (true, _, _) => (FAILURE_LABEL, Paint::Danger),
            (false, true, _) => (CONFIRM_LABEL, Paint::Danger),
            (false, false, true) => (GENERATED_LABEL, Paint::Success),
            (false, false, false) => (GENERATE_LABEL, Paint::Primary),
        };
        let generate = Node::button(GENERATE, label, paint).live(held.shown.is_some()).guarded(if self.owned && !self.asked { Guard::Long } else { Guard::Free }).tag("fill tall");
        let stage = Node::shell(Shell::Muted, held.shown.iter().map(|bytes| Node::picture(bytes.clone()).tag("plate")).collect()).tag("stand");

        View {
            title: held.title(&self.plan.file),
            family: "nameplate".to_owned(),
            body: Some(Node::column(vec![stage, Node::input(WORDS, held.text.clone()).hinted(INPUT_HINT).submits(SUBMIT).tag("tall"), generate]).tag("body")),
            ..View::default()
        }
    }

    fn create(&mut self, vfs: &Vfs) {
        let plan = &self.plan;
        let shot = self.sprite.as_ref().and_then(Sprite::sitting).and_then(|sitting| sitting.finish());
        let placed = shot.and_then(|bytes| portrait::save_through(vfs, Some(&plan.target_mod), &plan.file, plan.game.as_deref(), &bytes));

        if placed.is_none() {
            warn!(file = plan.file, "The icon could not be created from the sprite");
        }

        self.failed = placed.is_none();
        self.made = placed.is_some();

        if let Some(placed) = placed {
            portrait::index(vfs, &plan.target_mod, &placed);
        }

        self.refresh(vfs);
    }

    fn generate(&mut self, vfs: &Vfs) {
        let plan = &self.plan;
        let placed = self.lettering.as_ref().and_then(|held| {
            let lone = nameplate::lone(vfs, held.kind, &plan.file);

            nameplate::save_through(vfs, Some(&plan.target_mod), &plan.file, plan.game.as_deref(), held.shown.as_deref()?, lone)
        });

        if placed.is_none() {
            warn!(file = plan.file, "The nameplate could not be created from the text");
        }

        self.asked = false;
        self.failed = placed.is_none();
        self.made = placed.is_some();

        if let Some(placed) = placed {
            nameplate::index(vfs, &plan.target_mod, &placed);
        }

        self.refresh(vfs);
    }
}

impl Panel for Bench {
    fn view(&self) -> View {
        let plan = &self.plan;
        let upload = Node::upload(UPLOAD, UPLOAD_LABEL, PNG_ACCEPT).guarded(if self.owned { Guard::Long } else { Guard::Free }).tag("big fill");
        let sync = match plan.game.is_some() {
            true => Node::sync().tag("fill"),
            false => Node::button(IDLE, SYNC_LABEL, Paint::Danger).live(false).tag("big fill"),
        };
        let surface = match self.held.as_ref().filter(|bytes| bytes.starts_with(&PNG_SIGNATURE)) {
            Some(bytes) => Node::picture(bytes.clone()).tag("fit"),
            None => Node::missing(MISSING_LABEL).tag("notice"),
        };
        let maker = match (&self.sprite, &self.lettering) {
            (Some(_), _) => Some(SPRITE_HEADING),
            (None, Some(_)) => Some(TEXT_HEADING),
            (None, None) => None,
        };
        let mut body = vec![Node::row(vec![upload, sync])];

        body.extend(maker.map(|label| Node::button(OPEN, label, Paint::Primary).tag("big fill")));
        body.push(Node::card(vec![surface]).tag("frame"));

        let over = match (self.making, &self.sprite, &self.lettering) {
            (true, Some(sprite), _) => Some(Box::new(sprite.view(&plan.file, self.failed, self.made, self.owned))),
            (true, None, Some(held)) => Some(Box::new(self.lettered(held))),
            _ => None,
        };

        View {
            title: plan.label.clone(),
            family: "artwork".to_owned(),
            failed: self.failed && !self.making,
            body: Some(Node::column(body).tag("body")),
            over,
            shut: Some(SHUT),
            lapse: self.lit().then_some(self.flash),
        }
    }

    fn act(&mut self, vfs: &Vfs, action: Action) {
        if action == Action::Lapsed {
            self.asked = false;
            self.made = false;
            self.failed = false;

            return;
        }

        let before = (self.asked, self.made, self.failed);
        let fresh = matches!(action, Action::Pressed(CREATE | GENERATE | SUBMIT) | Action::Given(..));

        self.handle(vfs, action);

        if self.lit() && (fresh || before != (self.asked, self.made, self.failed)) {
            self.flash = self.flash.wrapping_add(1);
        }
    }

    fn restore(&mut self, vfs: &Vfs) -> bool {
        self.failed = !restored(&self.plan, vfs);
        self.flash = self.flash.wrapping_add(1);
        self.refresh(vfs);

        !self.failed
    }
}

impl Bench {
    fn lit(&self) -> bool {
        self.asked || self.made || self.failed
    }

    fn handle(&mut self, vfs: &Vfs, action: Action) {
        match action {
            Action::Pressed(OPEN) => {
                self.making = true;
                self.asked = false;
                self.made = false;
                self.failed = false;

                match (self.sprite.as_mut(), self.lettering.as_mut()) {
                    (Some(sprite), _) => sprite.begin(vfs),
                    (None, Some(held)) => held.begin(),
                    (None, None) => self.making = false,
                }

                return;
            }
            Action::Pressed(SHUT) => {
                self.making = false;
                self.asked = false;
                self.made = false;
                self.failed = false;

                if let Some(sprite) = self.sprite.as_mut() {
                    sprite.clear();
                }

                return;
            }
            _ => {}
        }

        if self.making && self.sprite.as_mut().is_some_and(|sprite| sprite.act(vfs, &action)) {
            return;
        }

        let bytes = match (action, self.lettering.as_mut().filter(|_| self.making)) {
            (Action::Given(UPLOAD, bytes), _) => bytes,
            (Action::Pressed(CREATE), _) if self.making => return self.create(vfs),
            (Action::Typed(WORDS, typed), Some(held)) => {
                held.write(&typed);
                self.asked = false;
                self.made = false;
                self.failed = false;

                return;
            }
            (Action::Pressed(SUBMIT), Some(held)) if held.shown.is_none() => return,
            (Action::Pressed(SUBMIT), Some(_)) if self.owned && !self.asked => {
                self.asked = true;
                self.made = false;
                self.failed = false;

                return;
            }
            (Action::Pressed(GENERATE | SUBMIT), Some(_)) => return self.generate(vfs),
            _ => return,
        };

        if !bytes.starts_with(&PNG_SIGNATURE) {
            warn!(file = self.plan.file, "Image editor refused an upload that is not a PNG");
            self.failed = true;

            return;
        }

        self.failed = put(&self.plan, &bytes, vfs).is_none();
        self.refresh(vfs);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::systems::editor::panel::Piece;

    use super::*;

    fn set(files: &[(Option<usize>, bool)]) -> MotionSet {
        let rig = Arc::new(Rigging { id: "rig".to_owned(), png: Source::disk("rig.png"), cut: Source::disk("rig.imgcut"), model: Source::disk("rig.mamodel") });
        let motions = files
            .iter()
            .enumerate()
            .map(|(at, (slot, filed))| Motion { name: Some(format!("Motion {at}")), slot: *slot, role: None, looping: Loop::Frames, rig: Arc::clone(&rig), file: filed.then(|| Source::disk(format!("{at}.maanim"))), combat: None })
            .collect();

        MotionSet { name: "rig".to_owned(), motions, offsets: Vec::new() }
    }

    fn bench(owned: bool) -> Bench {
        let plan = plan("Plate".to_owned(), "plate.png".to_owned(), Some(PathBuf::from("game/plate.png")), "probe".to_owned());
        let lettering = Lettering { kind: Kind::Map, name: "First".to_owned(), text: String::new(), shown: None };

        Bench { plan, held: None, lettering: Some(lettering), sprite: None, owned, making: false, asked: false, made: false, failed: false, flash: 0 }
    }

    fn generate(view: &View) -> (String, Guard) {
        let Some(Piece::Column(items)) = view.over.as_ref().and_then(|over| over.body.as_ref()).map(|body| &body.piece) else {
            panic!("the maker has a body");
        };

        items
            .iter()
            .find_map(|node| match &node.piece {
                Piece::Button { label, guard, .. } => Some((label.clone(), *guard)),
                _ => None,
            })
            .expect("the maker has its button")
    }

    #[test]
    fn only_a_png_passes_for_an_image() {
        assert!(b"\x89PNG\r\n\x1a\n\0\0".starts_with(&PNG_SIGNATURE));
        assert!(!b"GIF89a".starts_with(&PNG_SIGNATURE));
    }

    // The grid is the apps' own: the four poses in their slots, the model last in its row, strays in the first gap.
    #[test]
    fn motions_sit_where_the_apps_put_them() {
        let usual = set(&[(Some(0), true), (Some(1), true), (Some(2), true), (Some(3), true), (Some(7), false)]);

        assert_eq!(seats(&usual), vec![Some(0), Some(1), Some(2), Some(3), None, None, None, Some(4)]);

        let crowded = set(&[(Some(0), true), (None, true), (Some(7), false), (Some(7), false)]);

        assert_eq!(seats(&crowded), vec![Some(0), Some(1), None, None, None, None, None, Some(2), None, None, None, Some(3)]);
    }

    // The slider, the box and the wheel all drive one zoom, so each has to show what the others did.
    #[test]
    fn the_zoom_slider_and_box_agree() {
        let mut sprite = Sprite::fresh(Style::Banner(1), String::new(), set(&[(Some(7), false)]));
        let near = |sprite: &Sprite, percent: f32| (sprite.percent(sprite.zoom) - percent).abs() < 0.01;
        let shown = |sprite: &Sprite| sprite.typed.clone().unwrap_or_else(|| sprite.zoom_hint());

        sprite.type_zoom("62,5");
        assert!(near(&sprite, 62.5));
        assert_eq!(shown(&sprite), "62.5");

        sprite.type_zoom("62.5x");
        assert_eq!(shown(&sprite), "62.5");

        sprite.type_zoom("");
        assert!(near(&sprite, 62.5), "clearing the box moved the zoom");

        sprite.type_zoom("99999");
        assert_eq!(shown(&sprite), "500.0");
    }

    // A banner is drawn at twice its size, so its outline is too, measured from the middle of the stage.
    #[test]
    fn the_shroud_follows_the_plate() {
        let sprite = Sprite::fresh(Style::Banner(0), String::new(), set(&[(Some(7), false)]));
        let window = Style::Banner(0).window();
        let (across, down) = (window.width as i32 * STAGE_GRAIN, window.height as i32 * STAGE_GRAIN);
        let corners = sprite.outline(None);

        assert_eq!(corners.len(), 6);
        assert_eq!(corners[0], (-across, -down));
        assert_eq!(corners[1], (across, -down));
        assert_eq!(corners[5], (-across, down));
    }

    // Enter on a plate the mod already holds asks first, the way a click on the button does.
    #[test]
    fn enter_asks_before_writing_over_a_plate() {
        let vfs = Vfs::with_priority(&[]);
        let mut held = bench(true);

        held.act(&vfs, Action::Pressed(OPEN));
        assert_eq!(generate(&held.view()), (GENERATE_LABEL.to_owned(), Guard::Long));

        held.act(&vfs, Action::Pressed(SUBMIT));
        assert_eq!(generate(&held.view()), (CONFIRM_LABEL.to_owned(), Guard::Free));

        held.act(&vfs, Action::Typed(WORDS, "Second".to_owned()));
        assert_eq!(generate(&held.view()), (GENERATE_LABEL.to_owned(), Guard::Long));
    }

    // The ask is a flash: it carries a stamp for the front end's timer and goes back to idle when that lapses.
    #[test]
    fn an_ask_lapses_back_to_idle() {
        let vfs = Vfs::with_priority(&[]);
        let mut held = bench(true);

        held.act(&vfs, Action::Pressed(OPEN));
        assert_eq!(held.view().lapse, None);

        held.act(&vfs, Action::Pressed(SUBMIT));
        let first = held.view().lapse;
        assert!(first.is_some());

        held.act(&vfs, Action::Lapsed);
        assert_eq!(held.view().lapse, None);
        assert_eq!(generate(&held.view()), (GENERATE_LABEL.to_owned(), Guard::Long));

        // asking again is a new flash, so an old timer cannot end it early
        held.act(&vfs, Action::Pressed(SUBMIT));
        assert_ne!(held.view().lapse, first);
    }
}
