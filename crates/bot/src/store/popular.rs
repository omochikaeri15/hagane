use std::collections::HashSet;
use std::time::Duration;

use tracing::error;

use foundry::domains::stage::sheet;

use crate::export::audio;
use crate::library::{Library, stage_code};
use crate::people::prefs::{self, Prefs};
use crate::request::fuzzy;
use crate::request::grammar::{self, Kind, Request, Tune};
use crate::request::lookup::{self, Found, Hit, TrackHit};

use super::demand::{Demand, Favorite, Ranking, Subject, Topic};

const SHOWN: usize = 10;
const UNRANKED: &str = "?";
const MARKUP: [char; 5] = ['\\', '_', '*', '`', '|'];

pub(crate) enum Sought {
    Unread(String),
    Nothing,
    One(Favorite, Option<usize>),
    Map(String),
    Several { asked: String, searched: bool, tails: Vec<(Kind, String)>, hits: Vec<Hit>, tracks: Vec<TrackHit> },
}

fn plain(text: &str) -> String {
    text.chars().flat_map(|letter| MARKUP.contains(&letter).then_some('\\').into_iter().chain([letter])).collect()
}

fn length(time: Duration) -> String {
    let seconds = time.as_secs_f64().round() as u64;

    if seconds < 60 { format!("{:.1}s", time.as_secs_f64()) } else { format!("{}:{:02}", seconds / 60, seconds % 60) }
}

fn compact(count: u64) -> String {
    let (unit, mark) = match count {
        0..1_000 => return count.to_string(),
        1_000..10_000 => return format!("{},{:03}", count / 1_000, count % 1_000),
        10_000..1_000_000 => (1_000, "k"),
        _ => (1_000_000, "M"),
    };
    let tenths = count / (unit / 10);

    if tenths.is_multiple_of(10) { format!("{}{mark}", tenths / 10) } else { format!("{}.{}{mark}", tenths / 10, tenths % 10) }
}

fn favored(counts: &[(Topic, u64)]) -> usize {
    let mut forms = [0; prefs::FORMS.len()];

    for (topic, count) in counts {
        if let Topic::Motion(Subject::Cat(_, form)) | Topic::Statblock(Subject::Cat(_, form)) = topic
            && let Some(held) = forms.get_mut(*form)
        {
            *held += count;
        }
    }

    (0..forms.len()).max_by_key(|form| forms[*form]).unwrap_or_default()
}

fn told(library: &Library, demand: &Demand, favorite: &Favorite, counts: &[(Topic, u64)], form: Option<usize>) -> Option<(String, String)> {
    let total = |label: &str, wanted: fn(&Topic) -> bool| format!("{label} {}", compact(counts.iter().filter(|(topic, _)| wanted(topic)).map(|(_, count)| count).sum()));
    let asked = || format!("{} • {}", total("Statblocks", |topic| matches!(topic, Topic::Statblock(_))), total("Animations", |topic| matches!(topic, Topic::Motion(_))));

    match favorite {
        Favorite::Cat(id) => library.cat(*id).map(|cat| (cat.display_name(form.unwrap_or_else(|| prefs::form_at_most(favored(counts), &cat.forms))), asked())),
        Favorite::Enemy(id) => library.enemy(*id).map(|enemy| (enemy.display_name(), asked())),
        Favorite::Stage(code) => library.stage(code).map(|found| {
            let (map, variant) = lookup::stage_line(library, &found);
            let drawn = total("Statblocks", |topic| matches!(topic, Topic::Stage(_)));
            let note: Vec<&str> = [Some(map).filter(|map| !map.is_empty()), variant, Some(drawn.as_str())].into_iter().flatten().collect();

            (if found.name().trim().is_empty() { code.clone() } else { found.name().to_owned() }, note.join(" • "))
        }),
        Favorite::Track(id) => {
            let time = audio::length(library, *id).unwrap_or_else(|trouble| {
                error!(id, "A track's length could not be read: {}", trouble.unexpected().unwrap_or_default());
                None
            });
            let plays = total("Plays", |topic| matches!(topic, Topic::Track(_)));

            let names = library.track_names(*id);
            let name = demand.spoken(*id, &names).or(names.first().map(String::as_str)).map_or_else(|| format!("{id:03}"), str::to_owned);

            Some((name, time.map(length).into_iter().chain([plays]).collect::<Vec<_>>().join(" • ")))
        }
    }
}

