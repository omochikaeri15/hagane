use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;

use codex::files::{Localizable, Param};
use foundry::common::context::GlobalContext;
use foundry::common::game;
use foundry::domains::settings::Settings;
use foundry::systems::combat::{Bodies, NameBook};
use foundry::systems::treasure::{Bonus, Catalog};
use foundry::Vault;

use crate::systems::library::{Core, Library};

pub(crate) struct Globals {
    pub(crate) core: Rc<Core>,
    pub(crate) param: Param,
    pub(crate) localizable: Localizable,
    pub(crate) names: Arc<NameBook>,
    pub(crate) catalog: Arc<Catalog>,
    pub(crate) treasure: Bonus,
    bodies: Cell<Bodies>,
}

#[derive(Clone)]
pub(crate) struct Shared(pub(crate) Rc<Globals>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Globals {
    fn build(core: Rc<Core>, settings: &Settings) -> Self {
        let vault = core.vault();
        let param = game::param(&vault.vfs).unwrap_or_default();
        let localizable = game::localizable(&vault.vfs);
        let names = Arc::new(if vault.vds.names.english(&vault.vfs) { vault.vds.names.plain(&vault.vfs) } else { vault.vds.names.book(&vault.vfs, &localizable) });
        let catalog = vault.vds.treasures.catalog(&vault.vfs);
        let treasure = Bonus::resolve(&catalog, &settings.general.treasures);

        Self { core, param, localizable, names, catalog, treasure, bodies: Cell::default() }
    }

    pub(crate) fn vault(&self) -> &Vault {
        self.core.vault()
    }

    pub(crate) fn aim(&self, bodies: Bodies) {
        self.bodies.set(bodies);
    }

    pub(crate) fn bodies(&self) -> Bodies {
        self.bodies.get()
    }

    pub(crate) fn context(&self) -> GlobalContext<'_> {
        GlobalContext { param: &self.param, localizable: &self.localizable, vault: self.core.vault(), treasure: &self.treasure, names: &self.names, bodies: self.bodies.get() }
    }
}

pub(crate) fn provide(library: Library, settings: Signal<Settings>) -> Memo<Option<Shared>> {
    let globals = use_memo(move || library.tables().map(|core| Shared(Rc::new(Globals::build(core, &settings.read())))));

    use_context_provider(|| globals);

    globals
}

pub(crate) fn globals() -> Option<Shared> {
    use_context::<Memo<Option<Shared>>>()()
}

pub(crate) fn shared() -> Memo<Option<Shared>> {
    use_context::<Memo<Option<Shared>>>()
}

pub(crate) fn settings() -> Signal<Settings> {
    use_context::<Signal<Settings>>()
}
