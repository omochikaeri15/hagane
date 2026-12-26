use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use dioxus::prelude::*;
use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt;
use tracing::{debug, warn};

use foundry::domains::settings::lang;
use foundry::{Lazy, Loader, Vault};

use crate::platform::mods::Mounted;
use crate::platform::{Bytes, Fault, Fetched, Phase, Platform, Progress};

const GAME: &str = "game";
const MOD: &str = "mod";
const STARTING: &str = "Starting the data engine...";

struct Deferred {
    missing: Mutex<HashSet<Box<str>>>,
    nudge: UnboundedSender<()>,
}

impl Loader for Deferred {
    fn load(&self, name: &str) -> Option<Arc<[u8]>> {
        let fresh = self.missing.lock().unwrap_or_else(PoisonError::into_inner).insert(Box::from(name));

        if fresh {
            let _ = self.nudge.unbounded_send(());
        }

        None
    }
}

pub(crate) struct Core {
    vault: Vault,
    deferred: Arc<Deferred>,
    pending: RefCell<HashSet<Box<str>>>,
    modded: RefCell<HashSet<Box<str>>>,
    stocked: RefCell<HashMap<Box<str>, Bytes>>,
    drawn: RefCell<HashSet<Box<str>>>,
    epoch: Cell<u64>,
}

impl Core {
    pub(crate) fn vault(&self) -> &Vault {
        &self.vault
    }

    fn shelve(&self, vanilla: Fetched, modded: Fetched) {
        self.drawn.borrow_mut().extend(vanilla.iter().map(|(name, _)| name.clone()));
        self.vault.vfs.stock(GAME, vanilla);

        if !modded.is_empty() {
            self.stocked.borrow_mut().extend(modded.iter().map(|(name, bytes)| (name.clone(), Arc::clone(bytes))));
            self.vault.vfs.stock(MOD, modded);
        }
    }

