use std::ops::RangeInclusive;
use std::sync::Arc;

use iced::widget::{container, shader, stack, text, Space};
use iced::{mouse, wgpu, Element, Event, Length, Point, Rectangle, Size, Task, Vector};
use image::{imageops, RgbaImage};

use codex::graphics::animate::FrameData;
use codex::graphics::rig::Animation;

use foundry::systems::animation::MotionSet;
use foundry::systems::editor::portrait::{self, Plate, Pose, Preview, Sitting, Square, Style, Subject, Tint, View};

use crate::app::state::AnimState;
use crate::widget::{cpu, smooth_scroll};

use super::pipeline::{Painted, Pipeline};
use super::{canvas, controls, data, frame_border, overlay, MISSING_FILES_NOTICE, ZOOM_SCROLL_STRENGTH};

const DEPLOY_SCALE: f32 = 3.0;
const BANNER_SCALE: f32 = 2.0;
const ENEMY_SPAN: f32 = 220.0;
const PERCENT: f32 = 100.0;

pub struct State {
    serial: u64,
    style: Style,
    data: data::State,
    canvas: canvas::State,
    controls: controls::State,
    look: AnimState,
    plate: Option<Arc<Plate>>,
    rest: Option<Arc<Animation>>,
    subject: Option<Arc<Subject>>,
    pose: Option<Pose>,
    shown: Option<Drawn>,
    tinted: bool,
    glowing: bool,
    zoom_input: Option<String>,
    loaded: bool,
    aiming: bool,
    busy: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    Canvas(canvas::Message),
    Controls(controls::Message),
    Loaded(Loaded),
    Drawn(Drawn),
    Tinted(bool),
    Glowing(bool),
    ZoomSlid(f32),
    ZoomTyped(String),
    Tick,
}

#[derive(Clone)]
pub struct Loaded {
    serial: u64,
    rig: Option<data::PreloadResult>,
    plate: Option<Arc<Plate>>,
    rest: Option<Arc<Animation>>,
}

impl std::fmt::Debug for Loaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loaded").field("rig", &self.rig.is_some()).field("plate", &self.plate.is_some()).finish()
    }
}

#[derive(Clone)]
pub struct Drawn {
    serial: u64,
    sitting: Sitting,
    aimed: bool,
    window: Option<Arc<RgbaImage>>,
    square: Option<Square>,
}

impl std::fmt::Debug for Drawn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Drawn").field("style", &self.sitting.style).field("aimed", &self.aimed).field("square", &self.square).finish()
    }
}

impl Drawn {
    fn of(serial: u64, sitting: Sitting, aimed: bool, scale: f32) -> Self {
        let sitting = if aimed { sitting.aimed() } else { sitting };

        let (window, square) = match sitting.preview() {
            Preview::Window(image) if cpu::software() => {
                let (width, height) = image.dimensions();

                (Some(Arc::new(imageops::resize(&image, width * scale as u32, height * scale as u32, imageops::FilterType::Nearest))), None)
            }
            Preview::Window(image) => (Some(Arc::new(image)), None),
            Preview::Box(square) => (None, square),
        };

        Self { serial, sitting, aimed, window, square }
    }
}

impl State {
    pub fn open(serial: u64, style: Style, key: &str, set: MotionSet) -> (Self, Task<Message>) {
        let mut state = Self {
            serial,
            style,
            data: data::State::default(),
            canvas: canvas::State { is_playing: false, ..canvas::State::default() },
            controls: controls::State::locked(),
            look: AnimState::default(),
            plate: None,
            rest: None,
            subject: None,
            pose: None,
            shown: None,
            tinted: true,
            glowing: true,
            zoom_input: None,
            loaded: false,
            aiming: true,
            busy: false,
        };

        let task = state.load(key, set);

        (state, task)
    }

    pub fn turn(&mut self, serial: u64, style: Style, key: &str, set: MotionSet, related: bool) -> Task<Message> {
        self.serial = serial;
        self.style = style;
        self.plate = None;
        self.rest = None;
        self.subject = None;
        self.pose = None;
        self.tinted |= !related;
        self.glowing |= !related;
        self.loaded = false;
        self.aiming = true;

        self.load(key, set)
    }

