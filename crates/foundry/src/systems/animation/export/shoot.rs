use codex::graphics::animate::resolve_frame;
use codex::graphics::rig::{Animation, BoundingBox, Rig};

use crate::domains::settings::AnimSettings;
use crate::systems::animation::collision::Combatant;
use crate::systems::animation::overlay::{self, Marking, Pose, View};
use crate::systems::animation::{paint, Loop, Role};
use crate::systems::combat::Bodies;

use super::process::calculate_export_time;
use super::{ExportMode, FrameTiming, ShowcaseLengths, BACKGROUND};

const CLEAR: [u8; 4] = [0; 4];
const CULL_SCALE: f32 = 100.0;

#[derive(Default)]
pub struct Showcase {
    pub walk: Option<(Animation, Loop)>,
    pub idle: Option<(Animation, Loop)>,
    pub attack: Option<(Animation, Loop)>,
    pub kb: Option<(Animation, Loop)>,
}

impl Showcase {
    pub fn get(&self, role: Role) -> Option<(&Animation, Loop)> {
        let shown = match role {
            Role::Walk => &self.walk,
            Role::Idle => &self.idle,
            Role::Attack => &self.attack,
            Role::Knockback => &self.kb,
        };

        shown.as_ref().map(|(anim, looping)| (anim, *looping))
    }

    fn shown(&self) -> impl Iterator<Item = &Animation> {
        [&self.walk, &self.idle, &self.attack, &self.kb].into_iter().filter_map(|held| held.as_ref().map(|(anim, _)| anim))
    }
}

pub struct Marks<'a> {
    pub show: &'a AnimSettings,
    pub targets: Bodies,
    pub combat: Option<&'a Combatant>,
}

pub struct Shoot<'a> {
    pub rig: &'a Rig,
    pub animation: Option<&'a Animation>,
    pub looping: Loop,
    pub showcase: Option<&'a Showcase>,
    pub offset: Option<usize>,
    pub timing: &'a FrameTiming,
    pub lengths: ShowcaseLengths,
    pub region: (f32, f32),
    pub zoom: f32,
    pub width: u32,
    pub height: u32,
    pub background: bool,
    pub marks: Option<Marks<'a>>,
}

impl Shoot<'_> {
    pub fn length(&self) -> i32 {
        (self.timing.frame_end - self.timing.frame_start).abs() + 1
    }

    pub fn reach(&self) -> Option<BoundingBox> {
        let marks = self.marks.as_ref()?;

        if !(marks.show.show_world || (marks.show.show_combat && marks.combat.is_some())) {
            return None;
        }

        let anims: Vec<&Animation> = match self.staged() {
            Some(motions) => motions.shown().collect(),
            None => self.animation.into_iter().collect(),
        };

        self.rig.calculate_bounds(&anims, marks.show.bounds_cull as f32 / CULL_SCALE, None, self.offset)
    }

    fn staged(&self) -> Option<&Showcase> {
        self.showcase.filter(|_| self.timing.mode == ExportMode::Showcase)
    }

    fn seat(&self, progress: i32) -> (Option<&Animation>, f32, bool) {
        match self.staged() {
            Some(motions) => {
                let (role, time) = self.lengths.segment(progress);
                let shown = motions.get(role);
                let at = shown.map_or(0.0, |(anim, looping)| calculate_export_time(self.timing, Some(anim), looping, time, progress));

                (shown.map(|(anim, _)| anim), at, role == Role::Attack)
            }
            None => {
                let attacking = self.marks.as_ref().and_then(|marks| marks.combat).is_some_and(|combatant| combatant.attacking);

                (self.animation, calculate_export_time(self.timing, self.animation, self.looping, 0.0, progress), attacking)
            }
        }
    }

    pub fn frame(&self, progress: i32, reach: Option<BoundingBox>) -> Vec<u8> {
        let (animation, time, attacking) = self.seat(progress);
        let frame = time.floor() as i32;
        let mut parts = resolve_frame(self.rig, animation, frame, self.offset);

        paint::flatten_glow(&mut parts);

        let sheet = self.rig.sheet.image_data.as_deref();
        let background = if self.background { BACKGROUND } else { CLEAR };
        let (width, height) = (self.width as f32, self.height as f32);
        let Some(marks) = self.marks.as_ref() else {
            let view_proj = paint::export_view_proj(width, height, self.region.0, self.region.1, self.zoom);

            return paint::render_parts(sheet, &parts, &view_proj, background, self.width, self.height);
        };
        let view = View::exported(width, height, self.region.0, self.region.1, self.zoom);
        let period = animation
            .filter(|_| self.staged().is_none() && self.timing.frame_start <= self.timing.frame_end)
            .map(|anim| self.looping.period(anim))
            .filter(|period| self.timing.frame_start + progress >= *period);
        let pose = Pose { rig: self.rig, anim: animation, frame, offset: self.offset, frames: &parts };
        let shapes = overlay::marked(&pose, &view, &Marking { show: marks.show, targets: marks.targets, combat: marks.combat, attacking, reach, period, played: time });

        overlay::render(sheet, &parts, &view, &shapes, background, self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // an export with no debug marks must hand the encoder exactly what it always has
    #[test]
    fn the_overlay_painter_with_no_marks_draws_the_plain_frame() {
        let (width, height) = (8u32, 6u32);
        let view = View::exported(width as f32, height as f32, -3.0, -2.0, 1.0);
        let plain = paint::render_parts(None, &[], &paint::export_view_proj(width as f32, height as f32, -3.0, -2.0, 1.0), BACKGROUND, width, height);

        assert_eq!(overlay::render(None, &[], &view, &[], BACKGROUND, width, height), plain);
        assert_eq!(view.view_proj(), paint::export_view_proj(width as f32, height as f32, -3.0, -2.0, 1.0));
    }
}
