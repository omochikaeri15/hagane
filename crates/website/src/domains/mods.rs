mod add;
mod edit;
mod export;
mod finder;
mod form;
mod list;
mod manage;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use tracing::warn;

use foundry::domains::sandbox::replay::VANILLA_APP;
use foundry::domains::settings::Settings as GameSettings;
use foundry::systems::editor::artwork;

use crate::platform::edit::{Changed, EditCommand};
use crate::platform::mods::{Details, ModCommand, ModInfo, ModState};
use crate::platform::{Fetched, Platform, Progress};
use crate::systems::animation::{self, Rigs};
use crate::systems::catalog::{self, Catalogs};
use crate::systems::context;
use crate::systems::images::{self, Pictures};
use crate::systems::library::Library;
use crate::systems::lock::{self, Lock};
use crate::widget::{Drawer, HALTED, Halted, LOADING, Status, Tip, drawer};

const SELECTED_KEY: &str = "selected-mod";
const CONFIRM_MS: u32 = 2000;
const NOTICE_MS: u32 = 3000;
const TITLE_HINT: &str = "Mod Title";
const DESCRIPTION_HINT: &str = "Enter mod description here...";
const ENABLE_LABEL: &str = "Enable";
const DISABLE_LABEL: &str = "Disable";
const EDIT_LABEL: &str = "Edit";
const EDIT_LOCKED_HINT: &str = "Enable this mod to edit it";
const EXPORT_LABEL: &str = "Export";
const DELETE_LABEL: &str = "Delete";
const CONFIRM_LABEL: &str = "Confirm?";
const MANAGE_LABEL: &str = "Manage";
const PICK_PROMPT: &str = "Please select or import a Mod";
const STORAGE_NOTE: &str = "Mods are kept in this browser's storage\nA browser can clear it, so Export is your backup";
const VOLATILE_NOTE: &str = "This browser gave Hagane no storage\nMods last until the page closes, so Export is your backup";
const ENTER: &str = "Enter";

#[derive(Clone, Copy)]
pub(crate) struct ModsState {
    held: Signal<Rc<Vec<Rc<ModInfo>>>>,
    enabled: Signal<Option<Box<str>>>,
    revision: Signal<u64>,
    selected: Signal<Option<Box<str>>>,
    search: Signal<String>,
    lasting: Signal<bool>,
    asked: Signal<bool>,
    listed: Signal<bool>,
    busy: Signal<bool>,
    switching: Signal<bool>,
    notice: Signal<Option<String>>,
    notice_round: Signal<u32>,
    list_open: Signal<bool>,
    add_open: Signal<bool>,
    export_open: Signal<bool>,
    editing: edit::Editing,
    managing: manage::Managing,
}

pub(crate) fn provide(platform: &Platform) -> ModsState {
    let remembered = platform.host().recall(SELECTED_KEY).filter(|id| !id.is_empty()).map(Box::from);

    use_context_provider(Backlog::default);
    use_context_provider(|| ModsState {
        held: Signal::new(Rc::new(Vec::new())),
        enabled: Signal::new(None),
        revision: Signal::new(0),
        selected: Signal::new(remembered),
        search: Signal::new(String::new()),
        lasting: Signal::new(true),
        asked: Signal::new(false),
        listed: Signal::new(false),
        busy: Signal::new(false),
        switching: Signal::new(false),
        notice: Signal::new(None),
        notice_round: Signal::new(0),
        list_open: Signal::new(false),
        add_open: Signal::new(false),
        export_open: Signal::new(false),
        editing: edit::Editing::new(),
        managing: manage::Managing::new(),
    })
}

pub(crate) fn state() -> ModsState {
    use_context::<ModsState>()
}

#[derive(Clone, Default)]
struct Backlog {
    waiting: Rc<RefCell<VecDeque<Changed>>>,
    draining: Rc<Cell<bool>>,
    term: Rc<Cell<u32>>,
}

impl Backlog {
    fn drop_all(&self) {
        self.waiting.borrow_mut().clear();
        self.term.set(self.term.get().wrapping_add(1));
    }
}

#[derive(Clone)]
pub(crate) struct Caches {
    library: Library,
    catalogs: Catalogs,
    pictures: Pictures,
    rigs: Rigs,
    backlog: Backlog,
}