    fn sorted(&self, files: Fetched) -> (Fetched, Fetched) {
        let held = self.modded.borrow();

        files.into_iter().partition(|(name, _)| !held.contains(name))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Library {
    core: Signal<Option<Rc<Core>>>,
    generation: Signal<u64>,
    fault: Signal<Option<Fault>>,
    busy: Signal<bool>,
    data: Signal<u64>,
    phase: Signal<Phase>,
    payload: Signal<Option<Box<str>>>,
    modded: Signal<bool>,
    fetching: Signal<Progress>,
}

const IMAGE_SUFFIXES: [&str; 4] = [".png", ".imgcut", ".mamodel", ".maanim"];

fn is_image(name: &str) -> bool {
    IMAGE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

impl Library {
    pub(crate) fn provide(platform: Platform) -> Self {
        let library = use_context_provider(|| Self {
            core: Signal::new(None),
            generation: Signal::new(0),
            fault: Signal::new(None),
            busy: Signal::new(false),
            data: Signal::new(0),
            phase: Signal::new(Phase { label: Box::from(STARTING), done: 0, total: 0, note: None }),
            payload: Signal::new(None),
            modded: Signal::new(false),
            fetching: Signal::new(Progress::default()),
        });

        use_hook(move || {
            let (nudge, pulses) = unbounded();

            spawn(async move { library.open(platform, nudge, pulses).await })
        });

        library
    }

    async fn open(mut self, platform: Platform, nudge: UnboundedSender<()>, mut pulses: UnboundedReceiver<()>) {
        let phase = self.phase;
        let listing = match platform
            .host()
            .names(Box::new(move |seen| {
                let mut phase = phase;

                phase.set(seen);
            }))
            .await
        {
            Ok(listing) => listing,
            Err(fault) => {
                warn!("The data engine stopped before the file names arrived: {}", fault);
                self.fault.set(Some(fault));
                return;
            }
        };
        let names = listing.names;

        self.payload.set(Some(listing.id));

        let vault = Vault::with_priority(&lang::default_priority());
        let deferred = Arc::new(Deferred { missing: Mutex::new(HashSet::new()), nudge });

        if let Err(err) = vault.vfs.create(Lazy { key: GAME, names, withheld: Vec::new() }) {
            warn!("The game mount could not be created: {}", err);
            self.fault.set(Some(Fault(err.to_string())));
            return;
        }

        vault.vfs.install(Arc::clone(&deferred) as Arc<dyn Loader>);

        let core = Rc::new(Core { vault, deferred, pending: RefCell::default(), modded: RefCell::default(), stocked: RefCell::default(), drawn: RefCell::default(), epoch: Cell::new(0) });

        self.core.set(Some(Rc::clone(&core)));
        self.generation += 1;
        self.data += 1;

        let mut spent = 0;

        while pulses.next().await.is_some() {
            self.busy.set(true);
            spent = self.flush(&platform, &core, spent).await;

            let waiting = !core.deferred.missing.lock().unwrap_or_else(PoisonError::into_inner).is_empty() || !core.pending.borrow().is_empty();

            self.busy.set(waiting);

            if !waiting {
                spent = 0;
                self.fetching.set(Progress::default());
            }
        }
    }

    async fn flush(&mut self, platform: &Platform, core: &Core, spent: usize) -> usize {
        let wanted: Vec<Box<str>> = {
            let mut missing = core.deferred.missing.lock().unwrap_or_else(PoisonError::into_inner);
            let mut pending = core.pending.borrow_mut();

            missing.drain().filter(|name| pending.insert(name.clone())).collect()
        };

        if wanted.is_empty() {
            return spent;
        }

        debug!(count = wanted.len(), "Fetching files the screens asked for");

        let epoch = core.epoch.get();
        let round = Rc::new(Cell::new(0));
        let (fetching, measured) = (self.fetching, Rc::clone(&round));
        let report = Box::new(move |progress: Progress| {
            let mut fetching = fetching;

            measured.set(progress.total);
            fetching.set(Progress { done: spent + progress.done, total: spent + progress.total, scanning: false });
        });
        let outcome = platform.host().fetch(wanted.clone(), report).await;

        {
            let mut pending = core.pending.borrow_mut();

            for name in &wanted {
                pending.remove(name);
            }
        }

        match outcome {
            Ok(_) if core.epoch.get() != epoch => debug!("Fetched files were dropped because the mod changed while they were in flight"),
            Ok(files) => {
                let names: Vec<Box<str>> = files.iter().map(|(name, _)| name.clone()).collect();
                let (vanilla, modded) = core.sorted(files);

                core.shelve(vanilla, modded);

                let mut tables = false;

                for name in &names {
                    let evicted = core.vault.evict(name);

                    tables |= evicted.cats || evicted.enemies || evicted.stages || !is_image(name);
                }

                self.generation += 1;

                if tables {
                    self.data += 1;
                }
            }
            Err(fault) => {
                warn!("Files could not be fetched: {}", fault);
                self.fault.set(Some(fault));
            }
        }

        spent + round.get()
    }

    pub(crate) fn remount(&mut self, mounted: Option<&Mounted>) {
        let Some(core) = self.core.peek().clone() else {
            return;
        };
        let mut touched: Vec<Box<str>> = core.modded.borrow_mut().drain().collect();

        core.stocked.borrow_mut().clear();
        core.epoch.set(core.epoch.get() + 1);
        self.modded.set(mounted.is_some());
        core.vault.vfs.destroy(Lazy { key: MOD, names: Vec::new(), withheld: Vec::new() });

        if let Some(mounted) = mounted {
            match core.vault.vfs.create(Lazy { key: MOD, names: mounted.names.clone(), withheld: mounted.withheld.clone() }) {
                Ok(_) => core.modded.borrow_mut().extend(mounted.names.iter().cloned()),
                Err(err) => warn!("The mod could not be mounted on the page: {err}"),
            }

            touched.extend(mounted.names.iter().cloned());
            touched.extend(mounted.withheld.iter().cloned());
        }

        core.vault.purge(&touched);
        self.generation += 1;
        self.data += 1;
    }

    pub(crate) fn holds(&self, names: &[Box<str>]) -> Vec<Box<str>> {
        self.core.peek().as_ref().map_or_else(Vec::new, |core| {
            let (stocked, drawn) = (core.stocked.borrow(), core.drawn.borrow());

            names.iter().filter(|name| stocked.contains_key(*name) || drawn.contains(*name)).cloned().collect()
        })
    }

    pub(crate) fn retouch(&mut self, mounted: Option<&Mounted>, kept: bool, names: &[Box<str>], fresh: Fetched) {
        let Some(core) = self.core.peek().clone() else {
            return;
        };
        let alike = kept || mounted.is_some_and(|mounted| {
            let held = core.modded.borrow();

            mounted.names.len() == held.len() && mounted.names.iter().all(|name| held.contains(name))
        });

        let written: HashSet<&str> = names.iter().map(AsRef::as_ref).collect();

        if alike {
            core.epoch.set(core.epoch.get() + 1);
            core.vault.vfs.unstock(MOD, names);
            core.stocked.borrow_mut().retain(|name, _| !written.contains(name.as_ref()));
        } else {
            let spared: Fetched = core.stocked.borrow_mut().drain().filter(|(name, _)| !written.contains(name.as_ref())).collect();

            self.remount(mounted);

            let surviving: Fetched = {
                let held = core.modded.borrow();

                spared.into_iter().filter(|(name, _)| held.contains(name)).collect()
            };

            core.shelve(Vec::new(), surviving);
        }

        let (vanilla, modded) = core.sorted(fresh);

        core.shelve(vanilla, modded);

        for name in names {
            core.vault.evict(name);
        }

        self.generation += 1;
        self.data += 1;
    }

    pub(crate) fn relocalize(&mut self, order: &[String]) {
        if let Some(core) = self.core.read().as_ref() {
            core.vault.priority(order);
        }

        self.generation += 1;
        self.data += 1;
    }

    pub(crate) fn tables(&self) -> Option<Rc<Core>> {
        let _ = (self.data)();

        self.core.read().clone()
    }

    pub(crate) fn busy(&self) -> bool {
        (self.busy)()
    }

    pub(crate) fn awaits(&self, names: &[Box<str>]) -> bool {
        self.core.peek().as_ref().is_some_and(|core| {
            let missing = core.deferred.missing.lock().unwrap_or_else(PoisonError::into_inner);
            let pending = core.pending.borrow();

            names.iter().any(|name| missing.contains(name) || pending.contains(name))
        })
    }

    pub(crate) fn waiting(&self) -> bool {
        self.core.peek().as_ref().is_some_and(|core| {
            !core.deferred.missing.lock().unwrap_or_else(PoisonError::into_inner).is_empty() || !core.pending.borrow().is_empty()
        })
    }

    pub(crate) fn fault(&self) -> Option<Fault> {
        (self.fault)()
    }

    pub(crate) fn phase(&self) -> Phase {
        (self.phase)()
    }

    pub(crate) fn fetching(&self) -> Progress {
        (self.fetching)()
    }

    pub(crate) fn detail(done: usize, total: usize) -> Option<String> {
        (total > 0).then(|| format!("{}% / 100%", done * 100 / total))
    }

    pub(crate) fn described(phase: &Phase) -> Option<String> {
        phase.note.as_deref().map(str::to_owned).or_else(|| Self::detail(phase.done, phase.total))
    }

    pub(crate) fn generation(&self) -> u64 {
        (self.generation)()
    }

    pub(crate) fn payload(&self) -> Option<Box<str>> {
        self.payload.peek().clone()
    }

    pub(crate) fn modded(&self) -> bool {
        *self.modded.peek()
    }
}
