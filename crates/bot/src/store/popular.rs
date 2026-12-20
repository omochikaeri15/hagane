use std::time::Duration;

use tracing::error;

use crate::export::audio;
use crate::library::Library;
use crate::people::prefs::FORMS;
use crate::request::lookup;

use super::demand::{Demand, Ranking, Subject, Topic};

const SHOWN: usize = 10;
const MARKUP: [char; 5] = ['\\', '_', '*', '`', '|'];

fn plain(text: &str) -> String {
    text.chars().flat_map(|letter| MARKUP.contains(&letter).then_some('\\').into_iter().chain([letter])).collect()
}

fn length(time: Duration) -> String {
    let seconds = time.as_secs_f64().round() as u64;

    if seconds < 60 { format!("{:.1}s", time.as_secs_f64()) } else { format!("{}:{:02}", seconds / 60, seconds % 60) }
}

fn unit(library: &Library, subject: Subject) -> Option<String> {
    match subject {
        Subject::Cat(id, form) => library.cat(id).filter(|cat| cat.forms.get(form).copied().unwrap_or(false)).map(|cat| format!("[C] {}", cat.display_name(form))),
        Subject::Enemy(id) => library.enemy(id).map(|enemy| format!("[E] {}", enemy.display_name())),
    }
}

fn named(library: &Library, topic: &Topic) -> Option<String> {
    match topic {
        Topic::Motion(subject, clip) => unit(library, *subject).map(|unit| format!("{unit} • {}", clip.motion())),
        Topic::Backdrop(id) => Some(format!("[B] Background {id}")),
        Topic::Statblock(subject @ Subject::Cat(_, form)) => unit(library, *subject).zip(FORMS.get(*form)).map(|(unit, form)| format!("{unit} • {form}")),
        Topic::Statblock(subject) => unit(library, *subject),
        Topic::Stage(code) => library.stage(code).map(|found| lookup::stage_title(library, &found)),
        Topic::Track(id) => audio::length(library, *id)
            .unwrap_or_else(|trouble| {
                error!(id, "A track's length could not be read: {}", trouble.unexpected().unwrap_or_default());
                None
            })
            .map(|time| format!("{id:03} • {}", length(time))),
    }
}

pub(crate) fn lines(library: &Library, demand: &Demand, ranking: Ranking) -> Vec<String> {
    demand.popular(ranking).iter().filter_map(|topic| named(library, topic)).take(SHOWN).enumerate().map(|(at, line)| format!("{}. {}", at + 1, plain(&line))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Untranslated stages have names like 039_1, and two of those in one list would turn everything between them italic.
    #[test]
    fn names_never_turn_into_formatting() {
        assert_eq!(plain("039_1 • Doge"), r"039\_1 • Doge");
        assert_eq!(plain("[C] Cat (New)"), "[C] Cat (New)");
    }

    // Music reads like a player shows it, and a sound effect too short for that keeps its tenths.
    #[test]
    fn lengths_fit_songs_and_sounds() {
        assert_eq!([0.42, 12.34, 59.4, 59.7, 103.2, 600.0].map(|seconds| length(Duration::from_secs_f64(seconds))), ["0.4s", "12.3s", "59.4s", "1:00", "1:43", "10:00"]);
    }
}
