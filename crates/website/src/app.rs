#[allow(unreachable_code)]
mod route;

use dioxus::prelude::*;
use dioxus::router::Navigator;

use codex::chapter::Category;
use foundry::common::nav;
use foundry::domains::settings::Settings as GameSettings;
use foundry::domains::stage::GlobalStageId;

use crate::domains::cat::{self, Cats};
use crate::domains::enemy::{self, Enemies};
use crate::domains::home::Home;
use crate::domains::manual::Manual;
use crate::domains::mods::{self, Mods};
use crate::domains::sandbox::{self, Sandbox};
use crate::domains::settings::{self, Settings};
use crate::domains::stage::{self, Stages};
use crate::domains::studio::{self, Studio};
use crate::platform::Platform;
use crate::systems::library::Library;
use crate::systems::{animation, catalog, context, export, images, lock, menu, notice, turn};
use crate::theme::{self, AppTheme};
use crate::widget::{drawer, popup, tip};

static ICON: Asset = asset!("/assets/icon.ico");
pub(crate) const THEME_KEY: &str = "theme";
const SETTINGS_KEY: &str = "settings";
const BLOCK_VERSUS: &str = "versus";
const BLOCK_INFO: &str = "info";
const SEPARATOR: char = '/';
const FORM_LETTERS: [&str; 4] = ["f", "c", "s", "u"];
const OPEN_ARROW: &str = "\u{25b6}";
const CLOSED_ARROW: &str = "\u{25c0}";
const LAYOUT_PROBE: f64 = 1.5;
pub(crate) const RELOAD_TITLE: &str = "Reload Hagane";
const OUTDATED_DETAIL: &str = "Reload the page for updated game data";

impl Route {
    pub fn cat(id: u32) -> Self {
        Self::Cats { segments: vec![format!("{id:03}")] }
    }

    pub fn enemy(id: u32) -> Self {
        Self::Enemies { segments: vec![format!("{id:03}")] }
    }

    pub(crate) fn cat_form(id: u32, form: usize) -> Self {
        let mut segments = vec![format!("{id:03}")];

        segments.extend(FORM_LETTERS.get(form).map(|letter| (*letter).to_owned()));

        Self::Cats { segments }
    }

    pub(crate) fn stage(id: &GlobalStageId) -> Option<Self> {
        let prefix = id.category.map_prefix();

        (!prefix.is_empty()).then(|| Self::Stages { segments: vec![prefix, format!("{:03}", id.map), format!("{:03}", id.stage)] })
    }

    pub fn picked(segments: &[String]) -> Option<u32> {
        segments.first()?.parse().ok()
    }

    pub(crate) fn form_of(segments: &[String]) -> Option<usize> {
        let letter = segments.get(1)?;

        FORM_LETTERS.iter().position(|known| known.eq_ignore_ascii_case(letter))
    }

    pub(crate) fn stage_of(segments: &[String]) -> Option<GlobalStageId> {
        let [prefix, map, stage] = segments else {
            return None;
        };

        Some(GlobalStageId { category: Category::from_prefix(prefix), map: map.parse().ok()?, stage: stage.parse().ok()? })
    }

    fn segments(&self) -> &[String] {
        match self {
            Self::Cats { segments } | Self::Enemies { segments } | Self::Stages { segments } => segments,
            _ => &[],
        }
    }

    fn joined(segments: &[String]) -> String {
        segments.join(&SEPARATOR.to_string())
    }

    fn split(saved: &str) -> Vec<String> {
        saved.split(SEPARATOR).filter(|segment| !segment.is_empty()).map(str::to_owned).collect()
    }

    fn spot(&self) -> nav::Page {
        match self {
            Self::Home {} => nav::Page::Home,
            Self::Cats { .. } => nav::Page::Cats,
            Self::Enemies { .. } => nav::Page::Enemies,
            Self::Stages { .. } => nav::Page::Stages,
            Self::Mods {} => nav::Page::Mods,
            Self::Studio {} => nav::Page::Studio,
            Self::Sandbox {} => nav::Page::Sandbox,
            Self::Manual {} => nav::Page::Manual,
            Self::Settings {} => nav::Page::Settings,
        }
    }

    fn of(spot: nav::Page) -> Option<Self> {
        match spot {
            nav::Page::Home => Some(Self::Home {}),
            nav::Page::Sandbox => Some(Self::Sandbox {}),
            nav::Page::Cats => Some(Self::Cats { segments: Vec::new() }),
            nav::Page::Enemies => Some(Self::Enemies { segments: Vec::new() }),
            nav::Page::Stages => Some(Self::Stages { segments: Vec::new() }),
            nav::Page::Mods => Some(Self::Mods {}),
            nav::Page::Studio => Some(Self::Studio {}),
            nav::Page::Manual => Some(Self::Manual {}),
            nav::Page::Settings => Some(Self::Settings {}),
            nav::Page::Seedtrack | nav::Page::Utilities | nav::Page::Prototype | nav::Page::Import | nav::Page::Files | nav::Page::Mining => None,
        }
    }

