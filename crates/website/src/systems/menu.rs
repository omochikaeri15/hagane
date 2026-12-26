use std::collections::HashMap;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use tracing::warn;

use foundry::domains::settings::ContextScope;
use foundry::systems::editor::tables::ANIMATION_TITLE;
use foundry::systems::editor::{artwork, registry};

use crate::app::Route;
use crate::domains::mods::{self, Caches};
use crate::domains::studio::{self, Unit};
use crate::platform::Platform;
use crate::platform::edit::{Aimed, EditCommand, Fate, Made, Maker, Offered, Reel, Sight, Slot};
use crate::systems::{context, lock, turn};
use crate::widget::Tip;

const GAME_MOUNT: &str = "game";
const READING: &str = "Reading files...";
const NO_ACTIONS_LABEL: &str = "No actions available";
const NO_ACTIONS_NOTICE: &str = "Couldn't find any actions within this Context Scope";
const ARROW: &str = "\u{25b6}";
const CONFIRM_LABEL: &str = "Are You Sure?";
const CONFIRM_SHORT_LABEL: &str = "Confirm?";
const SHIPPED_NOTICE: &str = "The game ships this one, and a Mod can't hide a file the game ships";
const FRAME: f64 = 4.4;
const SUBMENU_GAP: f64 = 1.7;

#[derive(Clone, PartialEq)]
pub(crate) enum Target {
    Edit(Aimed, Sight),
    Make(Sight),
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
    Craft(Slot),
    Studio(Unit),
    SyncFile(u32),
    DropFile(u32),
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
    label: Option<String>,
    verbs: Vec<(Verb, Deed)>,
    owned: bool,
    picks: Vec<(String, Deed)>,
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
}

impl Payload {
    fn shared(&self) -> bool {
        self.scopes.len() > 1
    }

    fn short<'a>(&'a self, scope: &'a Scope) -> &'a str {
        match (scope.label.as_deref(), self.shared()) {
            (Some(label), _) => label,
            (None, false) => &self.title,
            (None, true) => registry::language(&scope.name).unwrap_or(&scope.name),
        }
    }

    fn full(&self, scope: &Scope) -> String {
        match (scope.label.as_deref(), self.shared()) {
            (Some(label), _) => label.to_owned(),
            (None, false) => self.title.clone(),
            (None, true) => registry::language(&scope.name).map_or_else(|| scope.name.clone(), |language| format!("{} ({language})", self.title)),
        }
    }

    fn subject(&self) -> String {
        match self.scopes.as_slice() {
            [only] => self.full(only),
            _ => self.title.clone(),
        }
    }

    fn listed(&self) -> bool {
        self.scopes.iter().any(|scope| !scope.picks.is_empty())
    }