    fn load(&mut self, key: &str, set: MotionSet) -> Task<Message> {
        let (serial, style) = (self.serial, self.style);
        let resting = portrait::resting(&set);
        let request = self.data.preload_request(key, move || set);

        let load = move || Loaded {
            serial,
            rig: request.map(data::PreloadRequest::run),
            plate: Plate::load(style).map(Arc::new),
            rest: resting.and_then(|source| Animation::parse(&source.read().ok()?).ok()).map(Arc::new),
        };

        Task::perform(smol::unblock(load), Message::Loaded)
    }

    fn scale(&self) -> f32 {
        match self.style {
            Style::Deploy(_) => DEPLOY_SCALE,
            Style::Banner(_) => BANNER_SCALE,
            Style::Enemy => ENEMY_SPAN / self.style.size().0 as f32,
        }
    }

    fn view(&self) -> View {
        View { x: -self.canvas.pan.x, y: -self.canvas.pan.y, zoom: self.canvas.zoom / self.scale() }
    }

    fn aim(&mut self, view: View) {
        self.canvas.pan = Vector::new(-view.x, -view.y);
        self.canvas.zoom = (view.zoom * self.scale()).clamp(canvas::ZOOM_MIN, canvas::ZOOM_MAX);
        self.zoom_input = None;
    }

    fn percent(&self, zoom: f32) -> f32 {
        zoom / self.scale() * PERCENT
    }

    fn magnify(&mut self, percent: f32) {
        self.canvas.zoom = (percent / PERCENT * self.scale()).clamp(canvas::ZOOM_MIN, canvas::ZOOM_MAX);
    }

    fn type_zoom(&mut self, typed: String) {
        let typed = typed.replace(',', ".");

        if typed.is_empty() {
            self.zoom_input = Some(typed);

            return;
        }

        let Some(percent) = typed.parse::<f32>().ok().filter(|percent| percent.is_finite() && *percent >= 0.0) else {
            return;
        };

        self.zoom_input = (percent <= self.percent(canvas::ZOOM_MAX)).then_some(typed);

        if percent > 0.0 {
            self.magnify(percent);
        }
    }

    pub fn zoom_travel(&self) -> RangeInclusive<f32> {
        self.percent(canvas::ZOOM_MIN).ln()..=self.percent(canvas::ZOOM_MAX).ln()
    }

    pub fn zoom_seat(&self) -> f32 {
        self.percent(self.canvas.zoom).ln()
    }

    pub fn zoom_hint(&self) -> String {
        format!("{:.1}", self.percent(self.canvas.zoom))
    }

    pub fn zoom_text(&self) -> String {
        self.zoom_input.clone().unwrap_or_else(|| self.zoom_hint())
    }

    fn repose(&mut self) {
        if !self.loaded {
            return;
        }

        let Some(rig) = self.data.held_unit.as_ref() else {
            self.subject = None;
            self.pose = None;
            self.shown = None;

            return;
        };

        let subject = match self.subject.take().filter(|subject| subject.shows(rig)) {
            Some(subject) => subject,
            None => Arc::new(Subject::new(Arc::clone(rig), self.rest.clone())),
        };

        let motion = self.data.current_anim.as_ref();
        let frame = self.data.playback_frame(self.canvas.current_frame).floor() as i32;
        let offset = self.data.offset();

        if self.pose.as_ref().is_none_or(|pose| !pose.holds(rig, motion, frame, offset)) {
            self.pose = Some(Pose::new(self.style, Arc::clone(&subject), motion.cloned(), frame, offset));
        }

        self.subject = Some(subject);
    }

    pub fn sitting(&self) -> Option<Sitting> {
        Some(Sitting { style: self.style, pose: self.pose.clone()?, plate: self.plate.clone(), view: self.view(), tinted: self.tinted, glowing: self.glowing })
    }

    pub fn style(&self) -> Style {
        self.style
    }

    pub fn tint(&self) -> Option<Tint> {
        self.style.tint().filter(|_| self.tinted)
    }