    pub(crate) fn listed(spot: nav::Page, moused: bool) -> Option<Self> {
        Self::of(spot).filter(|route| moused || *route != Self::Studio {})
    }

    pub fn tab_name(&self) -> &'static str {
        self.spot().title()
    }
}

pub fn remember_settings(platform: &Platform, settings: &GameSettings) {
    if let Ok(json) = serde_json::to_string(settings) {
        platform.host().remember(SETTINGS_KEY, &json);
    }
}

#[component]
pub fn App() -> Element {
    let platform = use_context::<Platform>();
    let saved = platform.host().recall(THEME_KEY).and_then(|key| AppTheme::from_key(&key)).unwrap_or_default();

    use_context_provider(|| Signal::new(saved));

    let restored = platform.host().recall(SETTINGS_KEY).and_then(|json| serde_json::from_str::<GameSettings>(&json).ok()).unwrap_or_default();
    let settings = use_context_provider(|| Signal::new(restored));
    let pictures = images::provide(&platform);
    animation::provide_rigs(&platform);

    sandbox::provide(&platform);
    settings::provide_logging(&platform);
    settings::provide_fullscreen(&platform);
    lock::provide(&platform);
    drawer::provide();
    popup::provide();
    tip::provide();

    let turn = turn::provide(&platform);
    let angler = platform.clone();
    let for_mods = platform.clone();
    let library = Library::provide(platform);

    use_hook(move || {
        pictures.attach(move || {
            let payload = library.payload()?;

            (!library.modded()).then(|| images::epoch_of(&payload))
        });
    });

    let globals = context::provide(library, settings);
    let mut fonts_due = use_signal(|| false);

    use_effect(move || {
        if globals().is_some() && !*fonts_due.peek() {
            fonts_due.set(true);
        }
    });
    let catalogs = catalog::provide();

    use_effect(move || {
        let bodies = catalogs.bodies();

        if let Some(shared) = globals() {
            shared.0.aim(bodies);
        }
    });
    export::provide();
    cat::provide();
    animation::provide();
    enemy::provide();
    stage::provide();
    mods::provide(&for_mods);
    studio::provide();
    menu::provide();

    rsx! {
        document::Link { rel: "icon", href: ICON }
        if fonts_due() {
            for (family, face, _) in theme::FONT_FACES {
                link { key: "{family}", rel: "prefetch", r#as: "font", r#type: "font/ttf", href: "{face}", crossorigin: "anonymous", "fetchpriority": "low" }
            }
        }
        document::Style { {theme::stylesheet()} }
        document::Link { rel: "stylesheet", href: theme::THEME }
        div {
            class: "viewport-probe",
            onresize: move |event| {
                if let Ok(size) = event.data().get_border_box_size() {
                    turn.measure(size.width, size.height, angler.host().screen_angle());
                }
            },
        }
        div {
            class: "touch-probe",
            onresize: move |event| {
                if let Ok(size) = event.data().get_border_box_size() {
                    turn.sense(size.width > LAYOUT_PROBE);
                }
            },
        }
        Router::<Route> {}
    }
}

pub(crate) fn use_last_visited(key: &'static str, segments: &[String], make: fn(Vec<String>) -> Route) {
    let platform = use_context::<Platform>();
    let navigator = use_navigator();
    let bare = segments.is_empty();

    use_effect(use_reactive!(|bare| {
        if !bare {
            return;
        }

        if let Some(saved) = last_visited(&platform, key) {
            navigator.replace(make(saved));
        }
    }));
}

pub(crate) fn last_visited(platform: &Platform, key: &str) -> Option<Vec<String>> {
    platform.host().recall(key).map(|saved| Route::split(&saved)).filter(|saved| !saved.is_empty())
}

pub(crate) fn versus_block(platform: &Platform, key: &str) -> bool {
    platform.host().recall(key).is_some_and(|held| held == BLOCK_VERSUS)
}

pub(crate) fn remember_block(platform: &Platform, key: &str, versus: bool) {
    platform.host().remember(key, if versus { BLOCK_VERSUS } else { BLOCK_INFO });
}

pub(crate) fn remember_visit(platform: &Platform, key: &str, route: &Route) {
    platform.host().remember(key, &Route::joined(route.segments()));
}

pub(crate) fn forget_visit(platform: &Platform, navigator: Navigator, key: &str, bare: Route) {
    platform.host().remember(key, "");
    navigator.replace(bare);
}

#[component]
fn Shell() -> Element {
    let platform = use_context::<Platform>();
    let theme = use_context::<Signal<AppTheme>>();
    let drawers = drawer::drawers();
    let tips = tip::tips();
    let turn = turn::turn();
    let mut nav = drawers.nav;
    let mut compact = drawers.compact;
    let mut narrow = drawers.narrow;
    let route = use_route::<Route>();

    popup::stage(route.tab_name());

    let (turned, frame) = turn.frame();
    let class = turned.map_or_else(|| format!("app {}", theme().class()), |turned| format!("app {turned} {}", theme().class()));

    use_effect(move || {
        if compact() {
            nav.set(false);
        }
    });

    let outdated = use_signal(|| false);
    let watcher = platform.clone();

    use_hook(move || {
        settings::apply_file_check(&watcher);
        watcher.host().outdated_watch(Box::new(move || {
            let mut outdated = outdated;

            outdated.set(true);
        }));
    });

    let presser = platform.clone();
    let follower = platform;

    rsx! {
        div {
            class: "{class}",
            style: "{frame}",
            onpointerdown: move |event| {
                let data = event.data();
                let point = data.client_coordinates();

                tips.dismiss();
                drawers.press(data.pointer_id(), &data.pointer_type(), turn.point(point.x, point.y), presser.host().now());
            },
            onpointermove: move |event| {
                let data = event.data();
                let point = data.client_coordinates();

                drawers.follow(data.pointer_id(), turn.point(point.x, point.y), follower.host().now());
            },
            onpointerup: move |event| drawers.release(event.data().pointer_id()),
            onpointercancel: move |event| drawers.abandon(event.data().pointer_id()),
            div {
                class: "layout-probe",
                onresize: move |event| {
                    if let Ok(size) = event.data().get_border_box_size() {
                        let (touching, slim) = (size.width > LAYOUT_PROBE, size.height > LAYOUT_PROBE);

                        if *compact.peek() != touching {
                            compact.set(touching);
                        }

                        if *narrow.peek() != slim {
                            narrow.set(slim);
                        }
                    }
                },
            }
            div { class: "content", Outlet::<Route> {} }
            Nav { route: route.tab_name() }
            mods::Editor {}
            menu::Board {}
            lock::Notice {}
            notice::Notice {}
            div { class: "toast-slot app-toast",
                div { class: if outdated() { "toast notice-banner" } else { "toast notice-banner hidden" },
                    div { class: "title", "{RELOAD_TITLE}" }
                    div { "{OUTDATED_DETAIL}" }
                }
            }
        }
    }
}

#[component]
fn Nav(route: &'static str) -> Element {
    let moused = use_context::<Platform>().host().fine_pointer();
    let drawers = drawer::drawers();
    let mut open = drawers.nav;
    let shown = open();
    let pull = drawers.pulled(drawer::Side::Right);
    let (slot, style) = drawer::styled(if shown { "sidebar-slot" } else { "sidebar-slot closed" }, false, pull);
    let arrow = if shown { OPEN_ARROW } else { CLOSED_ARROW };

    rsx! {
        if shown {
            div { class: "drawer-scrim nav-scrim", onclick: move |_| open.set(false) }
        }
        div { class: "sidebar-layer",
            button { class: "btn btn-primary nav-toggle symbols", onclick: move |_| open.toggle(), "{arrow}" }
            div { class: "{slot}", style: "{style}",
                nav { class: "sidebar",
                    div { class: "sidebar-scroll",
                        div { class: "tabs",
                            for slot in nav::sidebar(|spot| Route::listed(spot, moused)) {
                                match slot {
                                    nav::Slot::Rule => rsx! { div { class: "tab-rule" } },
                                    nav::Slot::Tab(entry) => rsx! {
                                        Link {
                                            to: entry.page,
                                            class: if route == entry.title { "tab active" } else { "tab" },
                                            onclick: move |_| {
                                                if *drawers.compact.peek() {
                                                    open.set(false);
                                                }
                                            },
                                            "{entry.title}"
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub use route::Route;

#[cfg(test)]
mod tests {
    use foundry::common::nav;

    use super::Route;

    // The sidebar asks for a page's route and the active tab asks a route for its page.
    // If the two disagree, a tab opens one page and lights up as another.
    #[test]
    fn a_listed_page_and_its_route_name_each_other() {
        let listed: Vec<Route> = nav::sidebar(|spot| Route::listed(spot, true)).into_iter().filter_map(|slot| match slot {
            nav::Slot::Tab(entry) => Some(entry.page),
            nav::Slot::Rule => None,
        }).collect();

        assert_eq!(listed.len(), 9);

        for route in listed {
            assert_eq!(Route::of(route.spot()), Some(route));
        }
    }
}
