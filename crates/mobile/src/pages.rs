mod cats;
mod detail;
mod enemies;
mod files;
mod help;
mod home;
mod import;
mod mods;
mod sandbox;
mod settings;
mod stages;
mod utilities;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use tracing::info;

use foundry::common::nav;
use foundry::common::system::architecture;
use foundry::domains::mods::{NOTICE, NOTICE_TITLE, barred};
use foundry::domains::sandbox::purpose;
use foundry::systems::combat::Bodies;
use foundry::systems::treasure::Bonus;

use crate::catalog::Catalogs;
use crate::context::Globals;
use crate::engine::Engine;
use crate::images::Images;
use crate::memory::Memory;
use crate::settings::State;
use crate::{bulletin, picker, update, viewer};
use crate::{AppWindow, DialogKind, Page, Shell, Tab, TabGroup, bridge};

const TOAST_MS: u64 = 3000;

pub struct Pages {
    pub cats: cats::Shared,
    pub enemies: enemies::Shared,
    pub files: files::Shared,
    pub utilities: utilities::Shared,
    pub stages: stages::Shared,
    pub sandbox: sandbox::Shared,
    pub settings: settings::Shared,
    pub mods: mods::Shared,
}

pub struct Context {
    pub state: Rc<State>,
    pub memory: Rc<Memory>,
    pub engine: Rc<Engine>,
    pub images: Images,
    pub catalogs: Catalogs,
    pub viewer: viewer::Shared,
    pub appearances: Cell<Option<u32>>,
    pub picker: picker::Shared,
    pub bulletin: bulletin::Music,
    barred: Cell<Option<&'static str>>,
    pages: RefCell<Option<Rc<Pages>>>,
    globals: RefCell<Option<Rc<Globals>>>,
    timers: RefCell<Vec<Timer>>,
    toast: RefCell<Option<Timer>>,
    landing: RefCell<Option<bridge::Ticket>>,
    soft: RefCell<Option<bridge::Ticket>>,
}

impl Context {
    pub fn new(window: &AppWindow, state: Rc<State>, memory: Rc<Memory>, engine: Rc<Engine>) -> Rc<Self> {
        let reason = barred();

        if reason.is_some() && state.settings().files.unlock_game_mount {
            state.apply(|settings| settings.files.unlock_game_mount = false);
        }

        let context = Rc::new(Self {
            state,
            memory,
            engine,
            images: Images::new(window),
            catalogs: Catalogs::new(),
            viewer: viewer::State::shared(),
            appearances: Cell::new(None),
            picker: picker::Shared::default(),
            bulletin: bulletin::Music::default(),
            barred: Cell::new(reason),
            pages: RefCell::new(None),
            globals: RefCell::new(None),
            timers: RefCell::new(Vec::new()),
            toast: RefCell::new(None),
            landing: RefCell::new(None),
            soft: RefCell::new(None),
        });
        let weak: Weak<Self> = Rc::downgrade(&context);
        let ticket = bridge::subscribe::<(u64, Globals)>(move |ui, (generation, globals)| {
            if let Some(context) = weak.upgrade()
                && context.engine.shared().generation() == generation
            {
                context.adopt(ui, globals);
            }
        });

        let weak: Weak<Self> = Rc::downgrade(&context);
        let soft = bridge::subscribe::<(u64, Globals)>(move |ui, (generation, globals)| {
            if let Some(context) = weak.upgrade()
                && context.engine.shared().generation() == generation
            {
                *context.globals.borrow_mut() = Some(Rc::new(globals));
                context.catalogs.notify(ui);
            }
        });

        *context.landing.borrow_mut() = Some(ticket);
        *context.soft.borrow_mut() = Some(soft);
        context
    }

    pub fn globals(&self) -> Option<Rc<Globals>> {
        let held = self.globals.borrow().clone();

        if let Some(globals) = &held {
            globals.aim(self.bodies());
        }

        held
    }

    pub fn bodies(&self) -> Bodies {
        let (cats, enemies) = (self.catalogs.cats().ready(), self.catalogs.enemies().ready());

        Bodies::over(cats.iter().flat_map(|cats| cats.iter()).flat_map(|cat| cat.stats.iter().flatten()), enemies.iter().flat_map(|enemies| enemies.iter()).map(|enemy| &enemy.stats))
    }

    pub fn treasure(&self) -> Bonus {
        self.globals().map_or_else(Bonus::default, |globals| globals.treasure)
    }

    pub fn pages(&self) -> Option<Rc<Pages>> {
        self.pages.borrow().clone()
    }

