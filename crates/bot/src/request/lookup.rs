use std::cmp::Reverse;

use foundry::domains::cat::level;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::stage::names;

use crate::export::audio;
use crate::library::{Area, Library, Staged};
use crate::people::prefs::{self, FORMS, Prefs, Search};

use super::fuzzy;
use super::grammar::{self, Kind, Request, Stats, Unit, Want};

pub(crate) const CROWN_GLYPH: &str = "\u{1F732}";

pub(crate) struct Hit {
    pub(crate) kind: Kind,
    pub(crate) value: String,
    pub(crate) label: String,
    pub(crate) note: String,
    pub(crate) score: u32,
}

pub(crate) struct TrackHit {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) score: u32,
}

pub(crate) enum Found {
    Unread(String),
    Nothing,
    One(Kind, Request),
    Several { asked: String, searched: bool, tails: Vec<(Kind, String)>, hits: Vec<Hit> },
}

pub(crate) enum Landing {
    Unread(String),
    Nowhere,
    One(String),
    Several,
}

pub(crate) fn settled(request: Request, named: impl Fn(&str) -> bool) -> Request {
    match request.whole {
        Some(whole) if named(&whole) => Request { unit: Unit::Name(whole), want: Want::Stats(Stats::default()), whole: None, form: request.form, crowns: request.crowns, search: request.search, tail: String::new() },
        _ => request,
    }
}

pub(crate) fn names(library: &Library, kind: Kind, name: &str) -> bool {
    match kind {
        Kind::Cat => library.names_cat(name),
        Kind::Enemy => library.names_enemy(name),
        Kind::Stage => library.names_stage(name),
        Kind::Map => library.names_map(name),
    }
}

pub(crate) fn hits(library: &Library, kind: Kind, unit: &Unit, closeness: u32, prefs: &Prefs) -> Vec<Hit> {
    match (kind, unit) {
        (Kind::Cat, Unit::Id(id, form)) => library.cat(*id).map(|cat| cat_hit(cat, form.unwrap_or_else(|| prefs.form_from(&cat.forms)), fuzzy::EXACT)).into_iter().collect(),
        (Kind::Cat, Unit::Name(name)) => library.search_cats(name, closeness).into_iter().map(|(cat, form, score)| cat_hit(cat, form, score)).collect(),
        (Kind::Enemy, Unit::Id(id, _)) => library.enemy(*id).map(|enemy| enemy_hit(enemy, fuzzy::EXACT)).into_iter().collect(),
        (Kind::Enemy, Unit::Name(name)) => library.search_enemies(name, closeness).into_iter().map(|(enemy, score)| enemy_hit(enemy, score)).collect(),
        (Kind::Stage, Unit::Code(code)) => library.stage(code).map(|found| stage_hit(library, &found, fuzzy::EXACT)).into_iter().collect(),
        (Kind::Stage, Unit::Name(name)) => library.search_stages(name, closeness).into_iter().map(|(found, score)| stage_hit(library, &found, score)).collect(),
        (Kind::Map, Unit::Code(code)) => library.map(code).map(|area| map_hit(&area, fuzzy::EXACT)).into_iter().collect(),
        (Kind::Map, Unit::Name(name)) => library.search_maps(name, closeness).into_iter().map(|(area, score)| map_hit(&area, score)).collect(),
        (Kind::Cat | Kind::Enemy, Unit::Code(_)) | (Kind::Stage | Kind::Map, Unit::Id(..)) => Vec::new(),
    }
}

pub(crate) fn track_hits(library: &Library, request: &Request, places: &[Hit]) -> Vec<TrackHit> {
    let Unit::Name(name) = &request.unit else {
        return Vec::new();
    };
    let found = library.search_tracks(name, request.search.unwrap_or(fuzzy::CLOSENESS));
    let top = found.first().map(|(_, _, score)| *score).filter(|_| request.search.is_none());
    let themes: Vec<u32> = places.iter().filter(|hit| hit.kind == Kind::Stage && top.is_some_and(|top| hit.score >= top)).filter_map(|hit| Some(library.stage(&hit.value)?.stage.init_track)).collect();

    found.into_iter().filter(|(id, _, _)| audio::has(library, *id) && !themes.contains(id)).map(|(id, name, score)| TrackHit { id, name, score }).collect()
}

