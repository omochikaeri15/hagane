use std::cell::RefCell;

use js_sys::Uint8Array;
use tracing::warn;
use wasm_bindgen::JsCast;
use web_sys::{File, FileReaderSync};

use foundry::common::game::aim::Roster;
use foundry::common::game::ids::IdWidths;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::enemy::scanner::EnemyEntry;
use foundry::domains::mods::bcu::{self, Desk, Ground, Ledger, Note, Pack, Probe, Seat, LEDGER};
use foundry::domains::settings::ScannerConfig;
use foundry::domains::stage::{GlobalMapId, GlobalStageId};
use foundry::systems::editor::maker::{self, Wanted};
use foundry::systems::editor::{Focus, Realm, Sources};

use crate::domains::stage::category;
use crate::mods::{self, MOD_KEY};
use crate::platform::edit::{BcuCommand, BoardLine, BoardNote, BoardView};
use crate::worker::{self, Engine, Scanned};

use super::spoken;

const TITLE: &str = "BCU Import";
const UNPLACED: &str = "Nothing in the game by that";
const IDLE_NOTE: &str = "Type what each one replaces, then Import\nFill Down counts up from the row you last typed in\nAnything left blank is skipped";
const FRESH_NOTE: &str = "Made when you import, then filled from the pack";
const NOTHING: &str = "Nothing to import in this pack";
const NO_FILE: &str = "no file came with the import";
const CACHE: &str = ".cache";

enum Status {
    Pending,
    Imported { warned: bool },
    Failed(String),
}

struct Line {
    typed: String,
    seat: Seat,
    caption: String,
    status: Status,
}

impl Line {
    fn pending(&self) -> bool {
        matches!(self.status, Status::Pending)
    }

    fn shown(&self) -> (String, Option<bool>) {
        match (&self.status, self.seat.ready()) {
            (Status::Imported { warned: false }, _) => ("Imported".to_owned(), Some(true)),
            (Status::Imported { warned: true }, _) => ("Imported with a warning".to_owned(), Some(true)),
            (Status::Failed(reason), _) => (format!("Failed\n{reason}"), Some(false)),
            (Status::Pending, true) => (self.caption.clone(), None),
            (Status::Pending, false) if self.typed.trim().is_empty() => (String::new(), None),
            (Status::Pending, false) => (UNPLACED.to_owned(), None),
        }
    }
}

struct Muster<'a> {
    cats: &'a [CatEntry],
    enemies: &'a [EnemyEntry],
}

impl Roster for Muster<'_> {
    fn cat(&self, id: u32, form: usize) -> Option<String> {
        let held = self.cats.iter().find(|cat| cat.id == id)?;

        held.forms.get(form)?.then(|| held.names.get(form).and_then(Clone::clone).unwrap_or_default())
    }

    fn cat_named(&self, name: &str) -> Option<(u32, usize)> {
        if name.trim().is_empty() {
            return None;
        }

        self.cats.iter().find_map(|cat| {
            let form = cat.names.iter().position(|held| held.as_deref() == Some(name))?;

            Some((cat.id, form))
        })
    }

    fn enemy(&self, id: u32) -> Option<String> {
        self.enemies.iter().find(|enemy| enemy.id == id).map(|enemy| enemy.name.clone())
    }

    fn enemy_named(&self, name: &str) -> Option<u32> {
        if name.trim().is_empty() {
            return None;
        }

        self.enemies.iter().find(|enemy| enemy.name == name).map(|enemy| enemy.id)
    }
}

struct Importing {
    config: ScannerConfig,
    probe: Option<Probe>,
    wrong: bool,
    pack: Option<Pack>,
    ledger: Ledger,
    lines: Vec<Line>,
    current: Option<usize>,
    notes: Vec<Note>,
    alert: String,
    wrote: bool,
}

thread_local! {
    static IMPORTING: RefCell<Option<Importing>> = const { RefCell::new(None) };
}

fn ledger_path() -> String {
    format!("{CACHE}/{LEDGER}")
}

fn given(call: u32) -> Result<Vec<u8>, String> {
    let file: File = worker::attached(call).and_then(|held| held.dyn_into().ok()).ok_or(NO_FILE)?;
    let buffer = FileReaderSync::new().and_then(|reader| reader.read_as_array_buffer(&file)).map_err(worker::describe)?;

    Ok(Uint8Array::new(&buffer).to_vec())
}

impl Importing {
    fn seat(&mut self, pack: Pack) {
        self.lines = pack.items.iter().map(|_| Line { typed: String::new(), seat: Seat::None, caption: String::new(), status: Status::Pending }).collect();
        self.ledger = Ledger::parsed(mods::kept(&ledger_path()).as_deref());
        self.alert = if pack.items.is_empty() { NOTHING.to_owned() } else { String::new() };
        self.pack = Some(pack);
        self.probe = None;
        self.current = None;
        self.notes.clear();
    }

