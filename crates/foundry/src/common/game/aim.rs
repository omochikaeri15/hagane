use codex::common::padded_id;

use crate::common::game::ids::IdWidths;

pub(crate) const FORMS: [char; 4] = ['f', 'c', 's', 'u'];
pub(crate) const ENEMY_SUFFIX: char = 'e';

const ZIP: &str = ".zip";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Aim {
    Blank,
    Zip(String),
    Cat { id: u32, form: usize, name: String },
    Enemy { id: u32, name: String },
}

impl Aim {
    pub fn stem(&self) -> Option<String> {
        match self {
            Aim::Cat { id, form, .. } => {
                Some(format!("{}_{}", padded_id(*id), FORMS.get(*form).copied().unwrap_or('f')))
            }
            Aim::Enemy { id, .. } => Some(format!("{}_{}", padded_id(*id), ENEMY_SUFFIX)),
            Aim::Blank | Aim::Zip(_) => None,
        }
    }

    pub fn unit(&self) -> Option<i32> {
        match self {
            Aim::Cat { id, .. } | Aim::Enemy { id, .. } => i32::try_from(*id).ok(),
            Aim::Blank | Aim::Zip(_) => None,
        }
    }

    pub fn parted(&self, widths: IdWidths) -> Option<(String, String)> {
        let titled = self.titled()?;

        match self {
            Aim::Cat { id, form, .. } => Some((titled, format!("{id:0width$}-{}", form + 1, width = widths.cats))),
            Aim::Enemy { id, .. } => Some((titled, format!("{id:0width$}-E", width = widths.enemies))),
            Aim::Blank | Aim::Zip(_) => None,
        }
    }

    pub fn caption(&self, set: &str, widths: IdWidths) -> String {
        match self.parted(widths) {
            Some((titled, id)) => format!("{} ({})", titled, id),
            None => match self {
                Aim::Zip(name) => format!("{}{}", name, ZIP),
                _ => format!("{}{}", set, ZIP),
            },
        }
    }

    fn titled(&self) -> Option<String> {
        let held = match self {
            Aim::Cat { name, .. } | Aim::Enemy { name, .. } => name.trim(),
            Aim::Blank | Aim::Zip(_) => return None,
        };

        match held.is_empty() {
            true => self.stem(),
            false => Some(held.to_owned()),
        }
    }
}

pub trait Roster {
    fn cat(&self, id: u32, form: usize) -> Option<String>;
    fn cat_named(&self, name: &str) -> Option<(u32, usize)>;
    fn enemy(&self, id: u32) -> Option<String>;
    fn enemy_named(&self, name: &str) -> Option<u32>;
}

pub fn resolve(typed: &str, roster: &impl Roster) -> Aim {
    let typed = typed.trim();

    if typed.is_empty() {
        return Aim::Blank;
    }

    if let Some(stem) = strip_zip(typed) {
        return Aim::Zip(stem.to_owned());
    }

    if let Some(aim) = by_id(typed, roster) {
        return aim;
    }

    if let Some((id, form)) = roster.cat_named(typed) {
        return Aim::Cat { id, form, name: typed.to_owned() };
    }

    if let Some(id) = roster.enemy_named(typed) {
        return Aim::Enemy { id, name: typed.to_owned() };
    }

    Aim::Zip(typed.to_owned())
}

fn strip_zip(typed: &str) -> Option<&str> {
    let cut = typed.len().checked_sub(ZIP.len())?;

    typed[cut..].eq_ignore_ascii_case(ZIP).then(|| typed[..cut].trim_end())
}

fn by_id(typed: &str, roster: &impl Roster) -> Option<Aim> {
    let filed = typed.split_once('_');
    let scored = typed.split_once('-');

    let (head, tail, filed) = match (filed, scored) {
        (Some((head, tail)), None) => (head, tail, true),
        (None, Some((head, tail))) => (head, tail, false),
        _ => return None,
    };

    let id = head.parse::<u32>().ok().filter(|_| !head.is_empty())?;

    if tail.eq_ignore_ascii_case(&ENEMY_SUFFIX.to_string()) {
        let enemy = tail.chars().next()?;

        if (filed && enemy == ENEMY_SUFFIX) || (!filed && enemy == ENEMY_SUFFIX.to_ascii_uppercase()) {
            return roster.enemy(id).map(|name| Aim::Enemy { id, name });
        }

        return None;
    }

    let form = match filed {
        true => FORMS.iter().position(|known| tail.len() == 1 && tail.starts_with(*known))?,
        false => tail.parse::<usize>().ok().filter(|slot| (1..=FORMS.len()).contains(slot))? - 1,
    };

    roster.cat(id, form).map(|name| Aim::Cat { id, form, name })
}
