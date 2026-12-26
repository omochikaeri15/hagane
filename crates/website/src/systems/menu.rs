use std::path::Path;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use tracing::warn;

use foundry::domains::settings::{ContextScope, EditorMode};
use foundry::systems::editor::{artwork, registry};

use crate::app::Route;
use crate::domains::mods::{self, Caches};
use crate::domains::studio::{self, Unit};
use crate::platform::Platform;
use crate::platform::edit::{Aimed, EditCommand, Maker, Offered, Sight};
use crate::systems::{context, lock, turn};
use crate::widget::Tip;

const GAME_MOUNT: &str = "game";
const READING: &str = "Reading files...";
const NO_ACTIONS_LABEL: &str = "No actions available";
const NO_ACTIONS_NOTICE: &str = "Couldn't find any actions within this Context Scope";
const ARROW: &str = "\u{25b6}";
const CONFIRM_LABEL: &str = "Are You Sure?";
const CONFIRM_SHORT_LABEL: &str = "Confirm?";
const MARGIN: f64 = 8.0;

#[derive(Clone, PartialEq)]
pub(crate) enum Target {
    Edit(Aimed, Sight),
    Animation(Unit, String),
    Page,
}

#[derive(Clone, Copy, PartialEq)]
enum Deed {
    Enter(u32),
    Make(u32),
    Replace(u32),
    Sync(u32),
    Delete(u32),
    Studio(Unit),
}

#[derive(Clone, Copy, PartialEq)]
enum Verb {
    Edit,
    Replace,
    Create,
    Write,
    Sync,
    Delete,
}