fn ranked(library: &Library, demand: &Demand, ranking: Ranking) -> Vec<(Favorite, Vec<(Topic, u64)>)> {
    let codes: HashSet<String> = if ranking == Ranking::Stages { library.stages.registry.stages.keys().map(stage_code).collect() } else { HashSet::new() };
    let mut ranked = demand.popular(ranking);

    ranked.retain(|(favorite, _)| match favorite {
        Favorite::Cat(id) => library.cat(*id).is_some(),
        Favorite::Enemy(id) => library.enemy(*id).is_some(),
        Favorite::Stage(code) => codes.contains(code.trim_end_matches('i')),
        Favorite::Track(id) => audio::has(library, *id),
    });
    ranked
}

pub(crate) fn lines(library: &Library, demand: &Demand, ranking: Ranking) -> Vec<String> {
    ranked(library, demand, ranking)
        .iter()
        .enumerate()
        .filter_map(|(at, (favorite, counts))| Some((at, told(library, demand, favorite, counts, None)?)))
        .take(SHOWN)
        .map(|(at, (name, note))| format!("**#{}** {}\n-# {}", at + 1, plain(&name), plain(&note)))
        .collect()
}

fn narrowed(library: &Library, prefs: &Prefs, kinds: &[Kind], request: &Request, heard: bool) -> Sought {
    let searched = request.search.is_some();

    match kinds {
        [Kind::Cat] if !searched => return lookup::cat_of(library, prefs, request).map_or(Sought::Nothing, |(cat, form)| Sought::One(Favorite::Cat(cat.id), Some(prefs::form_at_most(form, &cat.forms)))),
        [Kind::Enemy] if !searched => return lookup::enemy_of(library, request).map_or(Sought::Nothing, |enemy| Sought::One(Favorite::Enemy(enemy.id), None)),
        _ => {}
    }

    let mut hits = lookup::among(library, kinds, &request.unit, request.search.unwrap_or(fuzzy::CLOSENESS), prefs);
    let mut tracks = if heard { lookup::track_hits(library, request, &hits) } else { Vec::new() };
    let best = hits.first().map(|hit| hit.score).max(tracks.first().map(|hit| hit.score));

    if !searched {
        hits.retain(|hit| Some(hit.score) == best);
        tracks.retain(|hit| Some(hit.score) == best);
    }

    match (searched, hits.as_slice(), tracks.as_slice()) {
        (_, [], []) => Sought::Nothing,
        (false, [only], []) if only.kind == Kind::Map => Sought::Map(only.value.clone()),
        (false, [only], []) => Sought::One(Favorite::Stage(only.value.clone()), None),
        (false, [], [only]) => Sought::One(Favorite::Track(only.id), None),
        _ => Sought::Several { asked: request.unit.typed(), searched, tails: kinds.iter().map(|kind| (*kind, request.tail.clone())).collect(), hits, tracks },
    }
}

pub(crate) fn heard(library: &Library, prefs: &Prefs, text: &str) -> Sought {
    let (request, boss) = match grammar::tune(text) {
        Ok(Tune::Track(id, _)) if audio::has(library, id) => return Sought::One(Favorite::Track(id), None),
        Ok(Tune::Track(_, typed)) => match grammar::place(&typed) {
            Ok(request) => (request, false),
            Err(_) => return Sought::Nothing,
        },
        Ok(Tune::Place(request, boss)) => (*request, boss),
        Err(reason) => return Sought::Unread(reason),
    };

    match narrowed(library, prefs, &Kind::PLACES, &request, !boss) {
        Sought::One(Favorite::Stage(code), _) => {
            let found = library.stage(&code);
            let track = found.and_then(|found| if boss { sheet::boss_track(found.stage) } else { Some(found.stage.init_track) });

            track.filter(|id| audio::has(library, *id)).map_or(Sought::Nothing, |id| Sought::One(Favorite::Track(id), None))
        }
        other => other,
    }
}