impl Caches {
    pub(crate) fn absorb(&self, platform: &Platform, settings: Signal<GameSettings>, changed: Changed) {
        self.backlog.waiting.borrow_mut().push_back(changed);

        if self.backlog.draining.replace(true) {
            return;
        }

        let (caches, platform) = (self.clone(), platform.clone());

        spawn_forever(async move {
            loop {
                let next = caches.backlog.waiting.borrow_mut().pop_front();
                let Some(changed) = next else {
                    break;
                };
                let term = caches.backlog.term.get();
                let fresh = caches.fresh(&platform, &changed).await;

                if caches.backlog.term.get() == term {
                    caches.land(&platform, settings, &changed, fresh);
                }
            }

            caches.backlog.draining.set(false);
        });
    }

    async fn fresh(&self, platform: &Platform, changed: &Changed) -> Fetched {
        let held = self.library.holds(&changed.names);

        if held.is_empty() {
            return Fetched::new();
        }

        platform.host().fetch(held, Box::new(|_| {})).await.unwrap_or_else(|fault| {
            warn!("The edited files could not be read back for the page: {fault}");

            Fetched::new()
        })
    }

    fn land(&self, platform: &Platform, settings: Signal<GameSettings>, changed: &Changed, fresh: Fetched) {
        let mut library = self.library;
        let config = settings.peek().scanner_config(None);

        library.retouch(changed.mount.as_ref(), changed.kept, &changed.names, fresh);
        self.catalogs.refresh(platform, &config, changed.cats, changed.enemies, changed.stages);
        self.catalogs.mend(&changed.patch);

        if changed.images {
            self.pictures.renew_all();
            self.rigs.renew_all();
        }
    }
}

impl PartialEq for Caches {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

#[component]
pub(crate) fn Editor() -> Element {
    let caches = caches();

    rsx! {
        form::Form { caches }
    }
}

pub(crate) fn caches() -> Caches {
    Caches { library: use_context::<Library>(), catalogs: catalog::catalogs(), pictures: images::pictures(), rigs: animation::rigs(), backlog: use_context::<Backlog>() }
}

fn hold<T: Clone + 'static>(platform: &Platform, mut slot: Signal<T>, mut round: Signal<u32>, shown: T, resting: T, millis: u32) {
    let next = *round.peek() + 1;

    round.set(next);
    slot.set(shown);

    let sleeper = platform.clone();

    spawn_forever(async move {
        sleeper.host().sleep(millis).await;

        if *round.peek() == next {
            slot.set(resting);
        }
    });
}

impl ModsState {
    pub(crate) fn enabled(&self) -> Option<String> {
        let enabled = self.enabled.peek().clone()?;

        self.held.peek().iter().find(|info| info.id == enabled).map(|info| info.title.clone())
    }

    pub(crate) fn enter(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, leaf: u32, making: bool) {
        let mut raised = self.editing.form_open;

        if *raised.peek() {
            raised.set(true);
        }

        self.editing.send(self, platform, caches, settings, EditCommand::Enter(leaf, making));
    }

    pub(crate) fn replace(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, leaf: u32, file: u32) {
        self.enter(platform, caches, settings, leaf, false);
        self.editing.send(self, platform, caches, settings, EditCommand::Upload { id: artwork::UPLOAD, file });
    }

    pub(crate) fn tend(self, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, command: EditCommand) {
        self.editing.send(self, platform, caches, settings, command);
    }

    pub(crate) fn app(&self) -> String {
        self.enabled().unwrap_or_else(|| VANILLA_APP.to_owned())
    }

    fn chosen(&self) -> Option<Rc<ModInfo>> {
        let selected = self.selected.read().clone()?;

        self.held.read().iter().find(|info| info.id == selected).cloned()
    }

    fn select(self, platform: &Platform, id: Option<Box<str>>) {
        let mut selected = self.selected;

        platform.host().remember(SELECTED_KEY, id.as_deref().unwrap_or_default());
        selected.set(id);
    }

    fn notify(self, platform: &Platform, text: String) {
        hold(platform, self.notice, self.notice_round, Some(text), None, NOTICE_MS);
    }

