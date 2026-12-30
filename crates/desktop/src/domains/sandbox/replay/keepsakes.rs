use std::path::PathBuf;
use std::sync::Arc;

use iced::Size;
use codex::files::{Localizable, Param};

use emulator::runtime::CASTLE_PART;
use foundry::common::context::GlobalContext;
use foundry::systems::combat::{Bodies, NameBook};
use foundry::domains::sandbox::loadout as sheet;
use foundry::domains::sandbox::replay::{self as tape, Save, Summary};
use foundry::domains::settings::{ScannerConfig, Settings};
use foundry::systems::treasure::Bonus;
use foundry::Vault;

use crate::app::state::AppState;
use crate::domains::cat;

use super::{Message, State};

const WINDOW: Size = Size::new(1280.0, 720.0);

pub(crate) fn gather(vault: &Vault, save: Save, config: &ScannerConfig) -> Vec<(Box<str>, PathBuf)> {
    let staged = Arc::new(tape::staged(Summary { save: Some(save), ..Summary::default() }, vault.fork(), config));
    let (param, localizable) = (Param::default(), Localizable::default());
    let treasure = Bonus::default();
    let names = NameBook::default();
    let (mut settings, mut app_state) = (Settings::default(), AppState::default());
    let mut page = State::new();

    page.staged = Some(Arc::clone(&staged));
    drop(page.adopt(Arc::clone(&staged), &localizable));
    drop(page.view(0.0, Default::default(), Default::default()));

    for slot in 0..page.tiles.len() {
        let ctx = GlobalContext { param: &param, localizable: &localizable, vault: &staged.vault, treasure: &treasure, names: &names, bodies: Bodies::default() };

        page.open_unit(slot, ctx);
        drop(page.unit_popup_view(WINDOW, &settings, &app_state, ctx));

        let walk = page.tiles.get(slot).and_then(|tile| page.inspector.cat(tile.id)).map(cat::popup_walk).unwrap_or_default();

        for step in walk {
            drop(page.update(Message::Cat(step), &mut settings, &mut app_state, ctx));
            drop(page.unit_popup_view(WINDOW, &settings, &app_state, ctx));
        }
    }

    sheet::rehearse(&staged, CASTLE_PART);
    tape::kept(&staged.vault)
}