pub(crate) fn seek(library: &Library, prefs: &Prefs, kinds: &[Kind], text: &str) -> Sought {
    if let [kind] = *kinds {
        return match grammar::parse(text, kind) {
            Ok(request) => narrowed(library, prefs, kinds, &lookup::settled(request, |name| lookup::names(library, kind, name)), false),
            Err(reason) => Sought::Unread(reason),
        };
    }

    match lookup::across(library, prefs, text) {
        Found::Unread(reason) => Sought::Unread(reason),
        Found::Nothing => Sought::Nothing,
        Found::One(kind, request) => {
            let original = prefs.aliases.original(&request, kind).and_then(|text| grammar::parse(&text, kind).ok());

            narrowed(library, prefs, &[kind], &original.unwrap_or(request), false)
        }
        Found::Several { asked, searched, tails, hits } => Sought::Several { asked, searched, tails, hits, tracks: Vec::new() },
    }
}

pub(crate) fn standing(library: &Library, demand: &Demand, favorite: &Favorite, form: Option<usize>) -> Option<String> {
    let ranked = ranked(library, demand, favorite.ranking());
    let seat = ranked.iter().position(|(held, _)| held == favorite);
    let (name, note) = told(library, demand, favorite, seat.map_or(&[], |at| ranked[at].1.as_slice()), form)?;
    let rank = seat.map_or_else(|| UNRANKED.to_owned(), |at| (at + 1).to_string());

    Some(format!("## {} • #{rank}\n{}", plain(&name), plain(&note)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Untranslated stages have names like 039_1, and two of those in one list would turn everything between them italic.
    #[test]
    fn names_never_turn_into_formatting() {
        assert_eq!(plain("039_1 • Doge"), r"039\_1 • Doge");
        assert_eq!(plain("Cat (New)"), "Cat (New)");
    }

    // Music reads like a player shows it, and a sound effect too short for that keeps its tenths.
    #[test]
    fn lengths_fit_songs_and_sounds() {
        assert_eq!([0.42, 12.34, 59.4, 59.7, 103.2, 600.0].map(|seconds| length(Duration::from_secs_f64(seconds))), ["0.4s", "12.3s", "59.4s", "1:00", "1:43", "10:00"]);
    }

    // Small counts are told to the last one, big ones are shortened, and shortening never rounds up to a number nobody reached.
    #[test]
    fn big_counts_are_shortened() {
        assert_eq!([0, 999, 1_000, 1_040, 9_999].map(compact), ["0", "999", "1,000", "1,040", "9,999"]);
        assert_eq!([10_000, 12_345, 99_999, 999_999].map(compact), ["10k", "12.3k", "99.9k", "999.9k"]);
        assert_eq!([1_000_000, 1_250_000, 12_000_000].map(compact), ["1M", "1.2M", "12M"]);
    }

    // A cat goes by the form people ask for the most, over statblocks and animations together, and a tie goes to the higher one.
    #[test]
    fn a_cat_goes_by_its_favorite_form() {
        let counts = |form: usize, statblocks: u64, animations: u64| [(Topic::Statblock(Subject::Cat(1, form)), statblocks), (Topic::Motion(Subject::Cat(1, form)), animations)];

        assert_eq!(favored(&[counts(0, 5, 0), counts(2, 3, 4)].concat()), 2);
        assert_eq!(favored(&[counts(0, 5, 0), counts(1, 2, 2)].concat()), 0);
        assert_eq!(favored(&[counts(3, 1, 1), counts(0, 2, 0)].concat()), 3);
    }
}