    fn adopt(self, platform: &Platform, caches: &Caches, received: ModState) {
        let (mut held, mut enabled, mut revision, mut lasting, mut listed) = (self.held, self.enabled, self.revision, self.lasting, self.listed);
        let mut library = caches.library;
        let mut catalogs = caches.catalogs;
        let added = received.held.iter().find(|info| !held.peek().iter().any(|known| known.id == info.id)).map(|info| info.id.clone());
        let first = !*listed.peek();

        held.set(Rc::new(received.held.into_iter().map(Rc::new).collect()));
        listed.set(true);

        if *lasting.peek() != received.lasting {
            lasting.set(received.lasting);
        }

        if *enabled.peek() != received.enabled {
            enabled.set(received.enabled);
        }

        let gone = self.selected.peek().as_ref().is_some_and(|id| !held.peek().iter().any(|info| info.id == *id));

        match added.filter(|_| !first) {
            Some(id) => self.select(platform, Some(id)),
            None if gone => self.select(platform, None),
            None => {}
        }

        if *revision.peek() == received.revision {
            return;
        }

        revision.set(received.revision);
        caches.backlog.drop_all();
        library.remount(received.mount.as_ref());
        catalogs.reset();
        caches.pictures.forget_all();
        caches.rigs.forget_all();
    }

    fn run(self, platform: &Platform, caches: &Caches, command: ModCommand, report: impl Fn(Progress) + 'static, ended: impl FnOnce(&Platform, Result<(), String>) + 'static) {
        let mut busy = self.busy;
        let pending = platform.host().mods(command, Box::new(report));
        let (platform, caches) = (platform.clone(), caches.clone());

        busy.set(true);

        spawn_forever(async move {
            let outcome = pending.await.map(|received| self.adopt(&platform, &caches, received)).map_err(|fault| fault.to_string());

            busy.set(false);

            if let Err(reason) = &outcome {
                warn!("A mod command failed: {reason}");
            }

            ended(&platform, outcome);
        });
    }

    fn quiet(self, platform: &Platform, caches: &Caches, command: ModCommand) {
        let pending = platform.host().mods(command, Box::new(|_| {}));
        let (platform, caches) = (platform.clone(), caches.clone());

        spawn_forever(async move {
            match pending.await {
                Ok(received) => self.adopt(&platform, &caches, received),
                Err(fault) => {
                    warn!("A mod's details could not be saved: {fault}");
                    self.notify(&platform, format!("Failed | {fault}"));
                }
            }
        });
    }
}

#[component]
pub(crate) fn Mods() -> Element {
    let platform = use_context::<Platform>();
    let library = use_context::<Library>();
    let globals = context::globals();
    let state = state();
    let caches = caches();
    let ready = globals.is_some();
    let asker = platform.clone();
    let asking = caches.clone();

    use_effect(use_reactive!(|ready| {
        let mut asked = state.asked;

        if ready && !*asked.peek() {
            asked.set(true);
            state.run(&asker, &asking, ModCommand::Held, |_| {}, |_, _| {});
        }
    }));

    let chosen = state.chosen();
    let unpicked = (state.listed)() && chosen.is_none();
    let compact = drawer::drawers().compact;

    use_effect(use_reactive!(|unpicked| {
        let mut open = state.list_open;

        if unpicked && *compact.peek() && !*open.peek() {
            open.set(true);
        }
    }));

    if let Some(fault) = library.fault() {
        return rsx! { Halted { title: HALTED, detail: fault.to_string() } };
    }

    if !ready || !(state.listed)() {
        let phase = library.phase();

        return rsx! { Status { title: phase.label.to_string(), detail: Library::described(&phase) } };
    }

    let class = if chosen.is_some() { "browser mods-browser showing-detail" } else { "browser mods-browser" };
    let notice = (state.notice)();
    let notice_class = if notice.is_some() { "toast notice-banner" } else { "toast notice-banner hidden" };
    let notice_text = notice.unwrap_or_default();

    rsx! {
        div { class: "{class}",
            Drawer { open: state.list_open,
                list::Panel {}
            }
            div { class: "browser-main",
                match chosen {
                    Some(info) => rsx! { Detail { key: "{info.id}", info: Shown(info), caches: caches.clone() } },
                    None => rsx! { div { class: "pick-prompt mods-prompt", "{PICK_PROMPT}" } },
                }
            }
            div { class: "toast-slot",
                div { class: "{notice_class}", "{notice_text}" }
            }
        }
        add::AddMod { caches: caches.clone() }
        export::ExportMod { caches: caches.clone() }
        finder::Finder { caches: caches.clone() }
        manage::Manage { caches }
    }
}

