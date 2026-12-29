use poise::serenity_prelude as serenity;
use tracing::error;

use crate::library::Library;
use crate::people::prefs::Prefs;
use crate::prose::{self, Line};
use crate::request::fuzzy;
use crate::request::alias::{Aliases, Target};
use crate::request::grammar::{self, Backing, Kind, Request, Tune};
use crate::request::lookup::{self, Found, Hit};

use super::{Data, Error, counted, open};
use super::backgrounds::{BACKDROP, backed, serve_background};
use super::feed::{self, REMOVE, SET};
use super::lists::{ABORT, Choice, Rival, VALUE_LIMIT, clipped, mixed, offer, offer_choices};
use super::plates::serve_plate;
use super::popular::{RANKED, on_ranked};
use super::prefix::prefix_of;
use super::presses::refuse;
use super::sounds::{BOSS, THEME, picked as picked_theme, serve_audio, serve_theme};
use super::stages::{HOP, charted, hopped, serve_map, serve_stage};
use super::units::{serve_cat, serve_enemy};
use super::voice::{Voice, waits};

pub(super) const FIND: &str = "find|";
pub(super) const ALIAS: &str = "a";

async fn serve(voice: Voice<'_>, kind: Kind, request: Request) -> Result<(), Error> {
    match kind {
        Kind::Cat => serve_cat(voice, request).await,
        Kind::Enemy => serve_enemy(voice, request).await,
        Kind::Stage => serve_stage(voice, request).await,
        Kind::Map => serve_map(voice, request).await,
    }
}

pub(super) enum Pick {
    Hit(Kind, String),
    Rival(u32, String),
}

pub(super) async fn sought(voice: Voice<'_>, library: &Library, prefs: &Prefs, scope: Scope, request: &Request, missing: &Line) -> Result<Option<(Kind, String)>, Error> {
    let picked = contested(voice, library, prefs, scope, request, |_| Vec::new(), missing).await?;

    Ok(picked.and_then(|pick| match pick {
        Pick::Hit(kind, value) => Some((kind, value)),
        Pick::Rival(..) => None,
    }))
}

