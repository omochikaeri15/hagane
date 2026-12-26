use std::cell::{Cell, RefCell};
use std::rc::Rc;

use slint::ComponentHandle;
use tracing::warn;

use foundry::common::notice::{self, ACKNOWLEDGE_LABEL, Front, NOTE, Notice};

use crate::host::Audition;
use crate::pages::Context;
use crate::{AppWindow, DialogKind, Shell};

const HELD: Notice = notice::on(Front::Mobile);
const PARAGRAPH_BREAK: &str = "\n\n";
#[derive(Default)]
pub struct Music {
    audition: RefCell<Audition>,
    playing: Cell<bool>,
}

impl Music {
    pub fn hold(&self, held: bool) {
        self.audition.borrow().hold(held);
    }

    pub fn survey(&self, ui: &AppWindow, context: &Context) {
        let ready = HELD.track.is_some_and(|track| context.engine.vault().vfs.locate(track).is_some());

        ui.global::<Shell>().set_bulletin_ready(ready);
    }

    fn stop(&self, ui: &AppWindow) {
        self.audition.borrow_mut().stop();
        self.show(ui, false);
    }

    fn toggle(&self, ui: &AppWindow, context: &Context) {
        if self.playing.get() {
            return self.stop(ui);
        }

        let Some(track) = HELD.track else {
            return;
        };
        let vault = context.engine.vault();
        let started = vault
            .vfs
            .locate(track)
            .and_then(|path| vault.vfs.read(&path).inspect_err(|err| warn!(path = %path.display(), "The notice's track could not be read: {err}")).ok())
            .is_some_and(|bytes| self.audition.borrow_mut().play(track, bytes, true));

        if !started {
            warn!("The notice's track {track} could not be played");
        }

        ui.global::<Shell>().set_bulletin_ready(started);
        self.show(ui, started);
    }

    fn show(&self, ui: &AppWindow, playing: bool) {
        self.playing.set(playing);
        ui.global::<Shell>().set_bulletin_playing(playing);
    }
}

pub fn wire(window: &AppWindow, context: &Rc<Context>) {
    let shell = window.global::<Shell>();
    let text = HELD.paragraphs().map(notice::plain).collect::<Vec<_>>().join(PARAGRAPH_BREAK);

    shell.set_bulletin_title(HELD.title.into());
    shell.set_bulletin_text(text.into());
    shell.set_bulletin_acknowledge(ACKNOWLEDGE_LABEL.into());
    shell.set_bulletin_note(NOTE.into());
    shell.set_bulletin_tuned(HELD.track.is_some());

    {
        let (weak, context) = (window.as_weak(), Rc::clone(context));

        shell.on_bulletin_acknowledged(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mine = HELD.hash();

            context.memory.update(|held| {
                if !held.acknowledged.contains(&mine) {
                    held.acknowledged.push(mine);
                }
            });
            context.bulletin.stop(&ui);
            ui.global::<Shell>().set_bulletin_open(false);
        });
    }

    {
        let (weak, context) = (window.as_weak(), Rc::clone(context));

        shell.on_bulletin_music(move || {
            if let Some(ui) = weak.upgrade() {
                context.bulletin.toggle(&ui, &context);
            }
        });
    }

    {
        let (weak, context) = (window.as_weak(), Rc::clone(context));

        shell.on_bulletin_closed(move || {
            if let Some(ui) = weak.upgrade() {
                context.bulletin.stop(&ui);
            }
        });
    }

    if HELD.due(notice::today(), &context.memory.get().acknowledged) {
        shell.set_bulletin_open(true);
        shell.invoke_summon(DialogKind::Bulletin);
    }
}
