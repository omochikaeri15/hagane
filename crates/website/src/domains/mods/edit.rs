use std::rc::Rc;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use tracing::warn;

use foundry::domains::settings::Settings as GameSettings;

use std::collections::HashMap;

use foundry::systems::editor::panel::View;

use crate::platform::edit::{BcuCommand, EditCommand, EditState, FinderView};
use crate::platform::{Platform, Progress};

use super::{Caches, ModsState};

#[derive(Clone, Copy)]
pub(super) struct Editing {
    pub(super) finder_open: Signal<bool>,
    pub(super) form_open: Signal<bool>,
    pub(super) finder: Signal<Option<Rc<FinderView>>>,
    pub(super) form: Signal<Option<Rc<View>>>,
    pub(super) extent: Signal<(f32, f32)>,
    pub(super) building: Signal<bool>,
    pub(super) scanned: Signal<Progress>,
    pub(super) typed: Signal<HashMap<u32, String>>,
    typing: Signal<u32>,
}

impl Editing {
    pub(super) fn new() -> Self {
        Self {
            finder_open: Signal::new(false),
            form_open: Signal::new(false),
            finder: Signal::new(None),
            form: Signal::new(None),
            extent: Signal::new((0.0, 0.0)),
            building: Signal::new(false),
            scanned: Signal::new(Progress::default()),
            typed: Signal::new(HashMap::new()),
            typing: Signal::new(0),
        }
    }

    pub(super) fn begin(self, mods: ModsState, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>) {
        let (mut open, mut building) = (self.finder_open, self.building);
        let held = settings.peek();
        let command = EditCommand::Open { config: held.scanner_config(None), values: held.files.editor_mode };

        open.set(true);
        building.set(true);
        self.send(mods, platform, caches, settings, command);
    }

    pub(super) fn send(self, mods: ModsState, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, command: EditCommand) {
        let scanned = self.scanned;
        let mut typing = self.typing;
        let typed = matches!(command, EditCommand::Changed { .. } | EditCommand::Bcu(BcuCommand::Aim { .. }));
        let pending = platform.host().edit(
            command,
            Box::new(move |progress| {
                let mut scanned = scanned;

                if *scanned.peek() != progress {
                    scanned.set(progress);
                }
            }),
        );
        let (platform, caches) = (platform.clone(), caches.clone());

        if typed {
            let next = *typing.peek() + 1;

            typing.set(next);
        }

        spawn_forever(async move {
            let outcome = pending.await;

            if typed {
                let left = typing.peek().saturating_sub(1);

                typing.set(left);
            }

            match outcome {
                Ok(state) => self.adopt(mods, &platform, &caches, settings, state),
                Err(fault) => {
                    warn!("An edit could not be carried out: {fault}");
                    mods.notify(&platform, format!("Failed | {fault}"));
                    mods.managing.failed(&platform, fault.to_string());
                    mods.managing.viewing(None);
                    mods.managing.joining(None);
                    mods.managing.boarding(None);
                    self.drop_views();
                }
            }
        });
    }

    fn drop_views(self) {
        let (mut finder, mut form, mut finder_open, mut form_open, mut building) = (self.finder, self.form, self.finder_open, self.form_open, self.building);

        finder.set(None);
        form.set(None);
        building.set(false);

        if *finder_open.peek() {
            finder_open.set(false);
        }

        if *form_open.peek() {
            form_open.set(false);
        }
    }

    fn adopt(self, mods: ModsState, platform: &Platform, caches: &Caches, settings: Signal<GameSettings>, state: EditState) {
        let (mut finder, mut form, mut finder_open, mut form_open, mut building, mut typed) = (self.finder, self.form, self.finder_open, self.form_open, self.building, self.typed);

        building.set(false);

        if state.finder.is_none() && *finder_open.peek() {
            finder_open.set(false);
        }

        finder.set(state.finder.map(Rc::new));

        match state.form {
            Some(view) => {
                if *self.typing.peek() == 0 && !typed.peek().is_empty() {
                    typed.set(HashMap::new());
                }

                let mut extent = self.extent;

                if *extent.peek() != state.extent {
                    extent.set(state.extent);
                }

                form.set(Some(Rc::new(view)));

                if !*form_open.peek() {
                    form_open.set(true);
                }
            }
            None => {
                form.set(None);

                if *form_open.peek() {
                    form_open.set(false);
                }
            }
        }

        if let Some(reason) = state.refused {
            mods.managing.failed(platform, reason.to_string());
            mods.notify(platform, reason.into_string());
        }

        if state.board.is_some() && *self.typing.peek() == 0 && !typed.peek().is_empty() {
            typed.set(HashMap::new());
        }

        mods.managing.boarding(state.board);
        mods.managing.viewing(state.audit);
        mods.managing.joining(state.merge);

        if let Some(verdict) = state.verdict {
            mods.managing.landed(platform, verdict.note, verdict.passed);
        }

        if let Some(changed) = state.changed {
            caches.absorb(platform, settings, changed);
        }
    }
}