    fn bare(&self, scope: &Scope, mount: &str) -> Vec<Item> {
        let picked = scope.picks.iter().map(|(label, deed)| Item::act(label.clone(), *deed));

        picked.chain(scope.verbs.iter().map(|(verb, deed)| scope.item(verb.nested().to_owned(), *verb, *deed, mount, CONFIRM_SHORT_LABEL))).collect()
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
        let lone = !self.listed() && self.scopes.iter().all(|scope| scope.verbs.len() == 1);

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

fn gathered(offers: Vec<Offered>) -> Vec<Payload> {
    let mut payloads: Vec<Payload> = Vec::new();

    for offer in offers {
        let mut verbs = match (offer.picture, offer.entry.is_some()) {
            (true, _) => vec![(Verb::Replace, Deed::Replace(offer.leaf))],
            (false, false) => vec![(Verb::Edit, Deed::Enter(offer.leaf))],
            (false, true) => Vec::new(),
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

        let picks: Vec<(String, Deed)> = offer.entry.map(|entry| (entry.into_string(), Deed::Enter(offer.leaf))).into_iter().collect();
        let scope = Scope { name: offer.file.into_string(), label: offer.label.map(String::from), verbs, owned: offer.owned, picks };

        match payloads.iter_mut().find(|payload| *payload.title == *offer.title) {
            Some(payload) => match payload.scopes.iter_mut().find(|known| !scope.picks.is_empty() && known.name == scope.name) {
                Some(known) => known.picks.extend(scope.picks),
                None => payload.scopes.push(scope),
            },
            None => payloads.push(Payload { title: offer.title.into_string(), scopes: vec![scope] }),
        }
    }

    payloads
}

fn reeled(unit: Unit, reels: &[Reel]) -> Payload {
    let scopes = reels
        .iter()
        .enumerate()
        .map(|(at, reel)| {
            let lone = reel.title.as_ref().filter(|title| reels.iter().filter(|other| other.title.as_ref() == Some(*title)).count() == 1);
            let mut verbs = vec![(Verb::Edit, Deed::Studio(unit))];

            if reel.sourced {
                verbs.push((Verb::Sync, Deed::SyncFile(at as u32)));
            }

            verbs.push((Verb::Delete, Deed::DropFile(at as u32)));

            Scope { name: reel.file.to_string(), label: lone.map(|title| title.to_string()), verbs, owned: reel.owned, picks: Vec::new() }
        })
        .collect();

    Payload { title: ANIMATION_TITLE.to_owned(), scopes }
}

fn sighted(unit: Unit) -> Sight {
    match unit {
        Unit::Cat(id, form) => Sight { cat: Some(id), form: form as u32, ..Sight::default() },
        Unit::Enemy(id) => Sight { enemy: Some(id), ..Sight::default() },
    }
}

fn eclipsed(pressed: &Target, other: &Target) -> bool {
    match (pressed, other) {
        (Target::Edit(Aimed::CatCombo(_), near), Target::Edit(Aimed::CatCombos | Aimed::CatExplanation, far)) => near == far,
        _ => false,
    }
}

fn crafted(makes: Vec<Made>, mount: &str) -> Vec<Item> {
    makes
        .into_iter()
        .map(|made| {
            let (verb, noun) = (if made.slot.adds() { "New" } else { "Remove" }, made.slot.noun());

            match (made.fate, made.slot.adds()) {
                (Fate::Barred(notice), _) => Item::idle(format!("{verb} {noun}"), notice),
                (Fate::Ready | Fate::Shipped, true) => Item::act(format!("New \"{}\"", made.subject), Deed::Craft(made.slot)),
                (Fate::Shipped, false) => Item::idle(format!("Remove \"{}\" from \"{mount}\"", made.subject), SHIPPED_NOTICE),
                (Fate::Ready, false) => Item::act(format!("Remove \"{}\" from \"{mount}\"", made.subject), Deed::Craft(made.slot)).asking(true, CONFIRM_LABEL),
            }
        })
        .collect()
}

fn listed(crafts: Vec<Item>, payloads: &[Payload], mount: &str) -> Vec<Item> {
    match (crafts.is_empty(), payloads.is_empty()) {
        (false, true) => crafts,
        _ => crafts.into_iter().chain(rendered(payloads, mount)).collect(),
    }
}

fn rendered(payloads: &[Payload], mount: &str) -> Vec<Item> {
    match payloads {
        [] => vec![Item::idle(NO_ACTIONS_LABEL, NO_ACTIONS_NOTICE)],
        [only] if !only.listed() => only.flat(mount),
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
    aside: Signal<Vec<Target>>,
    opened: Signal<Vec<usize>>,
    armed: Signal<Option<Vec<usize>>>,
    crafting: Signal<Option<Sight>>,
    rig: Signal<Vec<Box<str>>>,
}

pub(crate) fn provide() -> Menu {
    use_context_provider(|| Menu { shown: Signal::new(None), round: Signal::new(0), reach: Signal::new(Vec::new()), aside: Signal::new(Vec::new()), opened: Signal::new(Vec::new()), armed: Signal::new(None), crafting: Signal::new(None), rig: Signal::new(Vec::new()) })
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

pub(crate) fn aside(targets: Vec<Target>) {
    let mut held = menu().aside;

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
        if !platform.host().fine_pointer() || !menu.offers(&Target::Page) {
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
        let carded = matches!(target, Target::Edit(Aimed::CatCombo(_), _));
        let mut held: Vec<Target> = match broad {
            true => self.reach.peek().iter().chain(self.aside.peek().iter()).filter(|other| !eclipsed(target, other)).cloned().collect(),
            false => self
                .reach
                .peek()
                .iter()
                .filter_map(|other| match other {
                    Target::Edit(Aimed::CatCombos, sight) if !carded => Some(Target::Edit(Aimed::CatComboless, sight.clone())),
                    _ => None,
                })
                .collect(),
        };

        if *target != Target::Page && !held.contains(target) {
            held.push(target.clone());
        }

        held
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
                Target::Animation(unit, name) => Some(Payload { title: ANIMATION_TITLE.to_owned(), scopes: vec![Scope { name: name.clone(), label: None, verbs: vec![(Verb::Edit, Deed::Studio(*unit))], owned: false, picks: Vec::new() }] }),
                _ => None,
            })
            .collect();
        let own = match &target {
            Target::Edit(_, sight) => Some(sight.clone()),
            _ => None,
        };
        let crafting = wanted.iter().find_map(|held| match held {
            Target::Make(sight) => Some(sight.clone()),
            _ => None,
        });
        let rigged = wanted.iter().find_map(|held| match held {
            Target::Animation(unit, _) => Some(*unit),
            _ => None,
        });
        let (mut kept, mut rig) = (self.crafting, self.rig);

        kept.set(crafting.clone());
        rig.set(Vec::new());
        let mut asked: Vec<(Sight, Vec<Aimed>)> = Vec::new();

        for held in &wanted {
            let Target::Edit(aimed, sight) = held else {
                continue;
            };

            match asked.iter_mut().find(|(known, _)| known == sight) {
                Some((_, listed)) => listed.push(*aimed),
                None => asked.push((sight.clone(), vec![*aimed])),
            }
        }

        round.set(next);
        opened.set(Vec::new());

        if (asked.is_empty() && crafting.is_none() && rigged.is_none()) || mounted.is_none() {
            let items = rendered(&animated, &mount);

            return shown.set(Some(Shown { at, round: next, items: Some(items) }));
        }

        shown.set(Some(Shown { at, round: next, items: None }));

        let platform = platform.clone();

        spawn_forever(async move {
            let config = settings.peek().scanner_config(None);
            let mut near: Vec<Offered> = Vec::new();
            let mut wide: Vec<Offered> = Vec::new();

            if let Err(fault) = platform.host().edit(EditCommand::Open { config }, Box::new(|_| {})).await {
                warn!("The context menu could not be filled: {fault}");
            } else {
                for (sight, aimed) in asked {
                    let pressed = own.as_ref() == Some(&sight);

                    match platform.host().edit(EditCommand::Offer { aimed, sight }, Box::new(|_| {})).await {
                        Ok(state) if pressed => near.extend(state.offers.unwrap_or_default()),
                        Ok(state) => wide.extend(state.offers.unwrap_or_default()),
                        Err(fault) => warn!("The context menu could not be filled: {fault}"),
                    }
                }
            }

            let makes = match crafting {
                Some(sight) => platform.host().edit(EditCommand::Making(sight), Box::new(|_| {})).await.map_or_else(
                    |fault| {
                        warn!("The context menu could not list what can be made: {fault}");

                        Vec::new()
                    },
                    |state| state.makes.unwrap_or_default(),
                ),
                None => Vec::new(),
            };
            let reels = match rigged {
                Some(unit) => platform.host().edit(EditCommand::Rig(sighted(unit)), Box::new(|_| {})).await.map_or_else(
                    |fault| {
                        warn!("The context menu could not list the animation's files: {fault}");

                        Vec::new()
                    },
                    |state| state.rig.unwrap_or_default(),
                ),
                None => Vec::new(),
            };
            let mut payloads = match (rigged, reels.is_empty()) {
                (Some(unit), false) => vec![reeled(unit, &reels)],
                _ => animated,
            };

            payloads.extend(gathered(merged(near, wide)));

            if shown.peek().as_ref().is_some_and(|held| held.round == next) {
                rig.set(reels.into_iter().map(|reel| reel.file).collect());
            }

            if shown.peek().as_ref().is_some_and(|held| held.round == next) {
                shown.set(Some(Shown { at, round: next, items: Some(listed(crafted(makes, &mount), &payloads, &mount)) }));
            }
        });
    }
}

fn merged(near: Vec<Offered>, wide: Vec<Offered>) -> Vec<Offered> {
    let mut held = near;
    let claimed = held.len();

    for offer in wide {
        if !held[..claimed].iter().any(|known| known.title == offer.title) && !held.iter().any(|known| known.title == offer.title && known.file == offer.file) {
            held.push(offer);
        }
    }

    held
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cascade {
    Right,
    Left,
}

type Extent = (f64, f64);
type Sizes = HashMap<Vec<usize>, Extent>;

fn anchored(anchor: Extent, size: Extent, bounds: Extent) -> Extent {
    let flip = |start: f64, extent: f64, limit: f64| if start + extent <= limit { start } else { (start - extent).max(0.0) };

    (flip(anchor.0, size.0, bounds.0), flip(anchor.1, size.1, bounds.1))
}

fn chosen(origin: f64, main: f64, span: f64, bounds: f64) -> Cascade {
    if origin + main + span <= bounds {
        return Cascade::Right;
    }

    if origin - span >= 0.0 {
        return Cascade::Left;
    }

    if origin + main / 2.0 <= bounds / 2.0 { Cascade::Right } else { Cascade::Left }
}

fn beside(cascade: Cascade, at: Extent, span: Extent, size: Extent, top: f64, bounds: Extent) -> Extent {
    let x = match cascade {
        Cascade::Right => at.0 + span.0 + SUBMENU_GAP,
        Cascade::Left => at.0 - size.0 - SUBMENU_GAP,
    };

    (x, (at.1 + top).min((bounds.1 - size.1).max(0.0)))
}

fn reach_of(item: &Item, path: &[usize], sizes: &Sizes) -> f64 {
    if item.children.is_empty() {
        return 0.0;
    }

    let deepest = item
        .children
        .iter()
        .enumerate()
        .map(|(at, child)| {
            let mut inner = path.to_vec();

            inner.push(at);
            reach_of(child, &inner, sizes)
        })
        .fold(0.0_f64, f64::max);

    sizes.get(path).map_or(0.0, |size| size.0) + SUBMENU_GAP + deepest
}

fn laid(items: &[Item], trail: &[usize], sizes: &Sizes, anchor: Extent, bounds: Extent) -> Vec<(Vec<usize>, Extent)> {
    let Some(main) = sizes.get(&Vec::new()).copied() else {
        return Vec::new();
    };
    let origin = anchored(anchor, main, bounds);
    let branch = trail.first().and_then(|at| items.get(*at).map(|item| reach_of(item, &[*at], sizes))).unwrap_or_default();
    let cascade = chosen(origin.0, main.0, branch, bounds.0);
    let mut placed = vec![(Vec::new(), origin)];
    let mut parent = (items, origin, main);

    for level in 0..trail.len() {
        let (above, at, span) = parent;
        let index = trail[level];
        let path = trail[..=level].to_vec();
        let (Some(item), Some(size)) = (above.get(index).filter(|item| !item.children.is_empty()), sizes.get(&path).copied()) else {
            break;
        };
        let pitch = (span.1 - FRAME * 2.0) / above.len().max(1) as f64;
        let seat = beside(cascade, at, span, size, FRAME + pitch * index as f64, bounds);

        placed.push((path, seat));
        parent = (item.children.as_slice(), seat, size);
    }

    placed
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
fn Probe(items: Vec<Item>, path: Vec<usize>, sizes: Signal<Sizes>) -> Element {
    let held = path.clone();

    rsx! {
        div {
            class: "studio-menu probe",
            onmounted: move |event| {
                let path = held.clone();
                let mut sizes = sizes;

                spawn(async move {
                    if let Ok(rect) = event.get_client_rect().await {
                        sizes.write().insert(path, (rect.width(), rect.height()));
                    }
                });
            },
            for (at, item) in items.iter().enumerate() {
                div { key: "{at}", class: "studio-menu-item",
                    span { class: "studio-menu-label", "{item.label}" }
                    if !item.children.is_empty() {
                        span { class: "studio-menu-arrow symbols", "{ARROW}" }
                    }
                }
            }
        }
        for (at, item) in items.into_iter().enumerate().filter(|(_, item)| !item.children.is_empty()) {
            {
                let mut inner = path.clone();

                inner.push(at);

                rsx! {
                    Probe { key: "{at}", items: item.children, path: inner, sizes }
                }
            }
        }
    }
}

#[component]
fn Panel(items: Vec<Item>, trail: Vec<usize>, at: Extent, press: Callback<Deed>) -> Element {
    let mut opened = menu().opened;
    let mut armed = menu().armed;
    let asked = armed();

    rsx! {
        div {
            class: "studio-menu",
            style: "left: {at.0}px; top: {at.1}px;",
            oncontextmenu: move |event| event.prevent_default(),
            for (index, item) in items.into_iter().enumerate() {
                {
                    let mut path = trail.clone();

                    path.push(index);

                    let folded = !item.children.is_empty();
                    let live = folded || item.deed.is_some();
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
                        }
                    };

                    rsx! {
                        div { key: "{index}", class: "studio-menu-seat",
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
    let mut sizes: Signal<Sizes> = use_signal(HashMap::new);
    let mut seen = use_signal(String::new);
    let mut settled: Signal<Option<(u32, Vec<Item>, Sizes)>> = use_signal(|| None);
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
                Deed::Craft(slot) => {
                    if let Some(sight) = menu.crafting.peek().clone() {
                        mods_state.tend(&platform, &caches, settings, EditCommand::Make { sight, slot });
                    }
                }
                Deed::SyncFile(at) | Deed::DropFile(at) => {
                    let named = menu.rig.peek().get(at as usize).cloned();

                    if let Some(name) = named {
                        let command = if matches!(deed, Deed::SyncFile(_)) { EditCommand::PlaceFile(name) } else { EditCommand::RemoveFile(name) };

                        mods_state.tend(&platform, &caches, settings, command);
                    }
                }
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
    let stamp = format!("{}-{}", shown.round, shown.items.is_some());

    if *seen.peek() != stamp {
        seen.set(stamp.clone());
        sizes.set(HashMap::new());
    }

    let items = shown.items.clone().unwrap_or_else(|| vec![Item { label: READING.to_owned(), deed: None, hint: None, children: Vec::new(), asks: None }]);
    let trail = (menu.opened)();
    let measured = sizes.read().contains_key(&Vec::new());

    if measured && settled.peek().as_ref().is_none_or(|(round, held, known)| *round != shown.round || *held != items || *known != *sizes.peek()) {
        settled.set(Some((shown.round, items.clone(), sizes.peek().clone())));
    }

    let held = settled.read().clone().filter(|(round, _, _)| !measured && *round == shown.round);
    let (drawn, known) = match held {
        Some((_, drawn, known)) => (drawn, known),
        None => (items.clone(), sizes.read().clone()),
    };
    let panels: Vec<(Vec<usize>, Extent, Vec<Item>)> = laid(&drawn, &trail, &known, shown.at, turn::turn().extent())
        .into_iter()
        .filter_map(|(path, at)| {
            let listed = path.iter().try_fold(drawn.as_slice(), |level, index| level.get(*index).map(|item| item.children.as_slice()))?.to_vec();

            Some((path, at, listed))
        })
        .collect();

    rsx! {
        div {
            class: "studio-menu-scrim",
            onpointerdown: move |_| menu.shut(),
            oncontextmenu: move |event| {
                event.prevent_default();
                menu.shut();
            },
        }
        for held in std::iter::once(stamp.clone()) {
            Probe { key: "{held}", items: items.clone(), path: Vec::new(), sizes }
        }
        for (path, at, listed) in panels {
            Panel { key: "{path:?}", items: listed, trail: path, at, press }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(leaf: u32, title: &str, file: &str, maker: Maker) -> Offered {
        Offered { leaf, title: Box::from(title), label: None, entry: None, file: Box::from(file), maker, picture: file.ends_with(".png"), owned: false, sourced: true }
    }

    fn sized(pairs: &[(&[usize], Extent)]) -> Sizes {
        pairs.iter().map(|(path, size)| (path.to_vec(), *size)).collect()
    }

    fn nest(label: &str, children: Vec<Item>) -> Item {
        Item::list(label.to_owned(), children)
    }

    fn leaf(label: &str) -> Item {
        Item::act(label.to_owned(), Deed::Enter(0))
    }

    fn reel(title: Option<&str>, file: &str, owned: bool, sourced: bool) -> Reel {
        Reel { title: title.map(Box::from), file: Box::from(file), owned, sourced }
    }

    // a combo list is one Manage entry: every combo is its own button, then what can be done to the file
    #[test]
    fn a_combo_list_puts_every_combo_under_one_manage_entry() {
        let setup = |leaf: u32, entry: &str| Offered { entry: Some(Box::from(entry)), ..offer(leaf, "Cat Combos", "NyancomboData.csv", Maker::None) };
        let name = |leaf: u32, file: &str, entry: &str| Offered { entry: Some(Box::from(entry)), ..offer(leaf, "Combo Names", file, Maker::None) };
        let held = gathered(vec![setup(1, "Create new combo"), setup(2, "Cat Army"), name(3, "Nyancombo_en.csv", "Cat Army"), name(4, "Nyancombo_de.csv", "Katzenarmee")]);

        assert_eq!(held.len(), 2);
        assert_eq!(held[0].scopes.len(), 1, "one file, two combos");

        let lone = rendered(&held[..1], "My Mod");
        let labels: Vec<&str> = lone[0].children.iter().map(|item| item.label.as_str()).collect();

        assert_eq!(lone.len(), 1, "a list never spreads flat across the menu");
        assert_eq!(lone[0].label, "Manage \"Cat Combos\" in \"My Mod\"");
        assert_eq!(labels, ["Create new combo", "Cat Army", "Sync from game", "Delete from mod"]);
        assert!(lone[0].children[1].deed == Some(Deed::Enter(2)));

        let names = held[1].nested("My Mod");

        assert_eq!(names.children.iter().map(|item| item.label.as_str()).collect::<Vec<_>>(), ["English", "German"]);
        assert_eq!(names.children[1].children[0].label, "Katzenarmee", "named in that file's own language");
    }

    // each rig file is its own entry, named by what it is; two files with one title fall back to their file names
    #[test]
    fn an_animation_lists_its_files_with_edit_sync_and_delete() {
        let reels = [reel(Some("Sprite Sheet"), "044_f.png", true, true), reel(Some("Extra Animation"), "044_f04.maanim", false, true), reel(Some("Extra Animation"), "044_f05.maanim", false, false)];
        let held = reeled(Unit::Cat(44, 0), &reels);

        assert_eq!(held.title, "Animation");
        assert_eq!(held.short(&held.scopes[0]), "Sprite Sheet");
        assert_eq!(held.short(&held.scopes[1]), "044_f04.maanim");
        assert!(held.scopes[0].verbs.iter().map(|(verb, _)| *verb).eq([Verb::Edit, Verb::Sync, Verb::Delete]));
        assert!(held.scopes[2].verbs.iter().map(|(verb, _)| *verb).eq([Verb::Edit, Verb::Delete]), "the game has no copy to sync from");
        assert!(held.scopes[1].verbs.contains(&(Verb::Sync, Deed::SyncFile(1))));

        let listed = held.nested("My Mod");

        assert_eq!(listed.label, "Manage \"Animation\" in \"My Mod\"");
        assert_eq!(listed.children.len(), 3);
        assert_eq!(listed.children[0].children[2].asks, Some(CONFIRM_SHORT_LABEL), "deleting the mod's sheet asks first");
        assert!(listed.children[1].children[2].deed.is_none(), "nothing to delete where the mod has no copy");
    }

    // a right-click on a combo card is about that combo: the tab's own combo and description entries step aside
    #[test]
    fn a_combo_card_hides_the_tabs_combo_and_description_entries() {
        let sight = Sight { cat: Some(44), ..Sight::default() };
        let card = Target::Edit(Aimed::CatCombo(7), sight.clone());

        assert!(eclipsed(&card, &Target::Edit(Aimed::CatCombos, sight.clone())));
        assert!(eclipsed(&card, &Target::Edit(Aimed::CatExplanation, sight.clone())));
        assert!(!eclipsed(&card, &Target::Edit(Aimed::CatIcon, sight.clone())));
        assert!(!eclipsed(&card, &Target::Edit(Aimed::CatCombos, Sight { cat: Some(45), ..Sight::default() })));
        assert!(!eclipsed(&Target::Edit(Aimed::CatIcon, sight.clone()), &Target::Edit(Aimed::CatCombos, sight)));
    }

    // a menu that would run off the right or the bottom opens to the other side of the cursor
    #[test]
    fn the_menu_flips_at_the_edges_of_the_window() {
        assert_eq!(anchored((100.0, 100.0), (200.0, 150.0), (800.0, 600.0)), (100.0, 100.0));
        assert_eq!(anchored((700.0, 500.0), (200.0, 150.0), (800.0, 600.0)), (500.0, 350.0));
        assert_eq!(anchored((100.0, 100.0), (200.0, 150.0), (150.0, 120.0)), (0.0, 0.0));
    }

    // a submenu sits a hair off its parent, level with the row that opened it
    #[test]
    fn a_submenu_sits_beside_its_row_without_touching_the_parent() {
        let items = vec![leaf("One"), nest("Two", vec![leaf("A"), leaf("B")]), leaf("Three")];
        let sizes = sized(&[(&[], (200.0, 77.2)), (&[1], (120.0, 54.4))]);
        let placed = laid(&items, &[1], &sizes, (100.0, 100.0), (800.0, 600.0));

        assert_eq!(placed.len(), 2);
        assert_eq!(placed[0], (Vec::new(), (100.0, 100.0)));
        assert!((placed[1].1.0 - (300.0 + SUBMENU_GAP)).abs() < 1e-9, "its left edge clears the parent by the gap");
        assert!((placed[1].1.1 - (100.0 + FRAME + 22.8)).abs() < 1e-6, "its top is the second row's top");
    }

    // no room on the right for the whole branch: every level opens leftward
    #[test]
    fn a_branch_with_no_room_on_the_right_opens_left() {
        let items = vec![nest("Two", vec![nest("Deep", vec![leaf("A")])])];
        let sizes = sized(&[(&[], (200.0, 31.6)), (&[0], (150.0, 31.6)), (&[0, 0], (150.0, 31.6))]);
        let placed = laid(&items, &[0, 0], &sizes, (450.0, 100.0), (800.0, 600.0));

        assert_eq!(placed[0].1.0, 450.0);
        assert!((placed[1].1.0 - (450.0 - 150.0 - SUBMENU_GAP)).abs() < 1e-9);
        assert!(placed[2].1.0 < placed[1].1.0, "the next level keeps going left");
        assert_eq!(chosen(450.0, 200.0, 150.0 + SUBMENU_GAP, 810.0), Cascade::Right, "one level alone would have fit");
    }

    // a submenu near the bottom is lifted so it stays on screen
    #[test]
    fn a_submenu_is_lifted_to_stay_inside_the_window() {
        assert_eq!(beside(Cascade::Right, (100.0, 500.0), (200.0, 80.0), (120.0, 200.0), 30.0, (800.0, 600.0)).1, 400.0);
    }

    // the row that was clicked wins over the selection for whatever it offers
    #[test]
    fn a_row_keeps_its_own_entries_over_the_selections() {
        let near = vec![Offered { label: Some(Box::from("Normal Banner")), ..offer(1, "Banners", "udi010_f.png", Maker::Sprite) }];
        let wide = vec![offer(2, "Banners", "udi044_f.png", Maker::Sprite), offer(3, "Abilities", "unit045.csv", Maker::None), offer(4, "Abilities", "unit045.csv", Maker::None)];
        let held = merged(near, wide);

        assert_eq!(held.iter().map(|offer| offer.leaf).collect::<Vec<_>>(), [1, 3]);
    }

    // the stage list offers what desktop does: a new one, or the last one gone, each with its reason when it cannot
    #[test]
    fn making_entries_follow_what_the_worker_allows() {
        let makes = vec![
            Made { slot: Slot::AddStage, subject: Box::from("Stage 05"), fate: Fate::Ready },
            Made { slot: Slot::AddMap, subject: Box::from(""), fate: Fate::Barred(Box::from("no room")) },
            Made { slot: Slot::DropStage, subject: Box::from("Stage 04"), fate: Fate::Ready },
            Made { slot: Slot::DropMap, subject: Box::from("Map 003"), fate: Fate::Shipped },
        ];
        let items = crafted(makes, "mine");

        assert_eq!(labels(&items), ["New \"Stage 05\"", "New map", "Remove \"Stage 04\" from \"mine\"", "Remove \"Map 003\" from \"mine\""]);
        assert!(items[0].deed.is_some() && items[0].asks.is_none());
        assert_eq!(items[1].hint.as_deref(), Some("no room"));
        assert_eq!(items[2].asks, Some(CONFIRM_LABEL), "removing asks first");
        assert!(items[3].deed.is_none(), "one the game ships cannot be removed by a mod");

        let alone = listed(crafted(vec![Made { slot: Slot::AddStage, subject: Box::from("Stage 01"), fate: Fate::Ready }], "mine"), &[], "mine");

        assert_eq!(labels(&alone), ["New \"Stage 01\""], "nothing else to list adds no filler entry");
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
        let items = rendered(&gathered(offers), "mine");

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
        let items = rendered(&gathered(vec![offer(1, "Abilities", "unit045.csv", Maker::None)]), "mine");

        assert_eq!(labels(&items), ["Edit \"Abilities\" in \"mine\"", "Sync \"Abilities\" with game in \"mine\"", "Delete \"Abilities\" from \"mine\""]);
        assert!(items[1].deed.is_some() && items[1].asks.is_none());
        assert!(items[2].deed.is_none());
        assert_eq!(items[2].hint.as_deref(), Some("File does not exist in \"mine\""));
    }

    // the mod already holds it: replacing, syncing and deleting all ask first
    #[test]
    fn a_file_the_mod_holds_asks_before_it_is_overwritten_or_deleted() {
        let held = Offered { owned: true, ..offer(8, "Deploy Icon", "uni044_f00.png", Maker::Sprite) };
        let items = rendered(&gathered(vec![held]), "mine");

        assert_eq!(labels(&items), ["Replace \"Deploy Icon\" in \"mine\"", "Create \"Deploy Icon\" with sprite in \"mine\"", "Sync \"Deploy Icon\" with game in \"mine\"", "Delete \"Deploy Icon\" from \"mine\""]);
        assert_eq!(items.iter().map(|item| item.asks).collect::<Vec<_>>(), [Some(CONFIRM_LABEL), None, Some(CONFIRM_LABEL), Some(CONFIRM_LABEL)]);
    }

    // a file the game does not ship has nothing to sync from
    #[test]
    fn a_file_only_the_mod_has_offers_no_sync() {
        let fresh = Offered { owned: true, sourced: false, ..offer(9, "Abilities", "unit999.csv", Maker::None) };
        let items = rendered(&gathered(vec![fresh]), "mine");

        assert_eq!(labels(&items), ["Edit \"Abilities\" in \"mine\"", "Delete \"Abilities\" from \"mine\""]);
    }
}
