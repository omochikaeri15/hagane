mod combos;
mod config;
mod jailbreak;
mod lineup;
mod replay;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{button, column, container, markdown, row, rule, scrollable, stack, text, Space};
use iced::{Alignment, Element, Length, Size, Task, Theme};
use tracing::{error, warn};

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::rc::Rc;

use emulator::runtime::{BattleOptions, CASTLE_PART, Setup, SetupUnit, StageEntry, TechLevel, TutorialFlags, VERSION};
use foundry::common::context::GlobalContext;
use foundry::systems::combat::NameBook;
use foundry::common::ids::IdWidths;
use foundry::domains::cat::scanner::CatEntry;
use foundry::domains::sandbox::config::{CatGod, Config};
use foundry::systems::treasure::{Bonus, Catalog};
use foundry::domains::sandbox::keybind::Bind;
use foundry::domains::sandbox::altar::Altars;
use foundry::domains::sandbox::jailbreak::Board;
use foundry::domains::sandbox::vintage;
use foundry::domains::sandbox::purpose;
use foundry::domains::sandbox::snag::{self, Snag};
use foundry::domains::sandbox::{TECHS, TERMS};
use foundry::domains::sandbox::replay as replay_tape;
use foundry::domains::settings::{CombatLook, ReplaySource, SavedBcvName, ScannerConfig, Settings};
use foundry::domains::stage::StageRegistry;
use foundry::Vault;
use codex::files::Localizable;

use crate::app::state::{AppState, SandboxDevice, SandboxState, SandboxTab, SandboxVolume};
use crate::app::theme;
use crate::domains::{cat, stage};
use crate::systems::host::{Action, Diagnostics, Frame as EmuFrame, Guard, Label, Occupant, Session, Vitals};
use crate::systems::host::SheetCache;
use crate::common::dialog;
use crate::common::feedback::Slot;
use crate::widget::{headline, popup, smooth_scroll, toast, Tone};

const BULLET: &str = "- ";
const ACKNOWLEDGE_POPUP: popup::Spec = popup::Spec::new(popup::Kind::Acknowledgment, Size::new(560.0, 485.0));
const FAULT_POPUP: popup::Spec = popup::Spec::new(popup::Kind::Fault, Size::new(460.0, 260.0));
const PURPOSE_POPUP: popup::Spec = popup::Spec::new(popup::Kind::Purpose, Size::new(520.0, 420.0));
const SNAG_POPUP: popup::Spec = popup::Spec::new(popup::Kind::Snag, Size::new(520.0, 360.0));
const SNAG_SAVED_POPUP: popup::Spec = popup::Spec::new(popup::Kind::SnagSaved, Size::new(380.0, 170.0));
const REPORT_FILTER: &str = "Text";
const REPORT_EXTENSIONS: [&str; 1] = ["txt"];
const DIAGNOSTICS_POPUP: popup::Spec = popup::Spec::new(popup::Kind::Diagnostics, Size::new(520.0, 360.0));
const VERSION_POPUP: popup::Spec = popup::Spec::new(popup::Kind::ReplayVersion, Size::new(460.0, 372.0));
const BODY_SIZE: f32 = 14.0;
const READOUT_SIZE: f32 = 13.0;
const READOUT_VALUE_WIDTH: f32 = 90.0;
const READOUT_CELL_PADDING: [u16; 2] = [4, 8];
const READOUT_SPACING: f32 = 4.0;
const READOUT_GAP: f32 = 16.0;
const SPEED_UP_ITEM: i32 = 0;
const CAT_CPU_ITEM: i32 = 3;
const SNIPER_ITEM: i32 = 5;
const CUT_LIFETIME: std::time::Duration = std::time::Duration::from_secs(3);
const REPLAY_TERMINATED: &str = "Replay Terminated!";
const QUALITY_LIFETIME: std::time::Duration = std::time::Duration::from_secs(2);
const RESTART_WINDOW: std::time::Duration = std::time::Duration::from_millis(400);
const BODY_PADDING: f32 = 20.0;
const SCROLLBAR_GAP: f32 = 8.0;
const CHOICE_SPACING: f32 = 12.0;
const CHOICE_GAP: f32 = 18.0;
const OPTION_SPACING: f32 = 12.0;
const PLAY_RESERVE: f32 = 70.0;
const PLAY_MARGIN: f32 = 14.0;
const PLAY_WIDTH: f32 = 160.0;
const TAB_WIDTH: f32 = 90.0;
const TAB_HEIGHT: f32 = 28.0;
const TAB_SIZE: f32 = 13.0;
const TAB_SPACING: f32 = 4.0;
const TAB_PADDING: f32 = 6.0;

#[derive(Debug, Clone)]
pub enum Message {
    Popup(popup::Message),
    OpenUrl(String),
    Agree,
    Disagree,
    Play(bool),
    Tick,
    Tab(SandboxTab),
    Lineup(lineup::Message),
    Jailbreak(jailbreak::Message),
    Config(config::Message),
    Stage(stage::Message),
    FaultPopup(popup::Message),
    PurposePopup(popup::Message),
    PurposeOkay,
    PurposeIgnore,
    SnagPopup(popup::Message),
    SnagExit,
    SnagContinue,
    SnagReport,
    SnagSaved(Option<Result<(), String>>),
    SnagSavedPopup(popup::Message),
    SnagSavedOkay,
    DiagnosticsPopup(popup::Message),
    Terminate,
    Continue,
    Key(String, bool),
    Unfocused,
    CutExpired,
    QualityExpired,
    Replay(replay::Message),
    Watch(bool),
    VersionPopup(popup::Message),
    CloseVersion,
    IgnoreVersion,
    Restamped(Result<(), String>),
    Keepsakes(u64, Vec<(Box<str>, PathBuf)>),
}

fn jailbroken(message: jailbreak::Message) -> Message {
    Message::Jailbreak(message)
}

pub struct State {
    ticket: u64,
    prompt_open: bool,
    prompt: popup::State,
    fault: popup::State,
    purpose: popup::State,
    notice: Vec<markdown::Item>,
    noticed: Option<std::time::Instant>,
    unlocks_in: u32,
    snag: popup::State,
    snag_saved: popup::State,
    snagged: bool,
    files: Option<String>,
    outdated: Option<String>,
    refused: Option<Snag>,
    modded: Option<String>,
    saved: Option<String>,
    diagnostics: popup::State,
    diagnosing: bool,
    probe: Option<Diagnostics>,
    readout: Readout,
    terms: Vec<markdown::Item>,
    cut: Slot<()>,
    quality: Slot<()>,
    quality_notice: String,
    session: Option<Session>,
    density: f32,
    tapped: Option<std::time::Instant>,
    pressing: Vec<Action>,
    lineup: lineup::State,
    jailbreak: jailbreak::State,
    config: config::State,
    replay: replay::State,
    was_running: bool,
    settled: bool,
    unwatched: bool,
    version: popup::State,
    foreign: Option<String>,
    dated: Option<String>,
    altars: Altars,
    castle: Option<i32>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            ticket: 0,
            prompt_open: false,
            prompt: popup::State::default(),
            fault: popup::State::default(),
            purpose: popup::State::default(),
            notice: Vec::new(),
            noticed: None,
            unlocks_in: purpose::WAIT_SECONDS,
            snag: popup::State::default(),
            snag_saved: popup::State::default(),
            snagged: false,
            files: None,
            outdated: None,
            refused: None,
            modded: None,
            saved: None,
            diagnostics: popup::State::default(),
            diagnosing: false,
            probe: None,
            readout: Readout::default(),
            terms: crate::common::markdown::parse(&TERMS.text(BULLET)),
            cut: Slot::default(),
            quality: Slot::default(),
            quality_notice: String::new(),
            session: None,
            density: 1.0,
            tapped: None,
            pressing: Vec::new(),
            lineup: lineup::State::new(0),
            jailbreak: jailbreak::State::default(),
            config: config::State::default(),
            replay: replay::State::new(),
            was_running: false,
            settled: false,
            unwatched: false,
            version: popup::State::default(),
            foreign: None,
            dated: None,
            altars: Altars::default(),
            castle: None,
        }
    }
}