    fn unlock(&mut self, password: &str) {
        let Some(probe) = self.probe.as_ref() else {
            return;
        };

        match probe.open(password) {
            Ok(pack) => {
                self.wrong = false;
                self.seat(pack);
            }
            Err(reason) if reason == bcu::WRONG_PASSWORD => self.wrong = true,
            Err(reason) => {
                self.alert = reason;
                self.probe = None;
            }
        }
    }

    fn resolve(&mut self, engine: &Engine, scans: &Scanned, at: usize) {
        let Some(pack) = self.pack.as_ref() else {
            return;
        };
        let muster = Muster { cats: &scans.cats, enemies: &scans.enemies };
        let widths = IdWidths::of_rosters(&scans.cats, &scans.enemies);

        if let Some(line) = self.lines.get_mut(at).filter(|line| line.pending()) {
            line.seat = pack.resolve(&engine.vault.vfs, at, &line.typed, &muster, &scans.stages.registry);
            line.caption = line.seat.caption(widths).unwrap_or_default();
        }
    }

    fn ready(&self) -> Vec<(usize, Seat)> {
        self.lines.iter().enumerate().filter(|(_, line)| line.pending() && line.seat.ready()).map(|(at, line)| (at, line.seat.clone())).collect()
    }

    fn study(&mut self, engine: &Engine) {
        let seated = self.current.and_then(|at| self.lines.get(at).map(|line| (at, line.seat.clone()))).filter(|(_, seat)| seat.ready());

        self.notes = match (seated, self.pack.as_ref()) {
            (Some((_, seat)), _) if seat.wish().is_some() => vec![Note { text: FRESH_NOTE.to_owned(), grave: false }],
            (Some((at, seat)), Some(pack)) => {
                let seats = self.ready();
                let planned = pack.planned(&self.ledger, seats.iter().map(|(at, seat)| (*at, seat)));

                pack.convert(&Desk::light(&engine.vault.vfs, MOD_KEY), at, &seat, &planned).map_or_else(|reason| vec![Note { text: reason, grave: true }], |converted| converted.notes)
            }
            _ => Vec::new(),
        };
    }

    fn fill(&mut self, engine: &Engine, scans: &Scanned) {
        let Some((kind, from)) = self.current.and_then(|from| self.pack.as_ref()?.items.get(from).map(|item| (item.kind, from))) else {
            return;
        };
        let mut typed = self.lines.get(from).map_or_else(String::new, |line| line.typed.clone());
        let later: Vec<usize> = (from + 1..self.lines.len()).filter(|at| self.pack.as_ref().and_then(|pack| pack.items.get(*at)).is_some_and(|item| item.kind == kind)).collect();

        for at in later {
            let Some(next) = bcu::advance(kind, &typed) else {
                break;
            };

            typed.clone_from(&next);

            if let Some(line) = self.lines.get_mut(at).filter(|line| line.pending()) {
                line.typed = next;
            }

            self.resolve(engine, scans, at);
        }
    }

    fn author(&mut self, engine: &Engine, scans: &Scanned, plan: &mut Vec<(usize, Seat)>) {
        let wishing: Vec<usize> = plan.iter().filter(|(_, seat)| seat.wish().is_some()).map(|(at, _)| *at).collect();

        if wishing.is_empty() {
            return;
        }

        let wanted: Vec<Wanted> = wishing
            .iter()
            .filter_map(|at| {
                let wish = self.lines.get(*at)?.seat.wish()?;

                Some(match wish.map {
                    Some(map) => Wanted::Stage(GlobalMapId { category: wish.category.clone(), map }),
                    None => Wanted::Map { category: wish.category.clone(), group: self.pack.as_ref().and_then(|pack| pack.group(*at)).unwrap_or(*at) },
                })
            })
            .collect();
        let (names, localizable) = spoken(engine);
        let sources = Sources {
            vault: &engine.vault,
            cats: &scans.cats,
            enemies: &scans.enemies,
            registry: &scans.stages.registry,
            drops: &scans.stages.dictionaries.drop_chara_registry,
            cat_names: &scans.stages.dictionaries.cat_name_registry,
            names: &names,
            localizable: &localizable,
            category: category::display_name,
            order: category::sort_order,
        };
        let focus = Focus { realm: Realm::Stages, cat: None, form: 0, enemy: None, category: None, map: None, stage: None, active_mod: Some(MOD_KEY.to_owned()), unlocked: false };
        let made = maker::build(maker::plan(&sources, &focus, MOD_KEY, &wanted), &engine.vault.vfs);
        let widths = IdWidths::of_rosters(&scans.cats, &scans.enemies);

        for (at, result) in wishing.into_iter().zip(made) {
            let Some(line) = self.lines.get_mut(at) else {
                continue;
            };

            match result {
                Ok(fresh) => {
                    let id = GlobalStageId { category: fresh.category, map: fresh.map, stage: fresh.stage };
                    let seat = Seat::Stage(Ground::fresh(&id, fresh.ground, fresh.table, fresh.titles, fresh.global));

                    line.caption = seat.caption(widths).unwrap_or_default();

                    if let Some(held) = plan.iter_mut().find(|(row, _)| *row == at) {
                        held.1.clone_from(&seat);
                    }

                    line.seat = seat;
                    self.wrote = true;
                }
                Err(reason) => {
                    line.status = Status::Failed(reason);
                    plan.retain(|(row, _)| *row != at);
                }
            }
        }
    }