pub(super) async fn contested(voice: Voice<'_>, library: &Library, prefs: &Prefs, scope: Scope, request: &Request, rivals: impl FnOnce(&[Hit]) -> Vec<Rival>, missing: &Line) -> Result<Option<Pick>, Error> {
    let kinds = scope.kinds();
    let asked = request.unit.typed();
    let mut found = lookup::among(library, kinds, &request.unit, request.search.unwrap_or(fuzzy::CLOSENESS), prefs);
    let mut rivals = rivals(&found);
    let best = found.first().map(|hit| hit.score).max(rivals.iter().map(|rival| rival.score).max());
    let leading = request.search.map_or_else(Vec::new, |closeness| alias_choices(library, prefs, scope, &asked, closeness, &request.tail));

    if request.search.is_none() {
        found.retain(|hit| Some(hit.score) == best);
        rivals.retain(|rival| Some(rival.score) == best);
    }

    match (request.search.is_some(), found.as_slice(), rivals.as_slice()) {
        (_, [], []) if leading.is_empty() => voice.say(missing.said(prefs.prose)).await.map(|()| None),
        (false, [only], []) => Ok(Some(Pick::Hit(only.kind, only.value.clone()))),
        (false, [], [only]) => Ok(Some(Pick::Rival(only.id, only.choice.0.clone()))),
        (searched, ..) => {
            let line = if searched { &prose::SEARCH_PICK } else { &prose::EITHER_PICK };
            let tails: Vec<(Kind, String)> = kinds.iter().map(|kind| (*kind, request.tail.clone())).collect();
            let labeled = kinds.len() > 1 || !rivals.is_empty();

            offer_choices(voice, line.filled(prefs.prose, &[("name", &asked)]), mixed(labeled, scope.route(), &tails, leading, found, rivals)).await.map(|()| None)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Scope {
    Any,
    Only(Kind),
    Theme,
    Backdrop,
}

impl Scope {
    fn tag(self) -> &'static str {
        match self {
            Scope::Any => "",
            Scope::Only(kind) => kind.tag(),
            Scope::Theme => THEME,
            Scope::Backdrop => BACKDROP,
        }
    }

    pub(super) fn tagged(tag: &str) -> Option<Self> {
        match tag {
            "" => Some(Scope::Any),
            THEME => Some(Scope::Theme),
            BACKDROP => Some(Scope::Backdrop),
            _ => Kind::ALL.into_iter().find(|kind| kind.tag() == tag).map(Scope::Only),
        }
    }

    pub(super) fn kinds(&self) -> &[Kind] {
        match self {
            Scope::Any => &Kind::ALL,
            Scope::Only(kind) => std::slice::from_ref(kind),
            Scope::Theme | Scope::Backdrop => &Kind::PLACES,
        }
    }

    pub(super) fn route(self) -> Option<&'static str> {
        match self {
            Scope::Theme => Some(THEME),
            Scope::Backdrop => Some(BACKDROP),
            Scope::Any | Scope::Only(_) => None,
        }
    }
}

pub(super) fn rerouted(aliases: &Aliases, scope: Scope, text: &str) -> Option<(Scope, String)> {
    match scope {
        Scope::Any => Kind::ALL
            .into_iter()
            .find_map(|kind| grammar::parse(text, kind).ok().and_then(|request| aliases.reroute(&request, &[kind], false)))
            .map(|(kind, text)| (kind.map_or(Scope::Any, Scope::Only), text)),
        Scope::Only(kind) => grammar::parse(text, kind).ok().and_then(|request| aliases.reroute(&request, &[kind], true)).map(|(_, text)| (scope, text)),
        Scope::Theme => match grammar::tune(text).ok()? {
            Tune::Place(request, boss) => aliases.reroute(&request, &Kind::PLACES, true).map(|(_, text)| (scope, if boss { format!("{text} --{BOSS}") } else { text })),
            Tune::Track(..) => None,
        },
        Scope::Backdrop => match grammar::scenery(text).ok()?.subject {
            Backing::Place(request) => aliases.reroute(&request, &Kind::PLACES, true).map(|(_, text)| (scope, text)),
            Backing::Id(..) => None,
        },
    }
}

pub(super) fn chosen(aliases: &Aliases, scope: Scope, key: &str, tail: &str) -> Option<(Scope, String)> {
    let (kind, target) = match aliases.keyed(key)? {
        Target::Typed(target) => (None, target),
        Target::Known(kind, unit) | Target::Original(kind, unit) => (Some(kind), unit),
    };
    let text = match scope {
        Scope::Theme if tail == BOSS => format!("{target} --{BOSS}"),
        Scope::Theme => target.to_owned(),
        _ if tail.is_empty() => target.to_owned(),
        _ => format!("{target} {tail}"),
    };

    Some((kind.filter(|_| scope == Scope::Any).map_or(scope, Scope::Only), text))
}

pub(super) fn told(library: Option<&Library>, prefs: &Prefs, target: Target<'_>) -> String {
    match target {
        Target::Typed(typed) => typed.to_owned(),
        Target::Known(kind, unit) | Target::Original(kind, unit) => {
            let named = library.and_then(|library| grammar::parse(unit, kind).ok().and_then(|request| lookup::hits(library, kind, &request.unit, fuzzy::CLOSENESS, prefs).into_iter().next())).map(|hit| hit.label);

            named.unwrap_or_else(|| format!("{} {unit}", kind.label()))
        }
    }
}

pub(super) fn alias_choices(library: &Library, prefs: &Prefs, scope: Scope, asked: &str, closeness: u32, tail: &str) -> Vec<Choice> {
    prefs
        .aliases
        .close(asked, closeness, scope.kinds())
        .into_iter()
        .map(|row| (clipped(row.name), format!("{ALIAS}{}|{}|{tail}", scope.tag(), row.key), clipped(&format!("Alias • {}", told(Some(library), prefs, row.target)))))
        .filter(|(_, value, _)| value.len() <= VALUE_LIMIT)
        .collect()
}

pub(super) async fn asked(voice: Voice<'_>, scope: Scope, text: &str) -> Result<(), Error> {
    if let Scope::Only(kind @ (Kind::Stage | Kind::Map)) = scope
        && let Some(wanted) = grammar::plate(text)
    {
        return serve_plate(voice, kind, &wanted).await;
    }

    let aliases = voice.data().book.aliases(voice.user().get());

    match rerouted(&aliases, scope, text) {
        Some((scope, text)) => answer(voice, scope, &text).await,
        None => answer(voice, scope, text).await,
    }
}

async fn answer(voice: Voice<'_>, scope: Scope, text: &str) -> Result<(), Error> {
    let unread = match scope {
        Scope::Any => return serve_any(voice, text).await,
        Scope::Only(kind) => match grammar::parse(text, kind) {
            Ok(request) => return serve(voice, kind, request).await,
            Err(reason) => reason,
        },
        Scope::Theme => match grammar::tune(text) {
            Ok(Tune::Track(id, typed)) => return serve_audio(voice, id, typed).await,
            Ok(Tune::Place(request, boss)) => return serve_theme(voice, *request, boss, &prose::NO_TUNE).await,
            Err(reason) => reason,
        },
        Scope::Backdrop => match grammar::scenery(text) {
            Ok(scenery) => return serve_background(voice, scenery).await,
            Err(reason) => reason,
        },
    };

    voice.say(prose::SEE_HELP.filled(voice.prose(), &[("reason", &unread), ("prefix", &prefix_of(voice.data(), voice.user().get()))])).await
}

async fn serve_any(voice: Voice<'_>, text: &str) -> Result<(), Error> {
    let owner = voice.user().get();
    let prefs = voice.data().book.get(owner);
    let (found, wide) = {
        let Some((_guard, library)) = open(voice.data(), &prefs.language).await? else {
            return voice.say(prose::WARMING.said(prefs.prose)).await;
        };
        let wide = lookup::searching(text).map(|(asked, closeness, tail)| (alias_choices(&library, &prefs, Scope::Any, &asked, closeness, &tail), asked)).filter(|(rows, _)| !rows.is_empty());

        (lookup::across(&library, &prefs, text), wide)
    };

    match (found, wide) {
        (Found::Unread(_) | Found::Nothing, Some((rows, asked))) => offer_choices(voice, prose::SEARCH_PICK.filled(prefs.prose, &[("name", &asked)]), rows).await,
        (Found::Unread(reason), None) => voice.say(prose::SEE_HELP.filled(prefs.prose, &[("reason", &reason), ("prefix", &prefix_of(voice.data(), owner))])).await,
        (Found::Nothing, None) => voice.say(prose::NO_UNIT.filled(prefs.prose, &[("word", text.split_whitespace().next().unwrap_or_default()), ("prefix", &prefix_of(voice.data(), owner))])).await,
        (Found::One(kind, request), _) => match prefs.aliases.original(&request, kind).map(|text| grammar::parse(&text, kind)) {
            Some(Ok(original)) => serve(voice, kind, original).await,
            Some(Err(reason)) => voice.say(prose::SEE_HELP.filled(prefs.prose, &[("reason", &reason), ("prefix", &prefix_of(voice.data(), owner))])).await,
            None => serve(voice, kind, request).await,
        },
        (Found::Several { asked, searched, tails, hits }, wide) => {
            let line = if searched { &prose::SEARCH_PICK } else { &prose::EITHER_PICK };

            offer(voice, line.filled(prefs.prose, &[("name", &asked)]), true, &tails, wide.map_or_else(Vec::new, |(rows, _)| rows), hits).await
        }
    }
}

pub(super) async fn on_found(ctx: &serenity::Context, press: &serenity::ComponentInteraction, data: &Data, rest: &str) -> Result<(), Error> {
    let Ok(owner) = rest.parse::<u64>() else { return Ok(()) };

    if press.user.id.get() != owner {
        return refuse(ctx, press, data).await;
    }

    let serenity::ComponentInteractionDataKind::StringSelect { values } = &press.data.kind else { return Ok(()) };
    let Some(picked) = values.first() else { return Ok(()) };
    let voice = Voice::Press(ctx, press, data);

    waits(data).remove(&press.message.id.get());
    press.create_response(ctx, serenity::CreateInteractionResponse::Acknowledge).await?;

    if picked == ABORT {
        return voice.say(prose::SEARCH_ABORT.said(voice.prose())).await;
    }

    if let Some(ranked) = picked.strip_prefix(RANKED) {
        return on_ranked(voice, ranked).await;
    }

    let mut parts = picked.splitn(3, '|');
    let (Some(tag), Some(unit), Some(tail)) = (parts.next(), parts.next(), parts.next()) else { return Ok(()) };
    let label = press.message.components.iter().flat_map(|row| row.components.iter()).find_map(|part| match part {
        serenity::ActionRowComponent::SelectMenu(menu) => menu.options.iter().find(|option| option.value == *picked).map(|option| option.label.as_str()),
        _ => None,
    });
    let kind = Kind::ALL.into_iter().find(|kind| kind.tag() == tag);
    let mapped = tag.strip_prefix(Kind::Map.tag()).filter(|route| [THEME, BACKDROP].contains(route));
    let aliased = tag.strip_prefix(ALIAS).and_then(Scope::tagged).map(|scope| chosen(&data.book.aliases(owner), scope, unit, tail));
    let served = match (aliased, tag, mapped, kind.map(|kind| (kind, grammar::parse(&format!("{unit} {tail}"), kind)))) {
        (Some(Some((scope, text))), ..) => answer(voice, scope, &text).await,
        (Some(None), ..) => voice.say(prose::ALIAS_GONE.said(voice.prose())).await,
        (None, _, Some(route), _) => charted(voice, data, owner, unit, route, tail).await,
        (None, SET | REMOVE, ..) => feed::picked(voice, tag == SET, unit, tail).await,
        (None, THEME, ..) => picked_theme(voice, data, owner, unit, tail == BOSS, label).await.map(|served| counted(voice, served)),
        (None, BACKDROP, ..) => backed(voice, data, owner, unit, tail).await,
        (None, route, ..) if route.starts_with(HOP) => hopped(voice, route, unit).await,
        (None, _, _, Some((kind, Ok(request)))) => serve(voice, kind, request).await,
        (None, _, _, Some((_, Err(reason)))) => voice.say(prose::SEE_HELP.filled(voice.prose(), &[("reason", &reason), ("prefix", &prefix_of(data, owner))])).await,
        (None, _, _, None) => return Ok(()),
    };

    if let Err(err) = served {
        error!(picked, "A search pick failed: {}", err);
        voice.say(prose::FAILED.said(voice.prose())).await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::discord::sounds::STANDARD;

    use super::*;

    // An alias is swapped in before anything is searched, wherever a name can be typed.
    #[test]
    fn an_alias_is_read_wherever_a_name_goes() {
        let mut aliases = Aliases::default();

        aliases.add("sol", "Stories of Legend");

        assert_eq!(rerouted(&aliases, Scope::Any, "sol"), Some((Scope::Any, "Stories of Legend".to_owned())));
        assert_eq!(rerouted(&aliases, Scope::Only(Kind::Map), "SOL -c 3"), Some((Scope::Only(Kind::Map), "Stories of Legend -c 3".to_owned())));
        assert_eq!(rerouted(&aliases, Scope::Theme, "sol -b"), Some((Scope::Theme, "Stories of Legend --boss".to_owned())));
        assert_eq!(rerouted(&aliases, Scope::Backdrop, "sol -x gif -d 800x600"), Some((Scope::Backdrop, "Stories of Legend -x gif -d 800x600".to_owned())));
        assert_eq!(rerouted(&aliases, Scope::Any, "dasli a walk"), Some((Scope::Only(Kind::Cat), "543 a walk".to_owned())), "a built-in one answers as the kind it points at");
        assert_eq!(rerouted(&aliases, Scope::Any, "bun bun"), None, "without a command, a name for the original is settled after the search has picked a kind");
        assert_eq!(rerouted(&aliases, Scope::Only(Kind::Enemy), "bun bun -m 400"), Some((Scope::Only(Kind::Enemy), "24 -m 400".to_owned())));
        assert_eq!(rerouted(&aliases, Scope::Only(Kind::Cat), "bun bun"), None);
        assert_eq!(rerouted(&aliases, Scope::Any, "stories of legend"), None);
        assert_eq!(rerouted(&aliases, Scope::Backdrop, "12"), None);
    }

    // A pick from a search list finds the alias again by its key, in the place the search was made.
    #[test]
    fn a_picked_alias_runs_where_it_was_listed() {
        let mut aliases = Aliases::default();

        aliases.add("sol", "Stories of Legend");

        for scope in [Scope::Any, Scope::Only(Kind::Cat), Scope::Only(Kind::Enemy), Scope::Only(Kind::Stage), Scope::Only(Kind::Map), Scope::Theme, Scope::Backdrop] {
            let tag = format!("{ALIAS}{}", scope.tag());

            assert!(tag.strip_prefix(ALIAS).and_then(Scope::tagged) == Some(scope));
            assert!(!Kind::ALL.iter().any(|kind| kind.tag() == tag) && ![THEME, BACKDROP].contains(&tag.as_str()), "{tag} is already a pick of another sort");
        }

        assert_eq!(chosen(&aliases, Scope::Theme, "sol", BOSS), Some((Scope::Theme, "Stories of Legend --boss".to_owned())));
        assert_eq!(chosen(&aliases, Scope::Theme, "sol", STANDARD), Some((Scope::Theme, "Stories of Legend".to_owned())));
        assert_eq!(chosen(&aliases, Scope::Any, "dasli", "-l 50"), Some((Scope::Only(Kind::Cat), "543 -l 50".to_owned())));
        assert_eq!(chosen(&aliases, Scope::Any, "gone", ""), None);
    }
}