#[derive(Default)]
struct Readout {
    seed: String,
    cats: Vec<(String, String)>,
    enemies: Vec<(String, String)>,
}

impl Readout {
    fn of(probe: &Diagnostics, widths: IdWidths) -> Self {
        let rows = |side: &[Vitals], base: &str, fallback: &str, width: usize| {
            side.iter()
                .map(|vitals| {
                    let label = match &vitals.occupant {
                        Occupant::Base => base.to_owned(),
                        Occupant::Unit { id, name } if name.is_empty() => format!("{fallback} {id:0width$}"),
                        Occupant::Unit { name, .. } => name.clone(),
                    };

                    (label, vitals.hp.to_string())
                })
                .collect()
        };

        Self {
            seed: probe.rng.to_string(),
            cats: rows(&probe.cats, "Cat Base", "Cat", widths.cats),
            enemies: rows(&probe.enemies, "Enemy Base", "Enemy", widths.enemies),
        }
    }
}

pub(crate) fn key_name(key: &iced::keyboard::Key) -> Option<String> {
    match key {
        iced::keyboard::Key::Character(typed) => Some(typed.to_lowercase()),
        iced::keyboard::Key::Named(named) => Some(format!("{named:?}")),
        iced::keyboard::Key::Unidentified => None,
    }
}

fn game_key(event: iced::Event, _status: iced::event::Status, _window: iced::window::Id) -> Option<Message> {
    match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, repeat: false, .. }) => key_name(&key).map(|name| Message::Key(name, true)),
        iced::Event::Keyboard(iced::keyboard::Event::KeyReleased { key, .. }) => key_name(&key).map(|name| Message::Key(name, false)),
        iced::Event::Window(iced::window::Event::Unfocused) => Some(Message::Unfocused),
        _ => None,
    }
}

fn agreement() -> String {
    TERMS.agreement()
}

impl Message {
    pub(crate) fn dropping(cell: foundry::domains::sandbox::Cell) -> Self {
        Self::Lineup(lineup::Message::Drop(cell))
    }

    pub(crate) fn retunes_treasure(&self) -> bool {
        match self {
            Self::Config(config::Message::Treasure(_)) => true,
            Self::Lineup(message) => message.imports(),
            _ => false,
        }
    }

    pub(crate) fn resurfaces_editor(&self) -> bool {
        matches!(
            self,
            Self::Tab(_) | Self::Lineup(lineup::Message::DragEnd | lineup::Message::Cat(cat::Message::SelectTab(_)))
        )
    }
}

impl State {
    pub(crate) fn enter(&mut self, app_state: &AppState, settings: &Settings, ctx: GlobalContext<'_>) -> Task<Message> {
        self.prompt_open = app_state.sandbox.agreement != agreement();
        self.config.enter(&ctx.vault.vfs, ctx.names);
        self.altars = Altars::load(&ctx.vault.vfs);
        self.clamp(app_state);

        let replays = if app_state.sandbox.tab == SandboxTab::Replay { self.refresh_replays(settings, ctx.localizable) } else { Task::none() };

        self.lineup.set_banner_form(settings.sandbox.banner_form);

        let run = self.jailbreak.refresh(&self.lineup.inspector().data.cats, &app_state.sandbox.config, ctx).map(jailbroken);

        Task::batch([self.lineup.enter(app_state, ctx).map(Message::Lineup), replays, run])
    }

    pub(crate) fn set_castle(&mut self, castle: Option<i32>, app_state: &AppState) {
        self.castle = castle;
        self.clamp(app_state);
    }

    fn clamp(&mut self, app_state: &AppState) {
        let cap = self.castle.and_then(|castle| self.altars.level_cap(castle, app_state.sandbox.config.altar()));

        self.lineup.set_altar(cap);
        self.config.set_altar_gimmick(self.castle.is_some_and(|castle| self.altars.seals(castle)));
    }

    pub(crate) fn set_stage_gimmicks(&mut self, cat_god: bool, war_funds: bool, expenses: bool, jailbreak: bool) {
        self.config.set_stage_gimmicks(cat_god, war_funds, expenses, jailbreak);
    }

    pub(crate) fn jailbreak_key(&self) -> Option<jailbreak::Key> {
        self.jailbreak.key()
    }

    pub(crate) fn set_jailbreak_stage(&mut self, stage: i32, app_state: &AppState) {
        self.jailbreak.set_stage(stage, &app_state.sandbox.config);
    }

    pub(crate) fn set_jailbreak(&mut self, key: Option<jailbreak::Key>, board: Option<Board>, app_state: &AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        let shown = self.jailbreak.ready();

        self.jailbreak.set_board(key, board, &app_state.sandbox.config);

        match (shown, self.jailbreak.ready()) {
            (false, true) => self.jailbreak.fit(self.lineup.area()),
            (true, false) => self.lineup.fit(self.jailbreak.area()),
            _ => {}
        }

        if self.jailbreak.ready() {
            self.lineup.close();
        }

        self.jailbreak.refresh(&self.lineup.inspector().data.cats, &app_state.sandbox.config, ctx).map(jailbroken)
    }

    pub(crate) fn jailbreak_ready(&self) -> bool {
        self.jailbreak.ready()
    }

    pub(crate) fn jailbreak_global_open(&self) -> bool {
        self.jailbreak.global_open()
    }

    pub(crate) fn jailbreak_cat_open(&self) -> bool {
        self.jailbreak.cat_open()
    }

    pub(crate) fn jailbreak_unit_open(&self) -> bool {
        self.jailbreak.unit_open()
    }

    pub(crate) fn jailbreak_export_open(&self) -> bool {
        self.jailbreak.export_open()
    }

    pub(crate) fn jailbreak_filter_open(&self) -> bool {
        self.jailbreak.filter_open()
    }

