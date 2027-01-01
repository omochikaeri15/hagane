use serde::{Deserialize, Serialize};

use crate::export::render::{Clip, Format};

use super::{is_flag, lower};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Overlays {
    pub(crate) combat: bool,
    pub(crate) rig: bool,
    pub(crate) world: bool,
    pub(crate) origin: bool,
}

impl Overlays {
    pub(crate) fn any(self) -> bool {
        self.combat || self.rig || self.world || self.origin
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Looping {
    pub(crate) minimum: i32,
    pub(crate) maximum: Option<i32>,
    pub(crate) difference: i32,
}

impl Default for Looping {
    fn default() -> Self {
        Self { minimum: LOOP_MINIMUM, maximum: None, difference: LOOP_DIFFERENCE }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Motion {
    pub(crate) clip: Clip,
    pub(crate) range: Option<(i32, i32)>,
    pub(crate) format: Option<Format>,
    pub(crate) cull: Option<i32>,
    pub(crate) overlays: Overlays,
    pub(crate) looping: Option<Looping>,
    pub(crate) background: bool,
    pub(crate) quality: Option<u32>,
    pub(crate) compression: Option<u32>,
}

const MAX_CULL: i32 = 100;
const MAX_PERCENT: i64 = 100;
const LOOP_MINIMUM: i32 = 15;
const LOOP_DIFFERENCE: i32 = 30;

pub(super) fn clip_word(token: &str) -> bool {
    !is_flag(token) && token.chars().count() > 1 && clip_of(token).is_some()
}

pub(super) fn motion_flag(token: &str) -> bool {
    matches!(
        lower(token).as_str(),
        "--range" | "-r" | "--loop" | "-e" | "--format" | "-x" | "--cull" | "-u" | "--combat" | "-c" | "--rig" | "-g" | "--world" | "-w" | "--origin" | "-o" | "--background" | "-b" | "--quality" | "-q" | "--compress" | "--compression" | "-p"
    )
}

pub(crate) fn clip_of(token: &str) -> Option<Clip> {
    match lower(token).as_str() {
        "attack" | "atk" | "a" => Some(Clip::Attack),
        "idle" | "i" => Some(Clip::Idle),
        "knockback" | "kb" | "k" => Some(Clip::Knockback),
        "walk" | "w" => Some(Clip::Walk),
        "showcase" | "sh" | "sc" => Some(Clip::Showcase),
        "burrow" | "bur" | "b" => Some(Clip::Burrow),
        "surface" | "sf" | "rise" | "r" => Some(Clip::Surface),
        "dig" | "d" => Some(Clip::Dig),
        "spirit" | "conjure" | "sp" | "c" => Some(Clip::Spirit),
        "soul" | "s" => Some(Clip::Soul),
        "spawn" | "sn" => Some(Clip::Spawn),
        "summon" | "su" => Some(Clip::Summon),
        "model" | "m" => Some(Clip::Model),
        _ => None,
    }
}

pub(super) fn range_of(tokens: &[&str], at: &mut usize) -> Result<(i32, i32), String> {
    let first = tokens.get(*at).ok_or("`--range` needs a frame or two, like `12`, `0~30`, or `0 30`")?;

    if let Some((from, to)) = first.split_once('~') {
        *at += 1;

        return match (from.parse::<i32>(), to.parse::<i32>()) {
            (Ok(from), Ok(to)) => Ok((from, to)),
            _ => Err(format!("`{first}` is not a frame range")),
        };
    }

    let from = first.parse::<i32>().map_err(|_| format!("`{first}` is not a frame range"))?;
    let to = tokens.get(*at + 1).and_then(|second| second.parse::<i32>().ok());

    *at += 1 + usize::from(to.is_some());

    Ok((from, to.unwrap_or(from)))
}

pub(super) fn percent_flag(value: Option<&&str>, flag: &str) -> Result<u32, String> {
    let parsed = value.and_then(|value| value.trim_end_matches('%').parse::<i64>().ok()).ok_or_else(|| format!("`{flag}` takes a number from 0 to 100"))?;

    Ok(u32::try_from(parsed.clamp(0, MAX_PERCENT)).unwrap_or(0))
}

pub(super) fn format_of(value: Option<&&str>) -> Result<Format, String> {
    match value.map(|value| lower(value)).as_deref() {
        Some("avif" | "a") => Ok(Format::Avif),
        Some("webp" | "w") => Ok(Format::WebP),
        Some("gif" | "g") => Ok(Format::Gif),
        _ => Err("`--format` takes `avif` (`a`), `webp` (`w`), or `gif` (`g`)".to_owned()),
    }
}

pub(super) fn motion_of(tokens: &[&str]) -> Result<Motion, String> {
    let mut motion = Motion { clip: Clip::Attack, range: None, format: None, cull: None, overlays: Overlays::default(), looping: None, background: false, quality: None, compression: None };
    let mut at = 0;

    if let Some(clip) = tokens.first().filter(|token| !is_flag(token)).and_then(|token| clip_of(token)) {
        motion.clip = clip;
        at = 1;
    }

    while let Some(token) = tokens.get(at) {
        at += 1;

        match lower(token).as_str() {
            "--range" | "-r" => motion.range = Some(range_of(tokens, &mut at)?),
            "--format" | "-x" => {
                motion.format = Some(format_of(tokens.get(at))?);
                at += 1;
            }
            "--cull" | "-u" => {
                let cull = tokens.get(at).and_then(|next| next.trim_end_matches('%').parse::<i32>().ok()).filter(|cull| (0..=MAX_CULL).contains(cull));

                motion.cull = Some(cull.ok_or("`--cull` takes a number from 0 to 100")?);
                at += 1;
            }
            "--background" | "-b" => motion.background = true,
            "--quality" | "-q" => {
                motion.quality = Some(percent_flag(tokens.get(at), "--quality")?);
                at += 1;
            }
            "--compress" | "--compression" | "-p" => {
                motion.compression = Some(percent_flag(tokens.get(at), "--compress")?);
                at += 1;
            }
            "--combat" | "-c" => motion.overlays.combat = true,
            "--rig" | "-g" => motion.overlays.rig = true,
            "--world" | "-w" => motion.overlays.world = true,
            "--origin" | "-o" => motion.overlays.origin = true,
            "--loop" | "-e" => {
                let mut looping = Looping::default();

                while let Some(key) = tokens.get(at).map(|next| lower(next)) {
                    let slot = match key.as_str() {
                        "minimum" | "min" => &mut looping.minimum,
                        "difference" | "diff" => &mut looping.difference,
                        "maximum" | "max" => {
                            let value = tokens.get(at + 1).and_then(|next| next.parse::<i32>().ok()).filter(|value| *value > 0).ok_or("`max` needs a frame count after it")?;

                            looping.maximum = Some(value);
                            at += 2;
                            continue;
                        }
                        _ => break,
                    };

                    *slot = tokens.get(at + 1).and_then(|next| next.parse::<i32>().ok()).filter(|value| *value >= 0).ok_or_else(|| format!("`{key}` needs a number after it"))?;
                    at += 2;
                }

                motion.looping = Some(looping);
            }
            _ => return Err(format!("I don't understand `{token}`")),
        }
    }

    if motion.range.is_some() && motion.clip == Clip::Showcase {
        return Err("`--range` doesn't work on a showcase".to_owned());
    }

    if motion.range.is_some() && motion.clip == Clip::Model {
        return Err("`--range` doesn't work on a model; it is a single picture with no frames to pick from".to_owned());
    }

    if motion.looping.is_some() && motion.clip == Clip::Model {
        return Err("`--loop` doesn't work on a model; it is a single picture with nothing to loop".to_owned());
    }

    if motion.looping.is_some() && !matches!(motion.clip, Clip::Walk | Clip::Idle) {
        return Err("`--loop` only works on walk and idle".to_owned());
    }

    if let (Some(_), Some((from, to))) = (motion.looping, motion.range)
        && (from < 0 || to < from)
    {
        return Err("With `--loop`, `--range` is the window to search, from a lower frame to a higher one, starting at 0 or later".to_owned());
    }

    Ok(motion)
}
