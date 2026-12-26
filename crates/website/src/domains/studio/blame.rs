use std::collections::{HashMap, HashSet};

use codex::graphics::rig::{Animation, Model};
use codex::graphics::tools::crash::{self, Encoding, Fault, Side, Sited};

use super::tree;

const PART_FAULT: &str = "This part may cause a game crash";
const CHANNEL_FAULT: &str = "This channel may cause a game crash";
const TAINTED_FAULT: &str = "Child of this part may cause a game crash";
const TAINTED_HINT: &str = "Please find the child and resolve its error";
const SCALE_UNIT_DETAIL: &str = "The model's scale divisor is zero\nThe game fails to divide by zero";
const OPACITY_UNIT_DETAIL: &str = "The model's opacity divisor is zero\nThe game fails to divide by zero";
const ATTACK_LENGTH_DETAIL: &str = "The attack animation measures no frames\nThe game divides its frame counter by that length";
const ENDLESS_ATTACK_DETAIL: &str = "The attack animation never ends and reaches no frame past zero\nAn attacking cat divides its frame counter by that";
const UNKNOWN_DETAIL: &str = "The game's animation pass faults on this";
const FAULT_HINT: &str = "Manage faults under Option page 2";
const ATTACK_HINT: &str = "Only consider this fault for attacks";
const NOT_DRAWN: i32 = -1;

pub(super) type Notice = (String, Option<&'static str>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Alarm {
    Tainted,
    Faulted,
}

#[derive(Default, PartialEq)]
pub(super) struct Blame {
    parts: HashMap<usize, Fault>,
    tracks: HashMap<usize, Fault>,
    tainted: HashSet<usize>,
    loose: bool,
    forced: bool,
}

impl Blame {
    pub(super) fn of(model: &Model, anim: Option<&Animation>, unit: Option<i32>, side: Side, attacking: bool, forced: bool, sheet: &[Sited]) -> Self {
        let mut found = crash::model_faults(model);

        found.extend_from_slice(sheet);

        if let Some(unit) = unit.or_else(|| majority(model)) {
            found.extend(crash::sheet_faults(model, unit));
        }

        found.extend(crash::alignment_faults(model, side));

        if let Some(anim) = anim {
            found.extend(crash::anim_faults(anim, model));

            if attacking {
                found.extend(crash::attack_faults(anim, side));
            }
        }

        let mut blame = Self { forced, ..Self::default() };

        for sited in found {
            match (sited.track, sited.part) {
                (Some(track), part) => {
                    blame.tracks.insert(track, sited.fault);

                    match part {
                        Some(part) => {
                            blame.tainted.insert(part);
                            blame.ascend(model, part);
                        }
                        None => blame.loose = true,
                    }
                }
                (None, Some(part)) => {
                    blame.parts.insert(part, sited.fault);
                    blame.ascend(model, part);
                }
                (None, None) => {
                    for root in tree::roots(model) {
                        blame.parts.insert(root, sited.fault);
                    }
                }
            }
        }

        blame
    }

    fn ascend(&mut self, model: &Model, from: usize) {
        let mut at = from;

        for _ in 0..model.parts.len() {
            let parent = model.parts.get(at).and_then(|part| usize::try_from(part.parent).ok()).filter(|parent| *parent != at && *parent < model.parts.len());
            let Some(parent) = parent else {
                return;
            };

            self.tainted.insert(parent);
            at = parent;
        }
    }

    pub(super) fn part(&self, at: usize) -> Option<Alarm> {
        if self.parts.contains_key(&at) {
            return Some(Alarm::Faulted);
        }

        self.tainted.contains(&at).then_some(Alarm::Tainted)
    }

    pub(super) fn track(&self, at: usize) -> Option<Alarm> {
        self.tracks.contains_key(&at).then_some(Alarm::Faulted)
    }

    pub(super) fn bucket(&self) -> Option<Alarm> {
        self.loose.then_some(Alarm::Tainted)
    }

    pub(super) fn quiet(&self) -> bool {
        self.parts.is_empty() && self.tracks.is_empty()
    }

    pub(super) fn notice(&self, part: Option<usize>, track: Option<usize>) -> Option<Notice> {
        if let Some(fault) = track.and_then(|at| self.tracks.get(&at)) {
            return Some((format!("{CHANNEL_FAULT}\n{}", detail(fault)), self.hint(fault)));
        }

        if let Some(at) = part {
            if let Some(fault) = self.parts.get(&at) {
                return Some((format!("{PART_FAULT}\n{}", detail(fault)), self.hint(fault)));
            }

            if self.tainted.contains(&at) {
                return Some((format!("{TAINTED_FAULT}\n{TAINTED_HINT}"), None));
            }
        }

        None
    }