    pub fn barred(&self) -> Option<&'static str> {
        self.barred.get()
    }

    pub fn refuse(&self, ui: &AppWindow) {
        let shell = ui.global::<Shell>();

        shell.set_notice_open(true);
        shell.invoke_summon(DialogKind::Notice);
    }

    pub fn refused(&self, ui: &AppWindow) -> bool {
        let refused = self.barred().is_some();

        if refused {
            self.refuse(ui);
        }

        refused
    }

    pub fn rekey(self: &Rc<Self>, ui: &AppWindow) {
        let reason = barred();

        self.barred.set(reason);

        if reason.is_none() {
            return ui.global::<Shell>().set_notice_open(false);
        }

        if self.state.settings().files.unlock_game_mount {
            self.state.apply(|settings| settings.files.unlock_game_mount = false);
        }

        if let Some(pages) = self.pages() {
            mods::shut(ui, &pages.mods, self);
        }
    }

    pub fn keep_timer(&self, timer: Timer) {
        let mut timers = self.timers.borrow_mut();

        timers.retain(Timer::running);
        timers.push(timer);
    }

    pub fn toast(&self, ui: &AppWindow, text: &str, danger: bool) {
        self.toast_detail(ui, text, "", danger);
    }

    pub fn toast_detail(&self, ui: &AppWindow, text: &str, detail: &str, danger: bool) {
        let shell = ui.global::<Shell>();

        shell.set_toast_text(text.into());
        shell.set_toast_detail(detail.into());
        shell.set_toast_danger(danger);
        shell.set_toast_shown(true);

        let weak = ui.as_weak();
        let timer = Timer::default();

        timer.start(TimerMode::SingleShot, Duration::from_millis(TOAST_MS), move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Shell>().set_toast_shown(false);
            }
        });
        *self.toast.borrow_mut() = Some(timer);
    }

    fn landed(&self, ui: &AppWindow) {
        let Some(ticket) = *self.landing.borrow() else {
            return;
        };
        let weak = ui.as_weak();
        let settings = self.state.snapshot();

        ui.global::<Shell>().set_game_empty(!architecture::game_present());
        self.engine.run(move |shared| {
            let vault = shared.vault();
            let globals = Globals::build(&vault, &settings);

            bridge::post(&weak, ticket, (shared.generation(), globals));
        });
    }

    fn adopt(self: &Rc<Self>, ui: &AppWindow, globals: Globals) {
        info!("Engine data adopted, catalogs restart");
        *self.globals.borrow_mut() = Some(Rc::new(globals));
        self.images.forget_all();
        viewer::forget(self);
        self.catalogs.reset(ui);
        self.bulletin.survey(ui, self);
        self.entered(ui, ui.global::<Shell>().get_page());
        self.catalogs.load_cats(ui, &self.engine, self.state.settings().scanner_config(self.engine.mounted()));

        if let Some(pages) = self.pages() {
            utilities::invalidate(ui, &pages.utilities, self);
            sandbox::invalidate(ui, &pages.sandbox, self);
            settings::invalidate(ui, &pages.settings, self);
        }
    }

    pub fn reload_globals(&self, ui: &AppWindow) {
        self.landed(ui);
    }

    pub fn changed(&self, ui: &AppWindow, name: &str) {
        let vault = self.engine.vault();

        vault.vfs.evict(name);

        let evicted = vault.vds.evict(name);
        let config = self.state.settings().scanner_config(self.engine.mounted());

        self.engine.shared().uncache();
        self.images.forget_all();
        self.catalogs.refresh(ui, &self.engine, config, evicted);
        self.retreasure(ui);

        if let Some(pages) = self.pages() {
            mods::touched(ui, &pages.mods);
        }
    }

    pub fn retreasure(&self, ui: &AppWindow) {
        let Some(ticket) = *self.soft.borrow() else {
            return;
        };
        let weak = ui.as_weak();
        let settings = self.state.snapshot();

        self.engine.run(move |shared| {
            let vault = shared.vault();
            let globals = Globals::build(&vault, &settings);

            bridge::post(&weak, ticket, (shared.generation(), globals));
        });
    }

    fn entered(self: &Rc<Self>, ui: &AppWindow, page: Page) {
        let config = self.state.settings().scanner_config(self.engine.mounted());

        if let Some(pages) = self.pages() {
            if page != Page::Files {
                files::leave(ui, &pages.files, self);
            }

            if page != Page::Utilities {
                utilities::left(&pages.utilities, self);
            }

            if page != Page::Sandbox {
                sandbox::left(&pages.sandbox);
            }
        }

        if page != Page::Cats && page != Page::Enemies && page != Page::Utilities {
            viewer::hide(self);
        }

        match page {
            Page::Cats => {
                self.catalogs.load_cats(ui, &self.engine, config);

                if let Some(pages) = self.pages() {
                    cats::entered(ui, &pages.cats, self);
                }
            }
            Page::Enemies => {
                self.catalogs.load_enemies(ui, &self.engine, config);

                if let Some(pages) = self.pages() {
                    enemies::entered(ui, &pages.enemies, self);
                }
            }
            Page::Stages => {
                self.catalogs.load_stages(ui, &self.engine, config);

                if let Some(pages) = self.pages() {
                    stages::restate(ui, &pages.stages, self, page);
                }
            }
            Page::Mods => {
                if let Some(pages) = self.pages() {
                    mods::entered(ui, &pages.mods, self);
                }
            }
            Page::Files => {
                if let Some(pages) = self.pages() {
                    files::sync(ui, &pages.files, self);
                }
            }
            Page::Utilities => {
                if let Some(pages) = self.pages() {
                    utilities::entered(ui, &pages.utilities, self);
                }
            }
            Page::Sandbox => {
                if let Some(pages) = self.pages() {
                    sandbox::entered(ui, &pages.sandbox, self);
                    stages::restate(ui, &pages.stages, self, page);
                }
            }
            Page::Settings => settings::notices(ui, self),
            _ => {}
        }

    }
}