impl Verb {
    fn nested(self) -> &'static str {
        match self {
            Verb::Edit => "Edit in app",
            Verb::Replace => "Replace from disk",
            Verb::Create => "Create with sprite",
            Verb::Write => "Create with text",
            Verb::Sync => "Sync from game",
            Verb::Delete => "Delete from mod",
        }
    }

    fn flat(self, name: &str, mount: &str) -> String {
        match self {
            Verb::Edit => format!("Edit \"{name}\" in \"{mount}\""),
            Verb::Replace => format!("Replace \"{name}\" in \"{mount}\""),
            Verb::Create => format!("Create \"{name}\" with sprite in \"{mount}\""),
            Verb::Write => format!("Create \"{name}\" with text in \"{mount}\""),
            Verb::Sync => format!("Sync \"{name}\" with game in \"{mount}\""),
            Verb::Delete => format!("Delete \"{name}\" from \"{mount}\""),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Item {
    label: String,
    deed: Option<Deed>,
    hint: Option<String>,
    children: Vec<Item>,
    asks: Option<&'static str>,
}

impl Item {
    fn act(label: String, deed: Deed) -> Self {
        Self { label, deed: Some(deed), hint: None, children: Vec::new(), asks: None }
    }

    fn idle(label: impl Into<String>, hint: impl Into<String>) -> Self {
        Self { label: label.into(), deed: None, hint: Some(hint.into()), children: Vec::new(), asks: None }
    }

    fn list(label: String, children: Vec<Item>) -> Self {
        Self { label, deed: None, hint: None, children, asks: None }
    }

    fn asking(mut self, asks: bool, words: &'static str) -> Self {
        self.asks = asks.then_some(words);
        self
    }
}

struct Scope {
    name: String,
    verbs: Vec<(Verb, Deed)>,
    owned: bool,
}

impl Scope {
    fn item(&self, label: String, verb: Verb, deed: Deed, mount: &str, words: &'static str) -> Item {
        match (verb, self.owned) {
            (Verb::Delete, false) => Item::idle(label, format!("File does not exist in \"{mount}\"")),
            (Verb::Delete, true) => Item::act(label, deed).asking(true, words),
            (Verb::Replace | Verb::Sync, owned) => Item::act(label, deed).asking(owned, words),
            _ => Item::act(label, deed),
        }
    }
}

struct Payload {
    title: String,
    scopes: Vec<Scope>,
    values: EditorMode,
}

impl Payload {
    fn shared(&self) -> bool {
        self.scopes.len() > 1
    }

    fn short<'a>(&'a self, scope: &'a Scope) -> &'a str {
        match (self.values, self.shared()) {
            (EditorMode::Raw, _) => &scope.name,
            (EditorMode::Resolved, false) => &self.title,
            (EditorMode::Resolved, true) => registry::language(&scope.name).unwrap_or(&scope.name),
        }
    }

    fn full(&self, scope: &Scope) -> String {
        match (self.values, self.shared()) {
            (EditorMode::Raw, _) => scope.name.clone(),
            (EditorMode::Resolved, false) => self.title.clone(),
            (EditorMode::Resolved, true) => registry::language(&scope.name).map_or_else(|| scope.name.clone(), |language| format!("{} ({language})", self.title)),
        }
    }

    fn subject(&self) -> String {
        match (self.scopes.as_slice(), self.values) {
            ([only], _) => self.full(only),
            (_, EditorMode::Resolved) => self.title.clone(),
            (scopes, EditorMode::Raw) => scopes.first().map_or_else(String::new, |first| Path::new(&first.name).file_stem().map_or_else(|| first.name.clone(), |stem| stem.to_string_lossy().into_owned())),
        }
    }

    fn bare(&self, scope: &Scope, mount: &str) -> Vec<Item> {
        scope.verbs.iter().map(|(verb, deed)| scope.item(verb.nested().to_owned(), *verb, *deed, mount, CONFIRM_SHORT_LABEL)).collect()
    }

    fn flat(&self, mount: &str) -> Vec<Item> {
        if let [only] = self.scopes.as_slice() {
            return only.verbs.iter().map(|(verb, deed)| only.item(verb.flat(&self.full(only), mount), *verb, *deed, mount, CONFIRM_LABEL)).collect();
        }

        let mut columns: Vec<(Verb, Vec<(&Scope, Deed)>)> = Vec::new();

        for scope in &self.scopes {
            for (verb, deed) in &scope.verbs {
                match columns.iter_mut().find(|(known, _)| known == verb) {
                    Some((_, listed)) => listed.push((scope, *deed)),
                    None => columns.push((*verb, vec![(scope, *deed)])),
                }
            }
        }

        columns
            .into_iter()
            .filter_map(|(verb, mut listed)| {
                if listed.len() > 1 {
                    let items = listed.into_iter().map(|(scope, deed)| scope.item(self.short(scope).to_owned(), verb, deed, mount, CONFIRM_SHORT_LABEL)).collect();

                    return Some(Item::list(verb.flat(&self.subject(), mount), items));
                }

                listed.pop().map(|(scope, deed)| scope.item(verb.flat(&self.full(scope), mount), verb, deed, mount, CONFIRM_LABEL))
            })
            .collect()
    }

    fn nested(&self, mount: &str) -> Item {
        let lone = self.scopes.iter().all(|scope| scope.verbs.len() == 1);

        match (self.flat(mount).as_mut_slice(), self.scopes.as_slice()) {
            ([only], _) if lone => std::mem::replace(only, Item::list(String::new(), Vec::new())),
            (_, [only]) => Item::list(format!("Manage \"{}\" in \"{mount}\"", self.subject()), self.bare(only, mount)),
            (_, scopes) => Item::list(
                format!("Manage \"{}\" in \"{mount}\"", self.subject()),
                scopes.iter().map(|scope| Item::list(self.short(scope).to_owned(), self.bare(scope, mount))).collect(),
            ),
        }
    }
}

fn gathered(offers: Vec<Offered>, values: EditorMode) -> Vec<Payload> {
    let mut payloads: Vec<Payload> = Vec::new();

    for offer in offers {
        let mut verbs = match offer.picture {
            true => vec![(Verb::Replace, Deed::Replace(offer.leaf))],
            false => vec![(Verb::Edit, Deed::Enter(offer.leaf))],
        };

        match offer.maker {
            Maker::Sprite => verbs.push((Verb::Create, Deed::Make(offer.leaf))),
            Maker::Text => verbs.push((Verb::Write, Deed::Make(offer.leaf))),
            Maker::None => {}
        }

        if offer.sourced {
            verbs.push((Verb::Sync, Deed::Sync(offer.leaf)));
        }

        verbs.push((Verb::Delete, Deed::Delete(offer.leaf)));

        let scope = Scope { name: offer.file.into_string(), verbs, owned: offer.owned };

        match payloads.iter_mut().find(|payload| *payload.title == *offer.title) {
            Some(payload) => payload.scopes.push(scope),
            None => payloads.push(Payload { title: offer.title.into_string(), scopes: vec![scope], values }),
        }
    }

    payloads
}

fn rendered(payloads: &[Payload], mount: &str) -> Vec<Item> {
    match payloads {
        [] => vec![Item::idle(NO_ACTIONS_LABEL, NO_ACTIONS_NOTICE)],
        [only] => only.flat(mount),
        many => many.iter().map(|payload| payload.nested(mount)).collect(),
    }
}

#[derive(Clone, PartialEq)]
struct Shown {
    at: (f64, f64),
    round: u32,
    items: Option<Vec<Item>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Menu {
    shown: Signal<Option<Shown>>,
    round: Signal<u32>,
    reach: Signal<Vec<Target>>,
    opened: Signal<Vec<usize>>,
    armed: Signal<Option<Vec<usize>>>,
}

pub(crate) fn provide() -> Menu {
    use_context_provider(|| Menu { shown: Signal::new(None), round: Signal::new(0), reach: Signal::new(Vec::new()), opened: Signal::new(Vec::new()), armed: Signal::new(None) })
}

fn menu() -> Menu {
    use_context::<Menu>()
}

pub(crate) fn reach(targets: Vec<Target>) {
    let mut held = menu().reach;

    use_effect(use_reactive!(|targets| {
        if *held.peek() != targets {
            held.set(targets);
        }
    }));
    use_drop(move || held.set(Vec::new()));
}

pub(crate) fn page() -> Callback<MouseEvent> {
    let platform = use_context::<Platform>();
    let menu = menu();

    use_callback(move |event: MouseEvent| {
        let broad = context::settings().peek().files.context_scope == ContextScope::Broad;

        if !broad || !platform.host().fine_pointer() || !menu.offers(&Target::Page) {
            return;
        }

        let point = event.data().client_coordinates();

        event.prevent_default();
        event.stop_propagation();
        menu.summon(&platform, (point.x, point.y), Target::Page);
    })
}

impl Menu {
    fn shut(self) {
        let (mut shown, mut opened, mut armed) = (self.shown, self.opened, self.armed);

        if shown.peek().is_some() {
            shown.set(None);
        }

        if armed.peek().is_some() {
            armed.set(None);
        }

        if !opened.peek().is_empty() {
            opened.set(Vec::new());
        }
    }

    fn wanted(self, target: &Target) -> Vec<Target> {
        let broad = context::settings().peek().files.context_scope == ContextScope::Broad;

        match (broad, target) {
            (true, _) => self.reach.peek().clone(),
            (false, Target::Page) => Vec::new(),
            (false, target) => vec![target.clone()],
        }
    }

    fn offers(self, target: &Target) -> bool {
        let wanted = self.wanted(target);

        match mods::state().enabled() {
            Some(_) => !wanted.is_empty(),
            None => wanted.iter().any(|target| matches!(target, Target::Animation(..))),
        }
    }

    fn summon(self, platform: &Platform, at: (f64, f64), target: Target) {
        let (mut shown, mut round, mut opened) = (self.shown, self.round, self.opened);
        let next = round.peek().wrapping_add(1);
        let mounted = mods::state().enabled();
        let settings = context::settings();
        let wanted = self.wanted(&target);
        let mount = mounted.clone().unwrap_or_else(|| GAME_MOUNT.to_owned());
        let animated: Vec<Payload> = wanted
            .iter()
            .filter_map(|target| match target {
                Target::Animation(unit, name) => Some(Payload { title: name.clone(), scopes: vec![Scope { name: name.clone(), verbs: vec![(Verb::Edit, Deed::Studio(*unit))], owned: false }], values: EditorMode::Resolved }),
                _ => None,
            })
            .collect();
        let aimed: Vec<Aimed> = wanted
            .iter()
            .filter_map(|target| match target {
                Target::Edit(aimed, _) => Some(*aimed),
                _ => None,
            })
            .collect();
        let sight = wanted.iter().find_map(|target| match target {
            Target::Edit(_, sight) => Some(sight.clone()),
            _ => None,
        });

        round.set(next);
        opened.set(Vec::new());

        let (Some(sight), Some(_)) = (sight, mounted) else {
            let items = rendered(&animated, &mount);

            return shown.set(Some(Shown { at, round: next, items: Some(items) }));
        };

        shown.set(Some(Shown { at, round: next, items: None }));

        let platform = platform.clone();

        spawn_forever(async move {
            let (config, values) = {
                let held = settings.peek();

                (held.scanner_config(None), held.files.editor_mode)
            };
            let opened = platform.host().edit(EditCommand::Open { config, values }, Box::new(|_| {})).await;
            let offered = match opened {
                Ok(_) => platform.host().edit(EditCommand::Offer { aimed, sight }, Box::new(|_| {})).await,
                Err(fault) => Err(fault),
            };
            let mut payloads = animated;

            match offered {
                Ok(state) => payloads.extend(gathered(state.offers.unwrap_or_default(), values)),
                Err(fault) => warn!("The context menu could not be filled: {fault}"),
            }

            if shown.peek().as_ref().is_some_and(|held| held.round == next) {
                shown.set(Some(Shown { at, round: next, items: Some(rendered(&payloads, &mount)) }));
            }
        });
    }
}

#[component]
pub(crate) fn Aim(target: Target, children: Element) -> Element {
    let platform = use_context::<Platform>();
    let menu = menu();

    rsx! {
        span {
            class: "aim",
            oncontextmenu: move |event| {
                if !platform.host().fine_pointer() || !menu.offers(&target) {
                    return;
                }

                let point = event.data().client_coordinates();

                event.prevent_default();
                event.stop_propagation();
                menu.summon(&platform, (point.x, point.y), target.clone());
            },
            {children}
        }
    }
}

#[component]
fn Rows(items: Vec<Item>, trail: Vec<usize>, press: Callback<Deed>) -> Element {
    let mut opened = menu().opened;
    let mut armed = menu().armed;
    let held = opened();
    let asked = armed();

    rsx! {
        for (at, item) in items.into_iter().enumerate() {
            {
                let mut path = trail.clone();

                path.push(at);

                let folded = !item.children.is_empty();
                let live = folded || item.deed.is_some();
                let unfolded = folded && held.starts_with(&path);
                let (entered, deed) = (path.clone(), item.deed);
                let asking = item.asks.filter(|_| asked.as_ref() == Some(&path));
                let (asks, pressed) = (item.asks.is_some() && asking.is_none(), path.clone());
                let label = asking.unwrap_or(item.label.as_str());
                let row = rsx! {
                    div {
                        class: match (live, asking.is_some()) {
                            (true, true) => "studio-menu-item armed",
                            (true, false) => "studio-menu-item",
                            (false, _) => "studio-menu-item disabled",
                        },
                        onpointerenter: move |_| {
                            let wanted = if folded { entered.clone() } else { entered[..entered.len() - 1].to_vec() };

                            if *opened.peek() != wanted {
                                opened.set(wanted);
                            }
                        },
                        onclick: move |event| {
                            event.stop_propagation();

                            if asks {
                                armed.set(Some(pressed.clone()));

                                return;
                            }

                            if let Some(deed) = deed {
                                press.call(deed);
                            }
                        },
                        span { class: "studio-menu-label", "{label}" }
                        if folded {
                            span { class: "studio-menu-arrow symbols", "{ARROW}" }
                        }
                        if unfolded {
                            div { class: "studio-menu nested",
                                Rows { items: item.children.clone(), trail: path.clone(), press }
                            }
                        }
                    }
                };

                rsx! {
                    div { key: "{at}", class: "studio-menu-seat",
                        match item.hint {
                            Some(words) => rsx! { Tip { text: words, hover: true, {row} } },
                            None => row,
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn Board() -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let lock = lock::lock();
    let caches: Caches = mods::caches();
    let mods_state = mods::state();
    let studio = studio::state();
    let navigator = use_navigator();
    let menu = menu();
    let mut extent: Signal<Option<(f64, f64)>> = use_signal(|| None);
    let press = use_callback({
        let (platform, caches) = (platform.clone(), caches.clone());

        move |deed: Deed| {
            menu.shut();

            if lock.refused() {
                return;
            }

            match deed {
                Deed::Enter(leaf) => mods_state.enter(&platform, &caches, settings, leaf, false),
                Deed::Make(leaf) => mods_state.enter(&platform, &caches, settings, leaf, true),
                Deed::Sync(leaf) => mods_state.tend(&platform, &caches, settings, EditCommand::Place(leaf)),
                Deed::Delete(leaf) => mods_state.tend(&platform, &caches, settings, EditCommand::Remove(leaf)),
                Deed::Replace(leaf) => {
                    let choosing = platform.host().choose_file(artwork::PNG_ACCEPT);
                    let (platform, caches) = (platform.clone(), caches.clone());

                    spawn_forever(async move {
                        match choosing.await {
                            Ok(Some(chosen)) => mods_state.replace(&platform, &caches, settings, leaf, chosen.token),
                            Ok(None) => {}
                            Err(fault) => warn!("A picture could not be picked from the context menu: {fault}"),
                        }
                    });
                }
                Deed::Studio(unit) => {
                    let (platform, caches) = (platform.clone(), caches.clone());
                    let mounted = mods_state.enabled();

                    navigator.push(Route::Studio {});
                    spawn_forever(async move { studio.adopt_unit(&platform, &caches, settings, mounted, unit).await });
                }
            }
        }
    });
    let Some(shown) = (menu.shown)() else {
        return rsx! {};
    };
    let (wide, tall) = extent().unwrap_or_default();
    let (across, down) = turn::turn().extent();
    let left = shown.at.0.min((across - wide - MARGIN).max(MARGIN));
    let top = shown.at.1.min((down - tall - MARGIN).max(MARGIN));

    rsx! {
        div {
            class: "studio-menu-scrim",
            onpointerdown: move |_| menu.shut(),
            oncontextmenu: move |event| {
                event.prevent_default();
                menu.shut();
            },
        }
        div {
            class: "studio-menu",
            style: "left: {left}px; top: {top}px;",
            onmounted: move |event| {
                spawn(async move {
                    if let Ok(rect) = event.get_client_rect().await {
                        extent.set(Some((rect.width(), rect.height())));
                    }
                });
            },
            oncontextmenu: move |event| event.prevent_default(),
            match shown.items {
                None => rsx! { div { class: "studio-menu-item disabled", "{READING}" } },
                Some(items) => rsx! { Rows { items, trail: Vec::new(), press } },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(leaf: u32, title: &str, file: &str, maker: Maker) -> Offered {
        Offered { leaf, title: Box::from(title), file: Box::from(file), maker, picture: file.ends_with(".png"), owned: false, sourced: true }
    }

    fn labels(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.label.as_str()).collect()
    }

    #[test]
    fn a_stage_menu_names_what_it_manages() {
        let offers = vec![
            offer(1, "Stage Settings", "MapStageDataN_000.csv", Maker::None),
            offer(2, "Stage Name", "StageName0_en.csv", Maker::None),
            offer(3, "Stage Name", "StageName0_ja.csv", Maker::None),
            offer(4, "Stage Banner", "mapsn000_00_n_en.png", Maker::Text),
        ];
        let items = rendered(&gathered(offers, EditorMode::Resolved), "mine");

        // several things on the page: each is managed under its own name, as on desktop
        assert_eq!(labels(&items), ["Manage \"Stage Settings\" in \"mine\"", "Manage \"Stage Name\" in \"mine\"", "Manage \"Stage Banner\" in \"mine\""]);
        assert_eq!(labels(&items[0].children), ["Edit in app", "Sync from game", "Delete from mod"]);

        // language copies are told apart by language, each with its own verbs
        assert_eq!(labels(&items[1].children), ["English", "Japanese"]);
        assert_eq!(labels(&items[1].children[0].children), ["Edit in app", "Sync from game", "Delete from mod"]);

        // a picture is replaced from disk and can be made from text
        assert_eq!(labels(&items[2].children), ["Replace from disk", "Create with text", "Sync from game", "Delete from mod"]);
    }

    // the mod has no copy yet: nothing to delete and nothing to ask about
    #[test]
    fn a_file_the_mod_lacks_cannot_be_deleted_and_overwrites_nothing() {
        let items = rendered(&gathered(vec![offer(1, "Abilities", "unit045.csv", Maker::None)], EditorMode::Resolved), "mine");

        assert_eq!(labels(&items), ["Edit \"Abilities\" in \"mine\"", "Sync \"Abilities\" with game in \"mine\"", "Delete \"Abilities\" from \"mine\""]);
        assert!(items[1].deed.is_some() && items[1].asks.is_none());
        assert!(items[2].deed.is_none());
        assert_eq!(items[2].hint.as_deref(), Some("File does not exist in \"mine\""));
    }

    // the mod already holds it: replacing, syncing and deleting all ask first
    #[test]
    fn a_file_the_mod_holds_asks_before_it_is_overwritten_or_deleted() {
        let held = Offered { owned: true, ..offer(8, "Deploy Icon", "uni044_f00.png", Maker::Sprite) };
        let items = rendered(&gathered(vec![held], EditorMode::Resolved), "mine");

        assert_eq!(labels(&items), ["Replace \"Deploy Icon\" in \"mine\"", "Create \"Deploy Icon\" with sprite in \"mine\"", "Sync \"Deploy Icon\" with game in \"mine\"", "Delete \"Deploy Icon\" from \"mine\""]);
        assert_eq!(items.iter().map(|item| item.asks).collect::<Vec<_>>(), [Some(CONFIRM_LABEL), None, Some(CONFIRM_LABEL), Some(CONFIRM_LABEL)]);
    }

    // a file the game does not ship has nothing to sync from
    #[test]
    fn a_file_only_the_mod_has_offers_no_sync() {
        let fresh = Offered { owned: true, sourced: false, ..offer(9, "Abilities", "unit999.csv", Maker::None) };
        let items = rendered(&gathered(vec![fresh], EditorMode::Resolved), "mine");

        assert_eq!(labels(&items), ["Edit \"Abilities\" in \"mine\"", "Delete \"Abilities\" from \"mine\""]);
    }

    #[test]
    fn raw_mode_lists_file_names() {
        let offers = vec![offer(2, "Stage Name", "StageName0_en.csv", Maker::None), offer(3, "Stage Name", "StageName0_ja.csv", Maker::None)];
        let items = rendered(&gathered(offers, EditorMode::Raw), "mine");

        assert_eq!(items[0].label, "Edit \"StageName0_en\" in \"mine\"");
        assert_eq!(items[0].children[1].label, "StageName0_ja.csv");
    }
}