pub(crate) fn among(library: &Library, kinds: &[Kind], unit: &Unit, closeness: u32, prefs: &Prefs) -> Vec<Hit> {
    let mut found: Vec<Hit> = kinds.iter().flat_map(|kind| hits(library, *kind, unit, closeness, prefs)).collect();

    found.sort_by_key(|hit| Reverse(hit.score));
    found
}

fn cat_hit(cat: &CatEntry, form: usize, score: u32) -> Hit {
    Hit { kind: Kind::Cat, value: format!("{}-{}", cat.id, form + 1), label: cat.display_name(form), note: format!("{} • {}", cat.id_str(form), FORMS.get(form).copied().unwrap_or_default()), score }
}

fn enemy_hit(enemy: &EnemyEntry, score: u32) -> Hit {
    Hit { kind: Kind::Enemy, value: enemy.id.to_string(), label: enemy.display_name(), note: enemy.id_str(), score }
}

fn map_hit(area: &Area<'_>, score: u32) -> Hit {
    let crowns = format!("{}{CROWN_GLYPH}", area.map.max_crowns.max(1));
    let invasion = area.invasion().then_some("Invasion");
    let note: Vec<&str> = [Some(names::category_name(area.category())), invasion, Some(crowns.as_str())].into_iter().flatten().collect();

    Hit { kind: Kind::Map, value: area.code(), label: area.name().to_owned(), note: note.join(" • "), score }
}

pub(crate) fn stage_line<'a>(library: &'a Library, found: &Staged<'a>) -> (&'a str, Option<&'static str>) {
    let seat = found.host.map_or(found.stage, |(_, host)| host);

    (library.stage_map(seat).map_or("", |map| map.name.as_str()), found.kind())
}

pub(crate) fn stage_title<'a>(library: &'a Library, found: &Staged<'a>) -> String {
    let (map, variant) = stage_line(library, found);
    let line: Vec<&str> = [Some(map).filter(|map| !map.is_empty()), Some(found.name()), variant].into_iter().flatten().collect();

    line.join(" • ")
}

fn stage_hit(library: &Library, found: &Staged<'_>, score: u32) -> Hit {
    let (map, variant) = stage_line(library, found);
    let crowns = format!("{}{CROWN_GLYPH}", found.stage.max_crowns.max(1));
    let note: Vec<&str> = [Some(map).filter(|map| !map.is_empty()), variant, Some(crowns.as_str())].into_iter().flatten().collect();

    Hit { kind: Kind::Stage, value: found.code(), label: found.name().to_owned(), note: note.join(" • "), score }
}

pub(crate) fn across(library: &Library, prefs: &Prefs, text: &str) -> Found {
    let mut refused = None;
    let mut sides: Vec<(Kind, Request, Vec<Hit>)> = Vec::new();
    let mut crowned = false;

    for kind in Kind::ALL.into_iter().filter(|kind| *kind != Kind::Cat || !grammar::names_an_enemy(text)) {
        match grammar::parse(text, kind) {
            Ok(request) => {
                let request = settled(request, |name| names(library, kind, name));
                let found = hits(library, kind, &request.unit, request.search.unwrap_or(fuzzy::CLOSENESS), prefs);

                crowned |= request.crowns.is_some();

                if !found.is_empty() {
                    sides.push((kind, request, found));
                }
            }
            Err(reason) => refused = refused.or(Some(reason)),
        }
    }

    if let (true, false, Some(reason)) = (sides.is_empty(), crowned, refused) {
        return Found::Unread(reason);
    }

    let searched = sides.iter().any(|(_, request, _)| request.search.is_some());
    let top = |found: &[Hit]| found.first().map(|hit| hit.score);
    let best = sides.iter().filter_map(|(_, _, found)| top(found)).max();

    if !searched {
        sides.retain(|(_, _, found)| top(found) == best);
    }

    if !searched && sides.len() == 1 {
        return sides.pop().map_or(Found::Nothing, |(kind, request, _)| Found::One(kind, request));
    }

    let Some(asked) = sides.first().map(|(_, request, _)| request.unit.typed()) else {
        return Found::Nothing;
    };
    let mut tails = Vec::with_capacity(sides.len());
    let mut hits = Vec::new();

    for (kind, request, found) in sides {
        tails.push((kind, request.tail));
        hits.extend(found);
    }

    if !searched {
        hits.retain(|hit| Some(hit.score) == best);
    }

    hits.sort_by_key(|hit| Reverse(hit.score));

    Found::Several { asked, searched, tails, hits }
}