fn placed(spot: nav::Page) -> Option<Page> {
    match spot {
        nav::Page::Home => Some(Page::Home),
        nav::Page::Sandbox => Some(Page::Sandbox),
        nav::Page::Cats => Some(Page::Cats),
        nav::Page::Enemies => Some(Page::Enemies),
        nav::Page::Stages => Some(Page::Stages),
        nav::Page::Mods => Some(Page::Mods),
        nav::Page::Utilities => Some(Page::Utilities),
        nav::Page::Import => Some(Page::Import),
        nav::Page::Files => Some(Page::Files),
        nav::Page::Manual => Some(Page::Help),
        nav::Page::Settings => Some(Page::Settings),
        nav::Page::Seedtrack | nav::Page::Studio | nav::Page::Prototype | nav::Page::Mining => None,
    }
}

fn tab(entry: nav::Entry<Page>) -> Tab {
    Tab { title: entry.title.into(), page: entry.page, rule: false }
}

fn list(shell: &Shell) {
    let tabs: Vec<Tab> = nav::sidebar(placed)
        .into_iter()
        .map(|slot| match slot {
            nav::Slot::Tab(entry) => tab(entry),
            nav::Slot::Rule => Tab { title: "".into(), page: Page::Home, rule: true },
        })
        .collect();
    let shelves = nav::home(placed);
    let widest = shelves.iter().map(|shelf| shelf.entries.len()).max().unwrap_or(1);
    let groups: Vec<TabGroup> = shelves
        .into_iter()
        .map(|shelf| TabGroup { title: shelf.title.into(), tabs: ModelRc::new(VecModel::from(shelf.entries.into_iter().map(tab).collect::<Vec<_>>())) })
        .collect();

    shell.set_tabs(ModelRc::new(VecModel::from(tabs)));
    shell.set_groups(ModelRc::new(VecModel::from(groups)));
    shell.set_widest_group(widest.max(1) as i32);
}

pub fn wire(window: &AppWindow, context: &Rc<Context>) {
    let shell = window.global::<Shell>();

    list(&shell);
    shell.set_notice_title(NOTICE_TITLE.into());
    shell.set_notice_text(NOTICE.into());
    shell.set_notice_okay(purpose::OKAY.into());

    {
        let (weak, context) = (window.as_weak(), Rc::clone(context));

        shell.on_navigate(move |page| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Shell>().set_page(page);
                context.entered(&ui, page);
            }
        });
    }

    {
        let (weak, context) = (window.as_weak(), Rc::clone(context));

        shell.on_engine_landed(move || {
            if let Some(ui) = weak.upgrade() {
                context.landed(&ui);
            }
        });
    }

    home::wire(window, context);
    viewer::wire(window, context);
    let cats = cats::wire(window, context);
    let enemies = enemies::wire(window, context);
    let files = files::wire(window, context);
    let utilities = utilities::wire(window, context);

    let stages = stages::wire(window, context);
    let sandbox = sandbox::wire(window, context);

    let mods = mods::wire(window, context);
    import::wire(window, context);
    help::wire(window, context);
    let settings = settings::wire(window, context);
    picker::wire(window, context);
    update::wire(window, context);
    bulletin::wire(window, context);
    *context.pages.borrow_mut() = Some(Rc::new(Pages { cats, enemies, files, utilities, stages, sandbox, settings, mods }));
}
