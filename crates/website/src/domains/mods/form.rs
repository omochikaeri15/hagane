mod tree;

use dioxus::prelude::*;
use tracing::warn;

use foundry::systems::editor::panel::Guard;

use crate::platform::edit::EditCommand;
use crate::platform::{Platform, Tune};
use crate::systems::context;
use crate::widget::Popup;

use super::{Caches, state};

use foundry::common::files::player::{Loudness, Repeat, Transport};

use tree::{Brush, Deed, Tunes};

const GUARD_MS: u32 = 2000;
const HEADER_HEIGHT: f32 = 28.0;
const FALLBACK_TITLE: &str = "Edit";

#[component]
pub(super) fn Form(caches: Caches) -> Element {
    let platform = use_context::<Platform>();
    let settings = context::settings();
    let mods = state();
    let editing = mods.editing;
    let mut query = use_signal(String::new);
    let mut typed = editing.typed;
    let mut armed: Signal<Option<u32>> = use_signal(|| None);
    let mut guard_round = use_signal(|| 0u32);
    let mut over_open = use_signal(|| false);
    let mut failing = use_signal(|| false);
    let mut retry = use_signal(|| 0u32);
    let tunes = Tunes {
        live: use_signal(|| None),
        transport: use_signal(Transport::default),
        repeat: use_signal(Repeat::default),
        loudness: use_signal(Loudness::default),
        refused: use_signal(|| false),
    };
    let open = (editing.form_open)();
    let view = (editing.form)();
    let sender = Callback::new({
        let (platform, caches) = (platform.clone(), caches.clone());

        move |command: EditCommand| editing.send(mods, &platform, &caches, settings, command)
    });
    let keeper = Callback::new(move |(id, value): (u32, String)| {
        typed.write().insert(id, value);
    });
    let quiet = Callback::new(move |command: EditCommand| {
        if armed.peek().is_some() {
            armed.set(None);
        }

        sender.call(command);
    });
    let press = Callback::new({
        let platform = platform.clone();

        move |(id, guard, deed): (u32, Guard, Deed)| {
            if guard != Guard::Free && *armed.peek() != Some(id) {
                let next = *guard_round.peek() + 1;
                let sleeper = platform.clone();

                guard_round.set(next);
                armed.set(Some(id));
                spawn(async move {
                    sleeper.host().sleep(GUARD_MS).await;

                    if *guard_round.peek() == next {
                        armed.set(None);
                    }
                });

                return;
            }

            if armed.peek().is_some() {
                armed.set(None);
            }

            match deed {
                Deed::Send(command) => {
                    if command == EditCommand::Restore {
                        retry.with_mut(|round| *round = round.wrapping_add(1));
                    }

                    sender.call(command);
                }
                Deed::Choose(id, accept) => {
                    let choosing = platform.host().choose_file(&accept);

                    spawn(async move {
                        match choosing.await {
                            Ok(Some(chosen)) => sender.call(EditCommand::Upload { id, file: chosen.token }),
                            Ok(None) => {}
                            Err(fault) => warn!("A file could not be picked for the editor: {fault}"),
                        }
                    });
                }
            }
        }
    });
    let brush = Brush { form: editing.form, typed, armed, failing, query, send: quiet, keep: keeper, press, tunes, over: false };
    let lapse = view.as_ref().and_then(|view| view.lapse);
    let failed = view.as_ref().is_some_and(|view| view.failed);
    let retried = retry();
    let (lapser, flasher) = (platform.clone(), platform.clone());

    use_effect(use_reactive!(|lapse| {
        let Some(stamp) = lapse else {
            return;
        };
        let sleeper = lapser.clone();

        spawn(async move {
            sleeper.host().sleep(GUARD_MS).await;

            if editing.form.peek().as_ref().and_then(|view| view.lapse) == Some(stamp) {
                sender.call(EditCommand::Lapsed);
            }
        });
    }));
    use_effect(use_reactive!(|(failed, retried)| {
        if *failing.peek() != failed {
            failing.set(failed);
        }

        if !failed {
            return;
        }

        let sleeper = flasher.clone();

        spawn(async move {
            sleeper.host().sleep(GUARD_MS).await;

            if *retry.peek() == retried && *failing.peek() {
                failing.set(false);
            }
        });
    }));
    let over = view.as_ref().is_some_and(|view| view.over.is_some());
    let shut = view.as_ref().and_then(|view| view.shut);
    let playing = tunes.transport.read().playing();
    let mut ticking = use_signal(|| false);
    let (hushing, pacing, parting) = (platform.clone(), platform.clone(), platform.clone());

    use_effect(use_reactive!(|(open, over)| {
        if !open || !over {
            tunes.stop(&hushing);
        }
    }));
    use_effect(use_reactive!(|playing| {
        if !playing {
            return;
        }

        if ticking.replace(true) {
            return;
        }

        let pacer = pacing.clone();

        spawn(async move {
            while tunes.transport.peek().playing() {
                pacer.host().frame().await;
                tunes.follow(&pacer);
            }

            ticking.set(false);
        });
    }));
    use_drop(move || {
        if tunes.live.peek().is_some() {
            tree::order(&parting, Tune::Stop);
        }
    });

    use_effect(use_reactive!(|open| {
        if !open && editing.form.peek().is_some() {
            query.set(String::new());
            armed.set(None);
            sender.call(EditCommand::Finish);
        }
    }));
    use_effect(use_reactive!(|over| {
        if *over_open.peek() != over {
            over_open.set(over);
        }
    }));
    use_effect(move || {
        if !over_open()
            && editing.form.peek().as_ref().is_some_and(|view| view.over.is_some())
            && let Some(id) = shut
        {
            sender.call(EditCommand::Pressed(id));
        }
    });

    let Some(body) = view.as_ref().and_then(|view| view.body.as_ref()) else {
        return rsx! {};
    };
    let (across, down) = (editing.extent)();
    let family = view.as_ref().map(|view| view.family.clone()).unwrap_or_default();
    let title = view.as_ref().map_or_else(|| FALLBACK_TITLE.to_owned(), |view| view.title.clone());
    let drawn = tree::draw(body, &mut Vec::new(), brush);
    let above = view.as_ref().and_then(|view| view.over.as_deref()).and_then(|held| {
        let body = held.body.as_ref()?;
        let (across, down) = tree::over_extent(&held.family);

        Some((held.title.clone(), held.family.clone(), across, down, tree::draw(body, &mut Vec::new(), Brush { over: true, ..brush })))
    });

    rsx! {
        Popup { title, open: editing.form_open, width: across, class: "form-popup fam-{family}",
            div { class: "tree-shell", style: "--tree-height: {down - HEADER_HEIGHT}px;", {drawn} }
        }
        if let Some((title, family, across, down, drawn)) = above {
            Popup { title, open: over_open, width: across, class: "form-popup fam-{family}",
                div { class: "tree-shell", style: "--tree-height: {down - HEADER_HEIGHT}px;", {drawn} }
            }
        }
    }
}