pub(crate) fn searching(text: &str) -> Option<(String, u32, String)> {
    Kind::ALL.into_iter().filter_map(|kind| grammar::parse(text, kind).ok()).find_map(|request| match (request.unit, request.search) {
        (Unit::Name(name), Some(closeness)) => Some((name, closeness, request.tail)),
        _ => None,
    })
}

fn leveled(cat: &CatEntry, form: usize, request: &Request) -> usize {
    let Want::Stats(Stats { level: Some(typed), .. }) = &request.want else {
        return form;
    };

    if typed == grammar::MAX {
        return form;
    }

    let caps = cat.unitbuy.level_caps();
    let total = u32::try_from(level::total(&level::capped(typed, caps), caps)).unwrap_or(0);

    lowered(form, cat.unitbuy.form_at(total), &cat.forms)
}

fn lowered(form: usize, reach: usize, forms: &[bool; 4]) -> usize {
    prefs::form_at_most(form.min(reach), forms)
}

pub(crate) fn cat_of<'a>(library: &'a Library, prefs: &Prefs, request: &Request) -> Option<(&'a CatEntry, usize)> {
    let found = match &request.unit {
        Unit::Id(id, form) => library.cat(*id).map(|cat| (cat, form.unwrap_or_else(|| prefs.form_from(&cat.forms)), form.is_some())),
        Unit::Name(name) => library.find_cat(name, prefs).map(|(cat, form)| (cat, form, prefs.search == Search::Exact)),
        Unit::Code(_) => None,
    };

    found.map(|(cat, form, named)| match (request.form, named) {
        (Some(asked), _) => (cat, prefs::form_at_most(asked, &cat.forms)),
        (None, true) => (cat, form),
        (None, false) => (cat, leveled(cat, form, request)),
    })
}

pub(crate) fn enemy_of<'a>(library: &'a Library, request: &Request) -> Option<&'a EnemyEntry> {
    match &request.unit {
        Unit::Id(id, _) => library.enemy(*id),
        Unit::Name(name) => library.find_enemy(name),
        Unit::Code(_) => None,
    }
}

fn landed(library: &Library, prefs: &Prefs, kind: Kind, request: &Request) -> Landing {
    match kind {
        Kind::Cat => cat_of(library, prefs, request).filter(|(cat, form)| cat.forms.get(*form).copied().unwrap_or(false)).map_or(Landing::Nowhere, |(cat, form)| Landing::One(cat.display_name(form))),
        Kind::Enemy => enemy_of(library, request).map_or(Landing::Nowhere, |enemy| Landing::One(enemy.display_name())),
        Kind::Stage | Kind::Map => {
            let found = hits(library, kind, &request.unit, fuzzy::CLOSENESS, prefs);
            let best = found.first().map(|hit| hit.score);
            let mut tied = found.into_iter().filter(|hit| Some(hit.score) == best);

            match (tied.next(), tied.next()) {
                (None, _) => Landing::Nowhere,
                (Some(only), None) => Landing::One(if only.label.trim().is_empty() { only.value } else { only.label }),
                (Some(_), Some(_)) => Landing::Several,
            }
        }
    }
}

pub(crate) fn landing(library: &Library, prefs: &Prefs, text: &str) -> Landing {
    match across(library, prefs, text) {
        Found::Unread(reason) => Landing::Unread(reason),
        Found::Nothing => Landing::Nowhere,
        Found::One(kind, request) => landed(library, prefs, kind, &request),
        Found::Several { .. } => Landing::Several,
    }
}

#[cfg(test)]
mod tests {
    // A level only ever brings the form down from the one the person prefers. A level 20 cat
    // has no True form yet, and a level 60 one is not pushed up to Ultra past a True preference.
    #[test]
    fn a_level_lowers_the_form_and_never_raises_it() {
        let all = [true; 4];

        assert_eq!(super::lowered(2, 1, &all), 1);
        assert_eq!(super::lowered(2, 0, &all), 0);
        assert_eq!(super::lowered(2, 3, &all), 2);
        assert_eq!(super::lowered(1, 3, &all), 1);
        assert_eq!(super::lowered(3, 1, &[true, false, true, true]), 0);
    }
}