    fn hint(&self, fault: &Fault) -> Option<&'static str> {
        if self.forced && matches!(fault, Fault::AttackLength | Fault::EndlessAttack) {
            return Some(ATTACK_HINT);
        }

        sided(fault).then_some(FAULT_HINT)
    }
}

fn majority(model: &Model) -> Option<i32> {
    let mut tally: Vec<(i32, usize)> = Vec::new();

    for part in model.parts.iter().filter(|part| part.id != NOT_DRAWN) {
        match tally.iter_mut().find(|(id, _)| *id == part.id) {
            Some((_, held)) => *held += 1,
            None => tally.push((part.id, 1)),
        }
    }

    let most = tally.iter().map(|(_, held)| *held).max()?;

    match tally.iter().filter(|(_, held)| *held == most).count() {
        1 => tally.iter().find(|(_, held)| *held == most).map(|(id, _)| *id),
        _ => None,
    }
}

fn detail(fault: &Fault) -> String {
    match fault {
        Fault::ScaleUnit => SCALE_UNIT_DETAIL.to_owned(),
        Fault::OpacityUnit => OPACITY_UNIT_DETAIL.to_owned(),
        Fault::PolynomialTie { first, second, frame } => {
            format!("Keyframes {first} and {second} both sit on frame {frame} inside a curved run\nThe game divides by the gap between them")
        }
        Fault::ForeignSheet { id } => format!("Draws from sheet {id} which it doesnt load\nThe game reads a null pointer"),
        Fault::AttackLength => ATTACK_LENGTH_DETAIL.to_owned(),
        Fault::EndlessAttack => ENDLESS_ATTACK_DETAIL.to_owned(),
        Fault::MissingAlignment { row } => format!("Offset row {row} is missing\nThe game reads a null pointer where it places the unit"),
        Fault::StrayAlignment { row, part } => format!("Offset row {row} names part {part} which the model doesnt hold\nThe game reads past its part list"),
        Fault::ForeignImage { found } => format!("The sprite sheet is {} saved with a .png name\nThe game only decodes PNG and draws from a null sheet", encoding(*found)),
        _ => UNKNOWN_DETAIL.to_owned(),
    }
}

fn encoding(found: Encoding) -> &'static str {
    match found {
        Encoding::Webp => "a WebP image",
        Encoding::Jpeg => "a JPEG image",
        Encoding::Gif => "a GIF image",
        Encoding::Bmp => "a bitmap image",
        _ => "not a PNG image",
    }
}

fn sided(fault: &Fault) -> bool {
    match fault {
        Fault::EndlessAttack => true,
        Fault::MissingAlignment { row } => *row > 0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use codex::graphics::rig::{Alignment, ModelPart};

    use super::*;

    const ALIGNED: i32 = 3;

    fn chain(ids: &[i32]) -> Model {
        let parts = ids
            .iter()
            .enumerate()
            .map(|(at, id)| ModelPart { parent: at.checked_sub(1).and_then(|up| i32::try_from(up).ok()).unwrap_or(-1), id: *id, ..ModelPart::default() })
            .collect();

        Model { version: ALIGNED, parts, alignment: vec![Alignment::default(), Alignment::default()], scale_unit: 1000, opacity_unit: 1000, ..Model::default() }
    }

    #[test]
    fn a_sound_rig_is_quiet_and_a_broken_one_is_marked() {
        let sound = chain(&[609, 609, 609]);
        assert!(Blame::of(&sound, None, None, Side::Either, false, false, &[]).quiet());

        // a zero divisor is the whole file's fault, so it lands on the root
        let broken = Model { scale_unit: 0, ..chain(&[609, 609, 609]) };
        let blame = Blame::of(&broken, None, None, Side::Either, false, false, &[]);
        assert_eq!(blame.part(0), Some(Alarm::Faulted));

        // a part on another unit's sheet taints its ancestors
        let foreign = Blame::of(&chain(&[609, 609, 44]), None, Some(609), Side::Either, false, false, &[]);
        assert_eq!(foreign.part(2), Some(Alarm::Faulted));
        assert_eq!(foreign.part(0), Some(Alarm::Tainted));
    }
}