    pub fn glowing(&self) -> bool {
        self.style.glows() && self.glowing
    }

    pub fn ready(&self) -> bool {
        self.pose.is_some() && self.shown.as_ref().is_some_and(|shown| shown.serial == self.serial)
    }

    pub fn settling(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.serial != self.serial)
    }

    pub fn holding(&self) -> bool {
        self.controls.holding()
    }

    fn refresh(&mut self) -> Task<Message> {
        self.repose();

        let Some(sitting) = self.sitting().filter(|_| !self.busy) else {
            return Task::none();
        };

        if !self.aiming && self.shown.as_ref().is_some_and(|shown| shown.sitting.matches(&sitting)) {
            return Task::none();
        }

        self.busy = true;

        let (serial, aiming, scale) = (self.serial, self.aiming, self.scale());

        Task::perform(smol::unblock(move || Drawn::of(serial, sitting, aiming, scale)), Message::Drawn)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Canvas(msg) => {
                if matches!(msg, canvas::Message::Zoomed(_)) {
                    self.zoom_input = None;
                }

                self.canvas.update(msg, &self.data);
            }
            Message::ZoomSlid(seat) => {
                self.zoom_input = None;
                self.magnify(seat.exp());
            }
            Message::ZoomTyped(typed) => self.type_zoom(typed),
            Message::Controls(controls::Message::ResetPan) => self.aiming = true,
            Message::Controls(controls::Message::TogglePlay | controls::Message::OpenExport) => {}
            Message::Controls(msg) => {
                self.controls.update(msg, &mut self.canvas, &mut self.data, &mut self.look);
                controls::clamp_frame(&mut self.canvas, &self.data);
            }
            Message::Tinted(tinted) => self.tinted = tinted,
            Message::Glowing(glowing) => self.glowing = glowing,
            Message::Tick => self.controls.tick(&mut self.canvas, &self.data),
            Message::Loaded(loaded) if loaded.serial != self.serial => {}
            Message::Loaded(loaded) => {
                if let Some(rig) = loaded.rig {
                    self.data.apply_preload(rig);
                }

                self.plate = loaded.plate;
                self.rest = loaded.rest;
                self.loaded = true;
                controls::clamp_frame(&mut self.canvas, &self.data);
            }
            Message::Drawn(drawn) => {
                self.busy = false;

                let current = drawn.serial == self.serial;

                if current && drawn.aimed && self.aiming {
                    self.aiming = false;
                    self.aim(drawn.sitting.view);
                }

                if current && self.pose.is_some() {
                    self.shown = Some(drawn);
                }
            }
        }

        self.refresh()
    }

    fn corners(&self, shown: &Drawn) -> Option<Vec<Point>> {
        if self.style == Style::Enemy {
            let square = shown.square?;
            let seat = |x: f32, y: f32| Point::new((x + self.canvas.pan.x) * self.canvas.zoom, (y + self.canvas.pan.y) * self.canvas.zoom);

            return Some(vec![
                seat(square.x, square.y),
                seat(square.x + square.side, square.y),
                seat(square.x + square.side, square.y + square.side),
                seat(square.x, square.y + square.side),
            ]);
        }

        let window = self.style.window();
        let (across, down) = (window.width as f32 / 2.0, window.height as f32 / 2.0);

        Some(self.style.outline().into_iter().map(|(x, y)| Point::new((x - across) * self.scale(), (y - down) * self.scale())).collect())
    }

    fn still(&self, shown: &Drawn) -> Still {
        let view = match self.style {
            Style::Enemy => self.view(),
            Style::Deploy(_) | Style::Banner(_) => shown.sitting.view,
        };

        let window = self.style.window();
        let seat = Size::new(window.width as f32 * self.scale(), window.height as f32 * self.scale());

        Still {
            scene: canvas::Scene {
                image: shown.sitting.pose.sheet().cloned(),
                parts: shown.sitting.pose.parts().iter().cloned().map(Painted::plain).collect(),
                pan: Vector::new(-view.x, -view.y),
                zoom: view.zoom * self.scale(),
            },
            plate: shown.window.as_ref().map(|image| mounted(image, seat)),
        }
    }

    pub fn stage_view(&self) -> Element<'_, Message> {
        stack![self.scene_view(), frame_border()].into()
    }

    fn scene_view(&self) -> Element<'_, Message> {
        if self.loaded && self.pose.is_none() {
            return container(text(MISSING_FILES_NOTICE))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into();
        }

        let Some(shown) = self.shown.as_ref() else {
            return Space::new().width(Length::Fill).height(Length::Fill).into();
        };

        let viewport: Element<'_, canvas::Message> =
            cpu::shader(Booth { viewport: self.canvas.viewport(&self.data, None, None), state: self, shown });

        let stage = stack![smooth_scroll(viewport.map(Message::Canvas)).strength(ZOOM_SCROLL_STRENGTH)];
        let edge = (self.style == Style::Enemy).then(overlay::outline_color);

        match self.corners(shown) {
            Some(corners) => stage.push(overlay::shroud(corners, edge)).into(),
            None => stage.into(),
        }
    }

    pub fn controls_view(&self) -> Element<'_, Message> {
        self.controls.view(&self.canvas, &self.data, &self.look, &[]).map(Message::Controls)
    }
}