#[derive(Clone)]
struct Shown(Rc<ModInfo>);

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Author,
    Version,
    Package,
}

const FIELDS: [(Field, &str); 3] = [(Field::Author, "Author"), (Field::Version, "Version"), (Field::Package, "Package")];

fn field(details: &mut Details, which: Field) -> &mut String {
    match which {
        Field::Author => &mut details.author,
        Field::Version => &mut details.version,
        Field::Package => &mut details.package,
    }
}

fn refuse(lock: Lock, mut nudge: Signal<u32>) -> bool {
    let refused = lock.refused();

    if refused {
        let next = nudge.peek().wrapping_add(1);

        nudge.set(next);
    }

    refused
}

#[component]
fn Detail(info: Shown, caches: Caches) -> Element {
    let platform = use_context::<Platform>();
    let state = state();
    let lock = lock::lock();
    let info = info.0;
    let id = info.id.clone();
    let mut draft = use_signal(|| info.details());
    let mut title = use_signal(|| info.title.clone());
    let nudge = use_signal(|| 0u32);
    let mut deleting = use_signal(|| false);
    let mut delete_round = use_signal(|| 0u32);
    let stored = info.title.clone();

    use_effect(use_reactive!(|stored| {
        if draft.peek().title != stored {
            draft.write().title = stored.clone();
            title.set(stored);
        }
    }));

    let enabled = (state.enabled)().as_deref() == Some(&*id);
    let busy = (state.busy)();
    let (toggle_label, toggle_class) = if enabled { (DISABLE_LABEL, "btn btn-danger mods-action") } else { (ENABLE_LABEL, "btn btn-success mods-action") };
    let toggle_label = if (state.switching)() { LOADING } else { toggle_label };
    let delete_label = if deleting() { CONFIRM_LABEL } else { DELETE_LABEL };
    let note = if (state.lasting)() { STORAGE_NOTE } else { VOLATILE_NOTE };
    let shown = draft();
    let round = nudge();
    let renamed = Callback::new({
        let (platform, caches, id) = (platform.clone(), caches.clone(), id.clone());

        move |()| {
            let wanted = title.peek().trim().to_owned();

            if wanted.is_empty() || wanted == draft.peek().title {
                title.set(draft.peek().title.clone());

                return;
            }

            if refuse(lock, nudge) {
                title.set(draft.peek().title.clone());

                return;
            }

            draft.write().title = wanted;
            state.quiet(&platform, &caches, ModCommand::Describe { id: id.clone(), details: draft.peek().clone() });
        }
    });
    let described = Callback::new({
        let (platform, caches, id) = (platform.clone(), caches.clone(), id.clone());

        move |change: Box<dyn FnOnce(&mut Details)>| {
            if refuse(lock, nudge) {
                return;
            }

            change(&mut draft.write());
            state.quiet(&platform, &caches, ModCommand::Describe { id: id.clone(), details: draft.peek().clone() });
        }
    });
    let toggler = platform.clone();
    let toggling = caches.clone();
    let toggled = id.clone();
    let editor = platform.clone();
    let editing = caches.clone();
    let settings = context::settings();
    let deleter = platform.clone();
    let deletes = caches;
    let deleted = id;

    rsx! {
        div { class: "mods-page scroll",
            for stamp in [round] {
                input {
                    key: "title-{stamp}",
                    class: "input mods-title",
                    r#type: "text",
                    placeholder: "{TITLE_HINT}",
                    value: "{title}",
                    oninput: move |event| title.set(event.value()),
                    onkeydown: move |event| {
                        if event.key().to_string() == ENTER {
                            renamed.call(());
                        }
                    },
                    onblur: move |_| renamed.call(()),
                }
            }
            div { class: "rule mods-rule" }
            div { class: "mods-actions",
                button {
                    class: "{toggle_class}",
                    disabled: busy,
                    onclick: move |_| {
                        let mut switching = state.switching;
                        let command = if enabled { ModCommand::Disable } else { ModCommand::Enable(toggled.clone()) };

                        switching.set(true);
                        state.run(&toggler, &toggling, command, |_| {}, move |platform, outcome| {
                            switching.set(false);

                            match outcome {
                                Err(reason) => state.notify(platform, format!("Failed | {reason}")),
                                Ok(()) if !enabled && !lock.barred() => {
                                    let (config, values) = {
                                        let held = settings.peek();

                                        (held.scanner_config(None), held.files.editor_mode)
                                    };
                                    let warming = platform.host().edit(EditCommand::Open { config, values }, Box::new(|_| {}));

                                    spawn_forever(async move {
                                        if let Err(fault) = warming.await {
                                            warn!("The editor could not be readied after a mod was enabled: {fault}");
                                        }
                                    });
                                }
                                Ok(()) => {}
                            }
                        });
                    },
                    "{toggle_label}"
                }
                if enabled {
                    button {
                        class: "btn btn-primary mods-action",
                        disabled: busy,
                        onclick: move |_| {
                            if !lock.refused() {
                                state.editing.begin(state, &editor, &editing, settings);
                            }
                        },
                        "{EDIT_LABEL}"
                    }
                } else {
                    Tip { text: EDIT_LOCKED_HINT.to_owned(), hover: true,
                        button { class: "btn btn-primary mods-action", disabled: true, "{EDIT_LABEL}" }
                    }
                }
                button {
                    class: "btn btn-primary mods-action",
                    onclick: move |_| {
                        let mut open = state.managing.open;

                        open.set(true);
                    },
                    "{MANAGE_LABEL}"
                }
                button {
                    class: "btn btn-primary mods-action",
                    onclick: move |_| {
                        let mut open = state.export_open;

                        open.set(true);
                    },
                    "{EXPORT_LABEL}"
                }
                button {
                    class: "btn btn-danger mods-action",
                    disabled: enabled || busy,
                    onclick: move |_| {
                        let next = *delete_round.peek() + 1;

                        delete_round.set(next);

                        if !deleting() {
                            deleting.set(true);

                            let sleeper = deleter.clone();

                            spawn(async move {
                                sleeper.host().sleep(CONFIRM_MS).await;

                                if *delete_round.peek() == next {
                                    deleting.set(false);
                                }
                            });

                            return;
                        }

                        deleting.set(false);
                        state.run(&deleter, &deletes, ModCommand::Delete(deleted.clone()), |_| {}, move |platform, outcome| {
                            if let Err(reason) = outcome {
                                state.notify(platform, format!("Failed | {reason}"));
                            }
                        });
                    },
                    "{delete_label}"
                }
            }
            div { class: "rule mods-rule" }
            div { class: "card-outlined mods-card",
                div { class: "section",
                    div { class: "section-title", "Information" }
                    div { class: "rule" }
                    for (which, label) in FIELDS {
                        label { key: "{label}-{round}", class: "mods-field",
                            span { class: "mods-label", "{label}" }
                            input {
                                class: "input mods-value",
                                r#type: "text",
                                value: {
                                    let mut held = shown.clone();

                                    field(&mut held, which).clone()
                                },
                                oninput: move |event| {
                                    let typed = event.value();

                                    described.call(Box::new(move |details: &mut Details| *field(details, which) = typed));
                                },
                            }
                        }
                    }
                }
            }
            div { class: "card-outlined mods-card mods-description",
                div { class: "section",
                    div { class: "section-title", "Description" }
                    div { class: "rule" }
                    for stamp in [round] {
                        textarea {
                            key: "description-{stamp}",
                            class: "input mods-text scroll",
                            placeholder: "{DESCRIPTION_HINT}",
                            value: "{shown.description}",
                            oninput: move |event| {
                                let typed = event.value();

                                described.call(Box::new(move |details: &mut Details| details.description = typed));
                            },
                        }
                    }
                }
            }
            div { class: "mods-note", "{note}" }
        }
    }
}