    fn import(&mut self, engine: &Engine, scans: &Scanned) {
        let mut plan = self.ready();

        self.alert.clear();

        if plan.is_empty() {
            return;
        }

        self.author(engine, scans, &mut plan);

        let Some(pack) = self.pack.as_ref() else {
            return;
        };
        let landed = pack.install_many(&engine.vault.vfs, MOD_KEY, &plan, &mut self.ledger);

        self.wrote |= landed.iter().any(|(_, result)| result.is_ok());

        for (at, result) in landed {
            if let Some(line) = self.lines.get_mut(at) {
                line.status = match result {
                    Ok(held) => Status::Imported { warned: held.notes.iter().any(|note| note.grave) },
                    Err(reason) => Status::Failed(reason),
                };
            }
        }

        if let Some(body) = self.ledger.body()
            && let Err(err) = mods::keep(&ledger_path(), &body)
        {
            warn!("What a BCU import placed could not be written down, a later import will not find it: {err}");
        }
    }

    fn view(&self) -> BoardView {
        let lines = self
            .pack
            .iter()
            .flat_map(|pack| pack.items.iter().zip(&self.lines))
            .map(|(item, line)| {
                let (status, passed) = line.shown();

                BoardLine { kind: item.kind.label().into(), name: item.name.as_str().into(), hint: item.kind.hint().into(), typed: line.typed.clone(), status, passed, open: line.pending() }
            })
            .collect();
        let prompt = self.current.and_then(|at| self.pack.as_ref()?.items.get(at)).map_or(IDLE_NOTE, |item| item.kind.prompt());

        BoardView {
            title: TITLE.to_owned(),
            locked: self.probe.is_some(),
            wrong: self.wrong,
            lines,
            current: self.current.and_then(|at| u32::try_from(at).ok()),
            notes: self.notes.iter().map(|note| BoardNote { text: note.text.clone(), grave: note.grave }).collect(),
            prompt: prompt.to_owned(),
            alert: self.alert.clone(),
        }
    }
}

pub(super) fn shut() {
    IMPORTING.with(|held| *held.borrow_mut() = None);
}

pub(super) fn view() -> Option<BoardView> {
    IMPORTING.with(|held| held.borrow().as_ref().map(Importing::view))
}

pub(super) fn command(engine: &Engine, call: u32, command: BcuCommand) -> bool {
    let mut session = IMPORTING.with(|held| held.borrow_mut().take());

    if let BcuCommand::Open { config, .. } = &command {
        let mut fresh = Importing {
            config: config.clone(),
            probe: None,
            wrong: false,
            pack: None,
            ledger: Ledger::default(),
            lines: Vec::new(),
            current: None,
            notes: Vec::new(),
            alert: String::new(),
            wrote: false,
        };

        match given(call).and_then(Probe::parse) {
            Ok(probe) if probe.protected() => fresh.probe = Some(probe),
            Ok(probe) => match probe.open("") {
                Ok(pack) => fresh.seat(pack),
                Err(reason) => fresh.alert = reason,
            },
            Err(reason) => fresh.alert = reason,
        }

        session = Some(fresh);
    }

    let Some(mut importing) = session else {
        return false;
    };
    let scans = worker::scanned(engine, &importing.config, call);
    let mut wrote = false;

    match command {
        BcuCommand::Open { .. } => {}
        BcuCommand::Unlock(password) => importing.unlock(&password),
        BcuCommand::Aim { row, typed } => {
            let at = row as usize;

            if let Some(line) = importing.lines.get_mut(at).filter(|line| line.pending()) {
                line.typed = typed;
            }

            importing.current = Some(at);
            importing.resolve(engine, &scans, at);
            importing.study(engine);
        }
        BcuCommand::Focus(row) => {
            importing.current = Some(row as usize);
            importing.study(engine);
        }
        BcuCommand::Fill => {
            importing.fill(engine, &scans);
            importing.study(engine);
        }
        BcuCommand::Clear => {
            for at in 0..importing.lines.len() {
                if let Some(line) = importing.lines.get_mut(at).filter(|line| line.pending()) {
                    line.typed.clear();
                    line.seat = Seat::None;
                    line.caption.clear();
                }
            }

            importing.notes.clear();
        }
        BcuCommand::Import => {
            importing.import(engine, &scans);
            wrote = std::mem::take(&mut importing.wrote);
            importing.study(engine);
        }
        BcuCommand::Leave => return false,
    }

    IMPORTING.with(|held| *held.borrow_mut() = Some(importing));

    wrote
}