struct Booth<'a> {
    viewport: canvas::Viewport<'a>,
    state: &'a State,
    shown: &'a Drawn,
}

impl shader::Program<canvas::Message> for Booth<'_> {
    type State = canvas::Interaction;
    type Primitive = Still;

    fn update(
        &self,
        interaction: &mut canvas::Interaction,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<shader::Action<canvas::Message>> {
        self.viewport.update(interaction, event, bounds, cursor)
    }

    fn draw(&self, _interaction: &canvas::Interaction, _cursor: mouse::Cursor, _bounds: Rectangle) -> Still {
        self.state.still(self.shown)
    }

    fn mouse_interaction(&self, interaction: &canvas::Interaction, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        self.viewport.mouse_interaction(interaction, bounds, cursor)
    }
}

fn mounted(image: &Arc<RgbaImage>, seat: Size) -> canvas::Scene {
    let (across, down) = (seat.width / 2.0, seat.height / 2.0);

    let quad = FrameData {
        vertices: [-across, -down, -across, down, across, -down, across, down],
        uvs: [0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0],
        opacity: 1.0,
        ..FrameData::default()
    };

    canvas::Scene { image: Some(Arc::clone(image)), parts: vec![Painted::plain(quad)], pan: Vector::ZERO, zoom: 1.0 }
}

#[derive(Debug)]
pub(super) struct Still {
    pub(super) scene: canvas::Scene,
    pub(super) plate: Option<canvas::Scene>,
}

pub struct Pair {
    sprites: Pipeline,
    plate: Pipeline,
}

impl shader::Pipeline for Pair {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let sprites = Pipeline::create(device, format);
        let plate = sprites.crisp_sibling(device);

        Self { sprites, plate }
    }
}

impl shader::Primitive for Still {
    type Pipeline = Pair;

    fn prepare(&self, pair: &mut Pair, device: &wgpu::Device, queue: &wgpu::Queue, bounds: &Rectangle, viewport: &shader::Viewport) {
        self.scene.prepare(&mut pair.sprites, device, queue, bounds, viewport);

        match self.plate.as_ref() {
            Some(plate) => plate.prepare(&mut pair.plate, device, queue, bounds, viewport),
            None => pair.plate.batches.clear(),
        }
    }

    fn render(&self, pair: &Pair, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip_bounds: &Rectangle<u32>) {
        self.scene.render(&pair.sprites, encoder, target, clip_bounds);

        if let Some(plate) = self.plate.as_ref() {
            plate.render(&pair.plate, encoder, target, clip_bounds);
        }
    }
}

#[cfg(test)]
mod tests {
    use codex::graphics::rig::{Model, Rig, SpriteSheet};

    use super::*;