    pub(crate) fn jailbreak_global_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.jailbreak.global_view(window).map(|view| view.map(jailbroken))
    }

    pub(crate) fn jailbreak_cat_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.jailbreak.cat_view(window).map(|view| view.map(jailbroken))
    }

    pub(crate) fn jailbreak_unit_view<'a>(&'a self, window: Size, settings: &'a Settings, app_state: &'a AppState, ctx: GlobalContext<'a>) -> Option<Element<'a, Message>> {
        self.jailbreak.unit_view(window, settings, app_state, ctx).map(|view| view.map(jailbroken))
    }

    pub(crate) fn jailbreak_export_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.jailbreak.export_view(window).map(|view| view.map(jailbroken))
    }

    pub(crate) fn jailbreak_filter_view<'a>(&'a self, window: Size, names: &'a NameBook) -> Option<Element<'a, Message>> {
        self.jailbreak.filter_view(window, names).map(|view| view.map(jailbroken))
    }

    pub(crate) fn set_invadable(&mut self, registry: &StageRegistry) {
        self.config.set_invadable(registry);
    }

    pub(crate) fn set_rules(&mut self, rules: foundry::domains::sandbox::rules::Rules, app_state: &AppState) {
        self.lineup.set_rules(rules, app_state);
    }

    pub(crate) fn set_settled(&mut self, settled: bool) {
        self.settled = settled;
    }

    pub(crate) fn set_modded(&mut self, modded: Option<String>) {
        self.modded = modded;
    }

    pub(crate) fn unwatch(&mut self) {
        self.unwatched = true;
    }

    pub(crate) fn forget_assets(&mut self) {
        if let Some(session) = self.session.as_mut() {
            session.forget_assets();
        }
    }

    pub(crate) fn subscription(&self) -> iced::Subscription<Message> {
        if self.session.as_ref().is_some_and(Session::running) {
            return iced::event::listen_with(game_key);
        }

        iced::Subscription::batch([
            self.lineup.subscription().map(Message::Lineup),
            self.replay.subscription().map(Message::Replay),
            self.jailbreak.subscription().map(jailbroken),
        ])
    }

    pub(crate) fn icon_stream(&mut self) -> Task<Message> {
        Task::batch([self.lineup.icon_stream().map(Message::Lineup), self.jailbreak.icon_stream().map(jailbroken)])
    }

    pub(crate) fn adopt_cats(&mut self, cats: &[CatEntry], app_state: &mut AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        self.config.reload(&ctx.vault.vfs, ctx.names);
        self.lineup.adopt_cats(cats, app_state, ctx).map(Message::Lineup)
    }

    pub(crate) fn set_banner_form(&mut self, banner_form: usize) {
        self.lineup.set_banner_form(banner_form);
    }

    pub(crate) fn set_treasure(&mut self, treasure: Bonus, catalog: &Catalog, config: &Config) {
        self.lineup.set_treasure(treasure);
        self.jailbreak.retreasure(catalog, config);
    }

    pub(crate) fn set_names_dynamic(&mut self, dynamic: bool) {
        self.replay.names_dynamic = dynamic;
    }

    pub(crate) fn inspector(&self) -> Option<&cat::State> {
        self.lineup.unit_open().then(|| self.lineup.inspector())
    }

    pub(crate) fn animation_expanded(&self, app_state: &AppState) -> bool {
        match app_state.sandbox.tab {
            SandboxTab::Lineup => self.lineup.unit_expanded() || (self.jailbreak_ready() && self.jailbreak.unit_expanded()),
            SandboxTab::Replay => self.replay.unit_expanded(),
            _ => false,
        }
    }

    pub(crate) fn expanded_animation_view<'a>(&'a self, settings: &'a Settings, app_state: &'a AppState) -> Option<Element<'a, Message>> {
        match app_state.sandbox.tab {
            SandboxTab::Lineup => self
                .lineup
                .expanded_view(settings, app_state)
                .map(|view| view.map(Message::Lineup))
                .or_else(|| self.jailbreak_ready().then(|| self.jailbreak.expanded_view(settings, app_state)).flatten().map(|view| view.map(jailbroken))),
            SandboxTab::Replay => self.replay.expanded_view(settings, app_state).map(|view| view.map(Message::Replay)),
            _ => None,
        }
    }

    pub(crate) fn unit_popup_open(&self) -> bool {
        self.lineup.unit_open()
    }

    pub(crate) fn orb_popup_open(&self) -> bool {
        self.lineup.orb_open()
    }

    pub(crate) fn filter_popup_open(&self) -> bool {
        self.lineup.filter_open()
    }

    pub(crate) fn unit_popup_view<'a>(
        &'a self,
        window: Size,
        settings: &'a Settings,
        app_state: &'a AppState,
        ctx: GlobalContext<'a>,
    ) -> Option<Element<'a, Message>> {
        self.lineup.unit_popup_view(window, settings, app_state, ctx).map(|view| view.map(Message::Lineup))
    }

    pub(crate) fn orb_popup_view<'a>(&'a self, window: Size, names: &'a NameBook) -> Option<Element<'a, Message>> {
        self.lineup.orb_popup_view(window, names).map(|view| view.map(Message::Lineup))
    }

    pub(crate) fn filter_popup_view<'a>(&'a self, window: Size, names: &'a NameBook) -> Option<Element<'a, Message>> {
        self.lineup.filter_popup_view(window, names).map(|view| view.map(Message::Lineup))
    }

    pub(crate) fn setup(&self, app_state: &AppState, stage: StageEntry) -> Setup {
        let options = &app_state.sandbox;
        let parts = self.config.parts();
        let tutorial = &options.config.tutorial;
        let mut setup = Setup {
            stage,
            tutorial: TutorialFlags {
                battle_cleared: tutorial.battle_cleared,
                deck_seen: tutorial.deck_seen,
                two_rows_seen: tutorial.two_rows_seen,
                cat_god_seen: tutorial.cat_god_seen,
                shop_seen: tutorial.shop_seen,
            },
            ..Setup::default()
        };

        setup.lineup = options
            .roster
            .current()
            .into_iter()
            .flat_map(|lineup| lineup.slots.iter())
            .map(|member| {
                let cat = self.lineup.inspector().cat(member.id);
                let (level, plus) = member.levels(cat.and_then(|cat| cat.unitbuy.level_caps()));
                let groups = cat.and_then(|cat| cat.talent_data.as_ref());

                SetupUnit {
                    unit: member.id as i32,
                    form: member.form as i32,
                    level,
                    plus,
                    talents: member
                        .talents
                        .iter()
                        .filter_map(|(index, level)| {
                            let group = groups?.groups.get(*index as usize)?;

                            Some((i32::from(group.ability_id), i32::from(*level)))
                        })
                        .collect(),
                    orbs: self.lineup.worn(member).map(|(slot, orb)| (slot as i32, orb as i32)).collect(),
                }
            })
            .collect();

        setup.tech[0] = TechLevel { level: 1, plus: 0 };

        for (index, tech) in TECHS.iter().enumerate() {
            let (level, plus) = options.config.tech(index, &parts.techs);

            if let Some(held) = setup.tech.get_mut(tech.slot) {
                *held = TechLevel { level, plus };
            }
        }

        setup.treasures = options.config.treasure.levels();

        setup.altar = options.config.altar();
        setup.war_funds = options.config.war_funds();
        setup.expenses = options.config.expenses();
        setup.cat_god = match options.config.cat_god {
            CatGod::Absent => emulator::runtime::CatGod::Absent,
            CatGod::Present => emulator::runtime::CatGod::Present,
            CatGod::Discounted => emulator::runtime::CatGod::Discounted,
        };

        for (item, off) in options.config.items_off.iter().enumerate() {
            if let Some(stocked) = setup.items.get_mut(item) {
                *stocked = !off;
            }
        }

        setup.speed_engaged = options.config.start_speed.engaged();

        if let Some((picks, fielded)) = self.jailbreak.picks(&options.config, stage.map_id) {
            setup.roguelike = picks;
            setup.lineup = fielded;
        }

        setup.cannon = options.config.cannon.unwrap_or(0);
        setup.style = options.config.style.unwrap_or(0);
        setup.foundation = options.config.foundation.unwrap_or(0);

        setup.parts.entry(setup.cannon).or_default().cannon =
            config::level(&options.config.cannon_level, &parts.cannons, options.config.cannon);
        setup.parts.entry(setup.style).or_default().style =
            config::level(&options.config.style_level, &parts.styles, options.config.style);
        setup.parts.entry(setup.foundation).or_default().foundation =
            config::level(&options.config.foundation_level, &parts.foundations, options.config.foundation);
        setup.parts.entry(CASTLE_PART).or_default().cannon = options.config.castle(parts.castle);

        for levels in setup.parts.values_mut() {
            levels.cannon = levels.cannon.max(1);
        }

        setup
    }

    pub fn transitioning(&self) -> bool {
        self.session.as_ref().is_some_and(Session::running)
    }

    pub fn curtain_frame(&self) -> Option<&Rc<RefCell<EmuFrame>>> {
        self.session.as_ref().map(Session::frame)
    }

    pub fn curtain_covered(&self) -> bool {
        self.session.as_ref().is_some_and(Session::covered)
    }

    pub fn surfaced(&self) -> bool {
        self.session.as_ref().is_some_and(Session::surfaced)
    }

    pub fn curtain_sheets(&self) -> Option<&Rc<RefCell<SheetCache>>> {
        self.session.as_ref().map(Session::sheets)
    }

    pub fn curtain_touches(&self) -> Option<&crate::systems::host::TouchQueue> {
        self.session.as_ref().map(Session::touches)
    }

    pub fn aspect(&self) -> Option<f32> {
        self.session.as_ref().and_then(Session::aspect)
    }

    pub(crate) fn is_replay(path: &Path) -> bool {
        replay::touches_library(path)
    }

    pub(crate) fn relist_replays(&mut self, settings: &Settings, localizable: &Localizable) -> Task<Message> {
        self.replay.relist(settings.scanner_config(None), localizable).map(Message::Replay)
    }

    fn refresh_replays(&mut self, settings: &Settings, localizable: &Localizable) -> Task<Message> {
        self.replay.refresh(settings, localizable).map(Message::Replay)
    }

    pub(crate) fn replay_unit_open(&self) -> bool {
        self.replay.unit_open()
    }

    pub(crate) fn replay_export_open(&self) -> bool {
        self.replay.export_open()
    }

    pub(crate) fn replay_export_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.replay.export_popup_view(window).map(|view| view.map(Message::Replay))
    }

    pub(crate) fn lineup_more_open(&self) -> bool {
        self.lineup.more_open()
    }

    pub(crate) fn lineup_more_view<'a>(&'a self, window: Size, ctx: GlobalContext<'a>) -> Option<Element<'a, Message>> {
        self.lineup.more_popup_view(window, ctx).map(|view| view.map(Message::Lineup))
    }

    pub(crate) fn lineup_manage_open(&self) -> bool {
        self.lineup.manage_open()
    }

    pub(crate) fn lineup_manage_view<'a>(&'a self, window: Size, app_state: &'a AppState) -> Option<Element<'a, Message>> {
        self.lineup.manage_popup_view(window, app_state.sandbox.lineup_action).map(|view| view.map(Message::Lineup))
    }

    pub(crate) fn replay_more_open(&self) -> bool {
        self.replay.more_open()
    }

    pub(crate) fn replay_more_view<'a>(&'a self, window: Size, ctx: GlobalContext<'a>) -> Option<Element<'a, Message>> {
        self.replay.more_popup_view(window, ctx).map(|view| view.map(Message::Replay))
    }

    pub(crate) fn jailbreak_more_open(&self) -> bool {
        self.jailbreak.more_open()
    }

    pub(crate) fn jailbreak_more_view<'a>(&'a self, window: Size, ctx: GlobalContext<'a>) -> Option<Element<'a, Message>> {
        self.jailbreak.more_view(window, ctx).map(|view| view.map(jailbroken))
    }

    pub(crate) fn lineup_export_open(&self) -> bool {
        self.lineup.export_open()
    }

    pub(crate) fn lineup_export_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.lineup.export_popup_view(window).map(|view| view.map(Message::Lineup))
    }

    pub(crate) fn replay_unit_view<'a>(
        &'a self,
        window: Size,
        settings: &'a Settings,
        app_state: &'a AppState,
        ctx: GlobalContext<'a>,
    ) -> Option<Element<'a, Message>> {
        self.replay.unit_popup_view(window, settings, app_state, ctx).map(|view| view.map(Message::Replay))
    }

    pub(crate) fn replay_collision(&self) -> bool {
        self.replay.collision()
    }

    pub(crate) fn set_collision(&mut self, look: Option<CombatLook>) {
        self.session.get_or_insert_with(Session::new).set_collision(look);
    }

    pub(crate) fn watch(&mut self, width: f32, height: f32, options: &SandboxState, source: ReplaySource, checked: bool) {
        let Some(reel) = self.replay.reel() else {
            return;
        };

        if !checked && let Some(recorded) = self.replay.foreign_version() {
            self.foreign = Some(if recorded.is_empty() { "Unknown".to_owned() } else { recorded.to_owned() });
            popup::raise(VERSION_POPUP.kind());

            return;
        }

        self.foreign = None;

        let density = self.density;
        let session = self.session.get_or_insert_with(Session::new);

        session.set_density(density);
        session.set_phone(options.device == SandboxDevice::Phone);
        session.set_lag(options.lag());
        session.resize(width, height);
        session.watch(reel, source);
        self.refused = None;
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        if let Some(session) = self.session.as_mut() {
            session.resize(width, height);
        }
    }

    pub fn set_density(&mut self, density: f32) {
        self.density = density;

        if let Some(session) = self.session.as_mut() {
            session.set_density(density);
        }
    }

    pub(crate) fn gather_keepsakes(&mut self, vault: Arc<Vault>, save: replay_tape::Save, config: ScannerConfig) -> Task<Message> {
        self.ticket += 1;

        let ticket = self.ticket;

        Task::perform(smol::unblock(move || replay::gather_keepsakes(&vault, save, &config)), move |files| Message::Keepsakes(ticket, files))
    }

    pub(crate) fn guard(&mut self, guard: Option<Guard>) {
        self.session.get_or_insert_with(Session::new).guard(guard);
    }

    pub(crate) fn start(&mut self, width: f32, height: f32, options: &SandboxState, setup: Setup, label: Option<Label>, auto_save: Option<SavedBcvName>) {
        let density = self.density;
        let session = self.session.get_or_insert_with(Session::new);

        session.set_density(density);
        session.set_auto_save(auto_save);
        session.set_recording(label.is_some());
        session.label(label.unwrap_or_default());
        session.equip(setup);
        session.set_phone(options.device == SandboxDevice::Phone);
        session.set_lag(options.lag());
        session.resize(width, height);
        session.configure(BattleOptions {
            music: SandboxVolume::nearest(options.music_volume).percent(),
            effects: SandboxVolume::nearest(options.effects_volume).percent(),
            two_rows: options.two_rows,
            vibrate: options.vibrate,
        });
        session.begin();
        self.refused = None;
    }

    pub(crate) fn update(&mut self, message: Message, settings: &mut Settings, app_state: &mut AppState, ctx: GlobalContext<'_>) -> Task<Message> {
        match message {
            Message::Popup(msg) => {
                if self.prompt.update(msg, ACKNOWLEDGE_POPUP) {
                    return Task::done(Message::Disagree);
                }

                Task::none()
            }
            Message::OpenUrl(url) => {
                if let Err(err) = open::that(&url) {
                    warn!("Failed to open URL {}: {}", url, err);
                }

                Task::none()
            }
            Message::Agree => {
                app_state.sandbox.agreement = agreement();
                self.prompt_open = false;

                Task::none()
            }
            Message::Disagree => {
                self.prompt_open = false;

                Task::none()
            }
            Message::Play(_) | Message::Watch(_) => Task::none(),
            Message::VersionPopup(msg) => {
                if self.version.update(msg, VERSION_POPUP) {
                    self.foreign = None;
                    self.dated = None;
                }

                Task::none()
            }
            Message::CloseVersion => {
                self.foreign = None;
                self.dated = None;

                Task::none()
            }
            Message::IgnoreVersion => {
                if self.dated.take().is_some() {
                    vintage::clear(VERSION);

                    return Task::done(Message::Play(true));
                }

                self.foreign = None;

                let Some(target) = self.replay.target() else {
                    return Task::none();
                };

                Task::perform(smol::unblock(move || replay_tape::restamp(&target, VERSION)), Message::Restamped)
            }
            Message::Keepsakes(ticket, files) => {
                if ticket == self.ticket
                    && let Some(session) = self.session.as_mut()
                {
                    session.keepsakes(files);
                }

                Task::none()
            }
            Message::Restamped(outcome) => match outcome {
                Ok(()) => Task::done(Message::Watch(true)),
                Err(reason) => {
                    warn!("The replay's version could not be updated: {reason}");
                    self.refused = Some(Snag::unopened(format!("The replay's version could not be updated: {reason}")));
                    self.files = vintage::highest();
                    popup::raise(SNAG_POPUP.kind());

                    Task::none()
                }
            },
            Message::Replay(msg) => self.replay.update(msg, settings, app_state, ctx).map(Message::Replay),
            Message::DiagnosticsPopup(msg) => {
                if self.diagnostics.update(msg, DIAGNOSTICS_POPUP) {
                    self.close_diagnostics();
                }

                Task::none()
            }
            Message::FaultPopup(msg) => {
                if self.fault.update(msg, FAULT_POPUP) {
                    return Task::done(Message::Terminate);
                }

                Task::none()
            }
            Message::Continue => {
                if let Some(session) = self.session.as_mut() {
                    session.resume();
                }

                Task::none()
            }
            Message::PurposePopup(msg) => {
                if self.purpose.update(msg, PURPOSE_POPUP)
                    && let Some(session) = self.session.as_mut()
                {
                    session.abandon();
                }

                Task::none()
            }
            Message::PurposeOkay => {
                if let Some(session) = self.session.as_mut() {
                    session.halt();
                }

                Task::none()
            }
            Message::PurposeIgnore => {
                if self.unlocks_in > 0 {
                    return Task::none();
                }

                app_state.sandbox.purpose = purpose::agreement();

                if let Some(session) = self.session.as_mut() {
                    session.proceed();
                }

                Task::none()
            }
            Message::SnagPopup(msg) => {
                if self.snag.update(msg, SNAG_POPUP) {
                    return Task::done(Message::SnagExit);
                }

                Task::none()
            }
            Message::SnagExit => {
                if self.refused.take().is_none()
                    && let Some(session) = self.session.as_mut()
                {
                    session.abandon();
                }

                Task::none()
            }
            Message::SnagContinue => {
                if let Some(session) = self.session.as_mut() {
                    session.proceed();
                }

                Task::none()
            }
            Message::SnagReport => {
                let Some(held) = self.held_snag() else {
                    return Task::none();
                };
                let report = snag::Report {
                    platform: std::env::consts::OS,
                    replicated: VERSION,
                    files: self.files.as_deref(),
                    modded: self.modded.as_deref(),
                    snag: held,
                }
                    .text();

                Task::perform(
                    async move {
                        let path = dialog::save(snag::FILE, REPORT_FILTER, &REPORT_EXTENSIONS).await?;

                        Some(std::fs::write(&path, report).map_err(|err| {
                            error!("The sandbox error report could not be written to {}: {err}", path.display());

                            err.to_string()
                        }))
                    },
                    Message::SnagSaved,
                )
            }
            Message::SnagSaved(outcome) => {
                self.saved = match outcome {
                    Some(Ok(())) => Some(snag::SAVED.to_owned()),
                    Some(Err(reason)) => Some(format!("{}: {reason}", snag::UNSAVED)),
                    None => return Task::none(),
                };
                popup::raise(SNAG_SAVED_POPUP.kind());

                Task::none()
            }
            Message::SnagSavedPopup(msg) => {
                if self.snag_saved.update(msg, SNAG_SAVED_POPUP) {
                    self.saved = None;
                }

                Task::none()
            }
            Message::SnagSavedOkay => {
                self.saved = None;

                Task::none()
            }
            Message::CutExpired => {
                self.cut.expire();

                Task::none()
            }
            Message::QualityExpired => {
                self.quality.expire();

                Task::none()
            }
            Message::Key(name, pressed) => {
                let Some(session) = self.session.as_mut() else {
                    return Task::none();
                };
                let Some(bind) = settings.sandbox.keys.bound(&name) else {
                    return Task::none();
                };

                if session.watching() && !matches!(bind, Bind::Pause | Bind::Diagnostics | Bind::Quality | Bind::Collision) {
                    return Task::none();
                }

                let action = match bind {
                    Bind::Slot(slot) => Action::Slot(i32::from(slot)),
                    Bind::SpeedUp => Action::Item(SPEED_UP_ITEM),
                    Bind::CatCpu => Action::Item(CAT_CPU_ITEM),
                    Bind::Sniper => Action::Item(SNIPER_ITEM),
                    Bind::Worker => Action::Worker,
                    Bind::Cannon => Action::Cannon,
                    Bind::ZoomOut => Action::ZoomOut,
                    Bind::ZoomIn => Action::ZoomIn,
                    Bind::Left => Action::PanLeft,
                    Bind::Right => Action::PanRight,
                    Bind::Pause => Action::Pause,
                    Bind::Diagnostics => {
                        if pressed {
                            self.diagnosing = !self.diagnosing;
                        }

                        return Task::none();
                    }
                    Bind::Quality => {
                        if !pressed {
                            return Task::none();
                        }

                        app_state.sandbox.cycle_quality();
                        self.quality_notice = format!("Image Quality {}%", app_state.sandbox.quality());

                        return self.quality.set_after((), Message::QualityExpired, QUALITY_LIFETIME);
                    }
                    Bind::Collision => {
                        if !pressed {
                            return Task::none();
                        }

                        let shown = if session.watching() {
                            self.replay.flip_collision()
                        } else {
                            app_state.sandbox.show_collision = !app_state.sandbox.show_collision;
                            app_state.sandbox.show_collision
                        };

                        session.set_collision(shown.then(|| settings.animation.combat_look()));
                        self.quality_notice = match shown {
                            true => "Collision On".to_owned(),
                            false => "Collision Off".to_owned(),
                        };

                        return self.quality.set_after((), Message::QualityExpired, QUALITY_LIFETIME);
                    }
                    Bind::Restart => {
                        if pressed {
                            let now = std::time::Instant::now();
                            let doubled = self.tapped.take().is_some_and(|at| now.duration_since(at) <= RESTART_WINDOW);

                            if doubled {
                                session.restart();
                            } else {
                                self.tapped = Some(now);
                            }
                        }

                        return Task::none();
                    }
                };

                if !pressed {
                    self.pressing.retain(|kept| *kept != action);
                } else if !self.pressing.contains(&action) {
                    self.pressing.push(action);
                }

                session.key(action, pressed);

                Task::none()
            }
            Message::Unfocused => {
                let held = std::mem::take(&mut self.pressing);

                if let Some(session) = self.session.as_mut() {
                    for action in held {
                        session.key(action, false);
                    }
                }

                Task::none()
            }
            Message::Terminate => {
                if let Some(session) = self.session.as_mut() {
                    session.terminate();
                }

                Task::none()
            }
            Message::Tab(tab) => {
                app_state.sandbox.tab = tab;

                if tab == SandboxTab::Replay {
                    return self.refresh_replays(settings, ctx.localizable);
                }

                Task::none()
            }
            Message::Stage(_) => Task::none(),
            Message::Lineup(msg) => {
                let imports = msg.imports();
                let task = self.lineup.update(msg, settings, app_state, ctx).map(Message::Lineup);

                if imports {
                    self.clamp(app_state);
                }

                task
            }
            Message::Jailbreak(msg) => self.jailbreak.update(msg, &self.lineup.inspector().data.cats, settings, app_state, ctx).map(jailbroken),
            Message::Config(msg) => {
                self.config.update(msg, &mut app_state.sandbox);
                self.clamp(app_state);

                if let Some(session) = self.session.as_mut() {
                    session.set_phone(app_state.sandbox.device == SandboxDevice::Phone);
                    session.set_lag(app_state.sandbox.lag());
                }

                self.retune(&app_state.sandbox);

                Task::none()
            }
            Message::Tick => {
                let running = self.session.as_ref().is_some_and(Session::running);

                let mut replays = if self.was_running && !running && app_state.sandbox.tab == SandboxTab::Replay {
                    self.refresh_replays(settings, ctx.localizable)
                } else {
                    Task::none()
                };

                self.was_running = running;

                if let Some(session) = self.session.as_mut() {
                    if self.unwatched {
                        session.unwatch();
                    }

                    session.tick(&ctx.vault.vfs, self.settled);

                    match session.purpose() {
                        Some(reason) => {
                            if self.noticed.is_none() {
                                self.notice = crate::common::markdown::parse(&reason.text());
                                self.noticed = Some(std::time::Instant::now());
                            }

                            let waited = self.noticed.map_or(0, |noticed| u32::try_from(noticed.elapsed().as_secs()).unwrap_or(u32::MAX));

                            self.unlocks_in = purpose::WAIT_SECONDS.saturating_sub(waited);
                        }
                        None => {
                            self.noticed = None;
                            self.unlocks_in = purpose::WAIT_SECONDS;
                        }
                    }

                    match (session.snag(), self.snagged) {
                        (Some(held), false) => {
                            self.snagged = true;
                            self.refused = None;
                            self.files = vintage::highest();
                            self.outdated = self.files.as_deref().filter(|files| held.engine() && vintage::older(files, VERSION)).map(|files| snag::outdated(files, VERSION));
                        }
                        (None, true) => {
                            self.snagged = false;
                            self.outdated = None;
                            self.saved = None;
                        }
                        _ => {}
                    }

                    match session.diagnose().filter(|_| self.diagnosing) {
                        Some(probe) => {
                            if self.probe.as_ref() != Some(&probe) {
                                self.readout = Readout::of(&probe, IdWidths::of(ctx.vault));
                                self.probe = Some(probe);
                            }
                        }
                        None => {
                            self.diagnosing = false;
                            self.probe = None;
                        }
                    }

                    if let Some(options) = session.take_options() {
                        app_state.sandbox.music_volume = options.music;
                        app_state.sandbox.effects_volume = options.effects;
                        app_state.sandbox.two_rows = options.two_rows;
                        app_state.sandbox.vibrate = options.vibrate;
                    }

                    let cut = session.take_cut().then(|| self.cut.set_after((), Message::CutExpired, CUT_LIFETIME));

                    replays = Task::batch([replays, cut.unwrap_or_else(Task::none)]);
                }

                replays
            }
        }
    }

    fn close_diagnostics(&mut self) {
        self.diagnosing = false;
        self.probe = None;
    }

    pub fn diagnostics_open(&self) -> bool {
        self.probe.is_some()
    }

    pub fn diagnostics_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.probe.as_ref()?;

        Some(self.diagnostics.view("Live Diagnostics", DIAGNOSTICS_POPUP, window, Message::DiagnosticsPopup, move || self.diagnostics_content(), None))
    }

    fn diagnostics_content(&self) -> Element<'_, Message> {
        column![
            column![
                container(theme::bold_text("Seed").size(READOUT_SIZE)).style(theme::zebra_table_header).padding(READOUT_CELL_PADDING).width(Length::Fill).align_x(Horizontal::Center),
                container(text(self.readout.seed.as_str()).size(READOUT_SIZE))
                    .style(|theme: &Theme| theme::zebra_table_row(theme, 0))
                    .padding(READOUT_CELL_PADDING)
                    .width(Length::Fill)
                    .align_x(Horizontal::Center),
            ],
            row![Self::readout_side("Enemies", &self.readout.enemies), Self::readout_side("Cats", &self.readout.cats)].spacing(READOUT_GAP).height(Length::Fill),
        ]
            .spacing(OPTION_SPACING)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(BODY_PADDING)
            .into()
    }

    fn readout_header<'a>(label: String, value: &'a str) -> Element<'a, Message> {
        container(
            row![
                theme::bold_text(label).size(READOUT_SIZE).width(Length::Fill),
                theme::bold_text(value).size(READOUT_SIZE).width(Length::Fixed(READOUT_VALUE_WIDTH)).align_x(Horizontal::Right),
            ]
                .spacing(READOUT_SPACING)
                .align_y(Alignment::Center),
        )
            .style(theme::zebra_table_header)
            .padding(READOUT_CELL_PADDING)
            .width(Length::Fill)
            .into()
    }

    fn readout_row<'a>(index: usize, name: &'a str, value: &'a str) -> Element<'a, Message> {
        container(
            row![
                text(name).size(READOUT_SIZE).width(Length::Fill),
                text(value).size(READOUT_SIZE).width(Length::Fixed(READOUT_VALUE_WIDTH)).align_x(Horizontal::Right),
            ]
                .spacing(READOUT_SPACING)
                .align_y(Alignment::Center),
        )
            .style(move |theme: &Theme| theme::zebra_table_row(theme, index))
            .padding(READOUT_CELL_PADDING)
            .width(Length::Fill)
            .into()
    }

    fn readout_side<'a>(title: &'a str, rows: &'a [(String, String)]) -> Element<'a, Message> {
        let listed = rows
            .iter()
            .enumerate()
            .fold(column![], |listed, (index, (name, hp))| listed.push(Self::readout_row(index, name, hp)));

        column![
            Self::readout_header(format!("{title} ({})", rows.len()), "HP"),
            smooth_scroll(scrollable(listed).width(Length::Fill).height(Length::Fill).spacing(SCROLLBAR_GAP)),
        ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    pub fn cut_toast(&self) -> Element<'_, Message> {
        headline(REPLAY_TERMINATED, self.cut.is_set())
    }

    pub fn quality_toast(&self) -> Element<'_, Message> {
        toast(&self.quality_notice, None, self.quality.is_set(), Tone::Info)
    }

    pub fn fault_open(&self) -> bool {
        self.session.as_ref().is_some_and(Session::faulted)
    }

    pub fn frozen(&self) -> bool {
        self.fault_open()
    }

    pub fn purpose_open(&self) -> bool {
        self.session.as_ref().and_then(Session::purpose).is_some()
    }

    pub fn purpose_view(&self, window: Size, ui_theme: Theme) -> Option<Element<'_, Message>> {
        self.purpose_open().then(|| {
            self.purpose.view(purpose::TITLE, PURPOSE_POPUP, window, Message::PurposePopup, move || self.purpose_content(&ui_theme), None)
        })
    }

    fn purpose_content(&self, ui_theme: &Theme) -> Element<'_, Message> {
        let ignore = match self.unlocks_in {
            0 => theme::sized_button(purpose::IGNORE, theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button).on_press(Message::PurposeIgnore),
            left => theme::sized_button(format!("{left}s"), theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button),
        };

        column![
            smooth_scroll(
                scrollable(
                    markdown::view(&self.notice, markdown::Settings::with_text_size(BODY_SIZE, theme::markdown_style(ui_theme)))
                        .map(Message::OpenUrl)
                )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .spacing(SCROLLBAR_GAP)
            ),
            Space::new().height(CHOICE_GAP),
            row![
                theme::sized_button(purpose::OKAY, theme::POPUP_ACTION_BUTTON_WIDTH, theme::success_button).on_press(Message::PurposeOkay),
                ignore,
            ]
                .spacing(CHOICE_SPACING),
        ]
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(BODY_PADDING)
            .into()
    }

    fn held_snag(&self) -> Option<&Snag> {
        self.session.as_ref().and_then(Session::snag).or(self.refused.as_ref())
    }

    pub fn snag_open(&self) -> bool {
        self.held_snag().is_some()
    }

    pub fn snag_view(&self, window: Size) -> Option<Element<'_, Message>> {
        let held = self.held_snag()?;
        let outdated = self.outdated.as_deref().filter(|_| self.refused.is_none());

        Some(self.snag.view(held.title(), SNAG_POPUP, window, Message::SnagPopup, move || Self::snag_content(held, outdated), None))
    }

    fn snag_content<'a>(held: &'a Snag, outdated: Option<&'a str>) -> Element<'a, Message> {
        let shown: Element<'a, Message> = match outdated {
            Some(notice) => theme::bold_text(notice).size(BODY_SIZE).into(),
            None => text(held.error.as_str()).size(BODY_SIZE).into(),
        };
        let mut body = column![].spacing(OPTION_SPACING).width(Length::Fill).height(Length::Fill);

        if outdated.is_none() {
            body = body.push(text(held.lead()).size(BODY_SIZE));
        }

        body = body.push(smooth_scroll(scrollable(shown).width(Length::Fill).height(Length::Fill).spacing(SCROLLBAR_GAP)));

        if let Some(closing) = held.closing() {
            body = body.push(text(closing).size(BODY_SIZE));
        }

        let mut choices = row![theme::sized_button(snag::EXIT, theme::POPUP_ACTION_BUTTON_WIDTH, theme::success_button).on_press(Message::SnagExit)].spacing(CHOICE_SPACING);

        if !held.fatal() {
            choices = choices.push(theme::sized_button(snag::CONTINUE, theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button).on_press(Message::SnagContinue));
        }

        choices = choices.push(theme::sized_button(snag::REPORT, theme::POPUP_ACTION_BUTTON_WIDTH, theme::neutral_button).on_press(Message::SnagReport));

        column![body, Space::new().height(CHOICE_GAP), choices]
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(BODY_PADDING)
            .into()
    }

    pub fn snag_saved_open(&self) -> bool {
        self.saved.is_some()
    }

    pub fn snag_saved_view(&self, window: Size) -> Option<Element<'_, Message>> {
        let notice = self.saved.as_deref()?;

        Some(self.snag_saved.view(snag::REPORT, SNAG_SAVED_POPUP, window, Message::SnagSavedPopup, move || Self::snag_saved_content(notice), None))
    }

    fn snag_saved_content(notice: &str) -> Element<'_, Message> {
        column![
            smooth_scroll(scrollable(text(notice).size(BODY_SIZE)).width(Length::Fill).height(Length::Fill).spacing(SCROLLBAR_GAP)),
            Space::new().height(CHOICE_GAP),
            theme::sized_button(snag::OKAY, theme::POPUP_ACTION_BUTTON_WIDTH, theme::success_button).on_press(Message::SnagSavedOkay),
        ]
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(BODY_PADDING)
            .into()
    }

    pub fn fault_view(&self, window: Size) -> Option<Element<'_, Message>> {
        let reason = self.session.as_ref().filter(|session| session.faulted())?.failure()?;

        Some(self.fault.view("FAULT", FAULT_POPUP, window, Message::FaultPopup, move || Self::fault_content(reason), None))
    }

    fn fault_content(reason: &str) -> Element<'_, Message> {
        column![
            text("The game attempted to crash due to a fault").size(BODY_SIZE),
            smooth_scroll(scrollable(text(reason).size(BODY_SIZE)).width(Length::Fill).height(Length::Fill).spacing(SCROLLBAR_GAP)),
            Space::new().height(CHOICE_GAP),
            row![
                theme::sized_button("Continue", theme::POPUP_ACTION_BUTTON_WIDTH, theme::success_button).on_press(Message::Continue),
                theme::sized_button("Terminate", theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button).on_press(Message::Terminate),
            ]
                .spacing(CHOICE_SPACING),
        ]
            .spacing(OPTION_SPACING)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(BODY_PADDING)
            .into()
    }

    pub fn version_popup_open(&self) -> bool {
        self.foreign.is_some() || self.dated.is_some()
    }

    pub(crate) fn outdated(&mut self, checked: bool) -> bool {
        self.dated = if checked { None } else { vintage::stale(VERSION) };

        if self.dated.is_some() {
            popup::raise(VERSION_POPUP.kind());
        }

        self.dated.is_some()
    }

    pub fn version_view(&self, window: Size) -> Option<Element<'_, Message>> {
        let (notice, onward) = match (self.dated.as_deref(), self.foreign.as_deref()) {
            (Some(files), _) => (Self::dated_notice(files), Message::Play(true)),
            (None, Some(recorded)) => (Self::foreign_notice(recorded), Message::Watch(true)),
            (None, None) => return None,
        };

        Some(self.version.view("Version Mismatch", VERSION_POPUP, window, Message::VersionPopup, move || Self::version_content(notice.clone(), onward.clone()), None))
    }

    fn dated_notice(files: &str) -> String {
        format!(
            "Last import yielded game files from version {files}, but Sandbox currently replicates game version {VERSION}.\n\n\
             Game files from an earlier game version may cause stage initialization to fail, unexpected game faults, or incorrect and undefined behavior. \
             If you encounter any issues, you can resolve them by importing the most recent game version among all four regions.\n\n\
             Ignore marks your highest import version as working in game version {VERSION}, so you won't be asked again until the game version changes."
        )
    }

    fn foreign_notice(recorded: &str) -> String {
        format!(
            "This replay was recorded in game version {recorded}, but Sandbox currently replicates game version {VERSION}.\n\n\
             Replays recorded in a different game version may play out differently, desync, or crash partway through. \
             If the replay crashes due to missing files, try setting Replay Source to VFS under Settings > Sandbox.\n\n\
             Ignore marks this replay as working in game version {VERSION}, so you won't be asked again until the game version changes."
        )
    }

    fn version_content<'a>(notice: String, onward: Message) -> Element<'a, Message> {
        column![
            smooth_scroll(scrollable(text(notice).size(BODY_SIZE)).width(Length::Fill).height(Length::Fill).spacing(SCROLLBAR_GAP)),
            Space::new().height(CHOICE_GAP),
            row![
                theme::sized_button("Close", theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button).on_press(Message::CloseVersion),
                theme::sized_button("Ignore", theme::POPUP_ACTION_BUTTON_WIDTH, theme::warning_button).on_press(Message::IgnoreVersion),
                theme::sized_button("Continue", theme::POPUP_ACTION_BUTTON_WIDTH, theme::success_button).on_press(onward),
            ]
                .spacing(CHOICE_SPACING),
        ]
            .spacing(OPTION_SPACING)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(BODY_PADDING)
            .into()
    }

    pub fn prompt_open(&self) -> bool {
        self.prompt_open
    }

    pub fn prompt_view(&self, window: Size, ui_theme: Theme) -> Option<Element<'_, Message>> {
        self.prompt_open.then(|| {
            self.prompt.view("Acknowledgment", ACKNOWLEDGE_POPUP, window, Message::Popup, move || self.prompt_content(&ui_theme), None)
        })
    }

    fn prompt_content(&self, ui_theme: &Theme) -> Element<'_, Message> {
        column![
            smooth_scroll(
                scrollable(
                    markdown::view(&self.terms, markdown::Settings::with_text_size(BODY_SIZE, theme::markdown_style(ui_theme)))
                        .map(Message::OpenUrl)
                )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .spacing(SCROLLBAR_GAP)
            ),
            Space::new().height(CHOICE_GAP),
            row![
                theme::sized_button("Agree", theme::POPUP_ACTION_BUTTON_WIDTH, theme::success_button).on_press(Message::Agree),
                theme::sized_button("Disagree", theme::POPUP_ACTION_BUTTON_WIDTH, theme::danger_button).on_press(Message::Disagree),
            ]
                .spacing(CHOICE_SPACING),
        ]
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(BODY_PADDING)
            .into()
    }

    fn retune(&mut self, options: &SandboxState) {
        if let Some(session) = self.session.as_mut() {
            session.retune(options.music_volume, options.effects_volume);
        }
    }

    pub(crate) fn view<'a>(
        &'a self,
        app_state: &'a AppState,
        staged: Option<Element<'a, stage::Message>>,
        playable: bool,
        catalog: &'a Catalog,
    ) -> Element<'a, Message> {
        let options = &app_state.sandbox;
        let tabs = [
            (SandboxTab::Lineup, "Lineup"),
            (SandboxTab::Stage, "Stage"),
            (SandboxTab::Config, "Config"),
            (SandboxTab::Replay, "Replay"),
        ];
        let mut bar = row![].spacing(TAB_SPACING);

        for (tab, label) in tabs {
            let chosen = options.tab == tab;

            bar = bar.push(
                button(theme::centered_text(label).size(TAB_SIZE))
                    .width(Length::Fixed(TAB_WIDTH))
                    .height(Length::Fixed(TAB_HEIGHT))
                    .on_press(Message::Tab(tab))
                    .style(move |theme: &Theme, status| theme::header_toggle_button(theme, status, chosen, true)),
            );
        }

        let body: Element<'a, Message> = match (options.tab, staged) {
            (SandboxTab::Stage, Some(staged)) => staged.map(Message::Stage),
            (SandboxTab::Config, _) => self.config.view(options, catalog, PLAY_RESERVE).map(Message::Config),
            (SandboxTab::Replay, _) => self.replay.view(PLAY_RESERVE).map(Message::Replay),
            _ if self.jailbreak.ready() => self.jailbreak.view().map(jailbroken),
            _ => self.lineup.view(app_state).map(Message::Lineup),
        };

        let page = column![
            container(bar).width(Length::Fill).align_x(Horizontal::Center).padding([TAB_PADDING, 0.0]),
            rule::horizontal(1),
            body,
        ]
            .width(Length::Fill)
            .height(Length::Fill);

        let launch = if options.tab == SandboxTab::Replay {
            theme::sized_button("Watch", PLAY_WIDTH, theme::primary_button)
                .on_press_maybe(self.replay.reel().is_some().then_some(Message::Watch(false)))
        } else {
            theme::sized_button("Play", PLAY_WIDTH, theme::primary_button).on_press_maybe(playable.then_some(Message::Play(false)))
        };

        let play = container(launch)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Bottom)
            .padding(PLAY_MARGIN);

        stack![page, play].into()
    }

    pub(crate) fn playable(&self, app_state: &AppState, staged: bool) -> bool {
        let jailed = self.jailbreak.key().is_some_and(|_| self.jailbreak.ready());

        staged && if jailed { self.jailbreak.within_budget() } else { app_state.sandbox.roster.current().is_some_and(|lineup| !lineup.slots.is_empty()) }
    }
}