    // Flicking through units leaves older loads in flight, and one landing late must not dress the unit now on show.
    #[test]
    fn a_late_load_never_lands_on_the_next_unit() {
        let loaded = |serial: u64| Message::Loaded(Loaded { serial, rig: None, plate: None, rest: None });
        let (mut state, _) = State::open(1, Style::Deploy(0), "first", MotionSet::default());
        let _ = state.turn(2, Style::Deploy(1), "second", MotionSet::default(), false);

        let _ = state.update(loaded(1));
        assert!(!state.loaded);

        let _ = state.update(loaded(2));
        assert!(state.loaded);
    }

    // Switching units used to blank the stage until the next one was drawn.
    #[test]
    fn the_last_picture_stays_until_the_next_one_is_drawn() {
        let rig = || Some(Arc::new(Rig { model: Model::default(), sheet: SpriteSheet::default() }));
        let loaded = |serial: u64| Message::Loaded(Loaded { serial, rig: None, plate: None, rest: None });
        let drawn = |state: &State| {
            Message::Drawn(Drawn { serial: state.serial, sitting: state.sitting().unwrap(), aimed: true, window: None, square: None })
        };
        let seen = |state: &State| state.shown.as_ref().map(|shown| shown.serial);

        let (mut state, _) = State::open(1, Style::Deploy(0), "first", MotionSet::default());
        state.data.held_unit = rig();
        let _ = state.update(loaded(1));
        let _ = state.update(drawn(&state));
        assert!(state.ready());

        let _ = state.turn(2, Style::Deploy(1), "second", MotionSet::default(), true);
        state.data.held_unit = rig();
        let _ = state.update(Message::Tick);
        assert_eq!((seen(&state), state.ready(), state.settling()), (Some(1), false, true));

        let _ = state.update(loaded(2));
        assert_eq!((seen(&state), state.ready(), state.settling()), (Some(1), false, true));

        let _ = state.update(drawn(&state));
        assert_eq!((seen(&state), state.ready(), state.settling()), (Some(2), true, false));

        // A unit with nothing to draw has to say so, not keep wearing the last one.
        let _ = state.turn(3, Style::Deploy(0), "third", MotionSet::default(), false);
        let _ = state.update(loaded(3));
        assert_eq!((seen(&state), state.ready(), state.settling()), (None, false, false));
    }

    // The slider, the input and the wheel all drive one zoom, so each has to show what the others did.
    #[test]
    fn the_zoom_slider_and_input_agree() {
        let (mut state, _) = State::open(1, Style::Banner(1), "first", MotionSet::default());
        let near = |state: &State, percent: f32| (state.zoom_seat().exp() - percent).abs() < 0.01;

        let _ = state.update(Message::ZoomTyped("62,5".to_owned()));
        assert!(near(&state, 62.5));
        assert_eq!(state.zoom_text(), "62.5");

        let _ = state.update(Message::ZoomTyped("62.5x".to_owned()));
        assert_eq!(state.zoom_text(), "62.5");

        let _ = state.update(Message::ZoomSlid(80.0_f32.ln()));
        assert!(near(&state, 80.0));
        assert_eq!(state.zoom_text(), "80.0");

        let _ = state.update(Message::ZoomTyped(String::new()));
        assert!(near(&state, 80.0), "clearing the box moved the zoom");

        let _ = state.update(Message::ZoomTyped("99999".to_owned()));
        assert_eq!(state.zoom_text(), "500.0");
        assert!(state.zoom_travel().contains(&state.zoom_seat()));
    }

    // A choice holds while the forms of one unit are gone through, and the next unit starts over.
    #[test]
    fn a_choice_lasts_as_long_as_the_unit() {
        let (mut state, _) = State::open(1, Style::Banner(2), "first", MotionSet::default());
        let _ = state.update(Message::Tinted(false));
        let _ = state.update(Message::Glowing(false));

        let _ = state.turn(2, Style::Banner(3), "second", MotionSet::default(), true);
        assert_eq!((state.tint(), state.glowing()), (None, false));

        let _ = state.turn(3, Style::Banner(3), "third", MotionSet::default(), false);
        assert_eq!((state.tint(), state.glowing()), (Some(Tint::Red), true));
    }
}
