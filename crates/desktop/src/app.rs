use std::collections::HashSet;
use std::fmt::{self, Write};
use std::hash::{Hash, Hasher};
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc;
use iced::widget::{button, column, container, markdown, opaque, operation, row, rule, scrollable, stack, Space};
use iced::{task, window, Element, Length, Size, Subscription, Task, Theme};
use codex::{chapter::Category, files::{Localizable, Param}};
use rustc_hash::FxHasher;
use smol::Timer;
use tracing::{debug, info, trace, warn};

use foundry::common::context::GlobalContext;
use foundry::systems::combat::{Bodies, NameBook};
use foundry::common::game::{localizable, param};
use foundry::common::files::io::json;
use foundry::common::layout::{SIDEBAR_BAR_MARGIN, SIDEBAR_BAR_WIDTH, SIDEBAR_PADDING, SIDEBAR_WIDTH, TAB_HEIGHT, TAB_RULE_GAP, TAB_RULE_HEIGHT, TAB_SPACING, TAB_TEXT_SIZE};
use foundry::common::nav;
use foundry::domains::cat::files as cat_files;
use foundry::domains::cat::scanner as cat_scanner;
use foundry::domains::enemy::scanner as enemy_scanner;
use foundry::domains::mods as foundry_mods;
use foundry::domains::mods::bcu;
use foundry::domains::sandbox::purpose;
use foundry::common::system::architecture;
use foundry::domains::seedtrack::{has_game_data, region_of};
use foundry::domains::settings::{GraphicsBackend, Settings, UpdateMode};
use foundry::domains::stage::lottery::Lottery;
use foundry::domains::stage::scanner::{self as stage_scanner, Touch};
use foundry::domains::stage::{navigate::{invaded_stage, is_invader, is_invasion, map_screen_slot}, GlobalMapId, GlobalStageId};
use foundry::systems::backup;
use foundry::systems::treasure::{Bonus, Catalog};
use foundry::{ContentStore, Evicted, StageStore, Vault};

use crate::common::feedback::Slot;
use crate::common::fonts;
use crate::common::watcher::{self, Asset, Change};
use crate::domains::{cat, enemy, files, help, home, import, mining, mods, prototype, sandbox, seedtrack, settings as gui_settings, stage, studio, utilities};
use crate::systems::animation;
use crate::systems::host;
use crate::editor;
use crate::widget::{fade, nightly_label, popup, slide, smooth_scroll, Slide};

use state::AppState;

mod errors;
pub(crate) mod graphics;
pub(crate) mod logging;
mod notice;
pub(crate) mod startup;
pub mod state;
pub(crate) mod theme;
pub(crate) mod timing;
mod updater;

pub use theme::AppTheme;

#[derive(PartialEq, Clone, Copy, serde::Deserialize, serde::Serialize, Debug)]
pub enum Page {
    Home,
    Sandbox,
    Cats,
    Enemies,
    Stages,
    Seedtrack,
    Mods,
    Files,
    Import,
    Mining,
    Studio,
    Utilities,
    Prototype,
    Help,
    Settings,
}

impl Page {
    const fn of(spot: nav::Page) -> Self {
        match spot {
            nav::Page::Home => Self::Home,
            nav::Page::Sandbox => Self::Sandbox,
            nav::Page::Cats => Self::Cats,
            nav::Page::Enemies => Self::Enemies,
            nav::Page::Stages => Self::Stages,
            nav::Page::Seedtrack => Self::Seedtrack,
            nav::Page::Mods => Self::Mods,
            nav::Page::Studio => Self::Studio,
            nav::Page::Utilities => Self::Utilities,
            nav::Page::Prototype => Self::Prototype,
            nav::Page::Import => Self::Import,
            nav::Page::Files => Self::Files,
            nav::Page::Mining => Self::Mining,
            nav::Page::Manual => Self::Help,
            nav::Page::Settings => Self::Settings,
        }
    }

    pub(crate) fn listed(spot: nav::Page, nightly: bool) -> Option<Self> {
        let page = Self::of(spot);

        (nightly || !page.nightly()).then_some(page)
    }

    pub(crate) fn nightly(self) -> bool {
        self == Self::Prototype
    }
}

fn fullscreen_key(event: iced::Event, _status: iced::event::Status, _window: window::Id) -> Option<Message> {
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, repeat: false, .. }) = event else {
        return None;
    };

    (key == iced::keyboard::Key::Named(iced::keyboard::key::Named::F11)).then_some(Message::ToggleFullscreen)
}

fn window_rescaled(event: iced::Event, _status: iced::event::Status, _window: window::Id) -> Option<Message> {
    let iced::Event::Window(window::Event::Rescaled(scale)) = event else {
        return None;
    };

    Some(Message::WindowScaled(scale))
}

fn undo_pressed(event: iced::keyboard::Event) -> bool {
    let iced::keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
        return false;
    };

    let iced::keyboard::Key::Character(typed) = key else {
        return false;
    };

    modifiers.command() && typed.as_str().eq_ignore_ascii_case("z")
}

fn undo_key(event: iced::keyboard::Event) -> Option<Message> {
    undo_pressed(event).then_some(Message::Studio(studio::Message::Undo))
}

fn rewind_key(event: iced::keyboard::Event) -> Option<Message> {
    undo_pressed(event).then_some(Message::Prototype(prototype::Message::Undo))
}

fn drop_key(event: iced::Event, status: iced::event::Status, _window: window::Id) -> Option<Message> {
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, repeat: false, .. }) = event else {
        return None;
    };

    let pressed = key == iced::keyboard::Key::Named(iced::keyboard::key::Named::Backspace);

    (pressed && modifiers.is_empty() && status == iced::event::Status::Ignored)
        .then_some(Message::Studio(studio::Message::DropPicked))
}

pub(crate) const WINDOW_SHOW_FALLBACK: Duration = Duration::from_millis(400);
const LISTS_PATIENCE: Duration = Duration::from_millis(600);

const FRAMES_BEFORE_SHOW: u8 = 2;
const SLOW_PASS: Duration = Duration::from_millis(250);
const LABEL_ROOM: usize = 64;
const INVASION_TAG: &str = "Invasion";
const OUTBREAK_TAG: &str = "Outbreak";
const LISTED_CATS: u8 = 1;
const LISTED_ENEMIES: u8 = 2;
const LISTED_STAGES: u8 = 4;
const LISTED_ALL: u8 = LISTED_CATS | LISTED_ENEMIES | LISTED_STAGES;

struct Clipped(String);

impl Write for Clipped {
    fn write_str(&mut self, part: &str) -> fmt::Result {
        for glyph in part.chars() {
            let named = glyph.is_ascii_alphabetic() || matches!(glyph, '(' | '_');

            if !named || self.0.len() >= LABEL_ROOM {
                return Err(fmt::Error);
            }

            self.0.push(glyph);
        }

        Ok(())
    }
}

fn label(message: &Message) -> String {
    let mut clipped = Clipped(String::new());
    let _ = write!(clipped, "{:?}", message);

    clipped.0
}

const INDEX_PERSIST_COOLDOWN: Duration = Duration::from_secs(10);

const INDEX_QUIET_WINDOW: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug)]
pub enum CheckFailure {
    RateLimited,
    InvalidUrl,
    Install,
    Unknown,
}

#[derive(Clone, Debug)]
pub struct UpdateTarget {
    pub version: String,
    pub tag: String,
}

#[derive(Clone)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpdateFound(UpdateTarget),
    Downloading(String),
    RestartPending(String),
    CheckFailed(CheckFailure),
    UpToDate,
}

#[derive(Clone, Debug)]
pub enum UpdaterMsg {
    UpdateFound(UpdateTarget),
    UpToDate,
    CheckFailed(CheckFailure),
    DownloadStarted(String),
    DownloadFinished(String),
    SilentFail,
}

#[derive(Clone, Debug)]
pub enum UpdaterAction {
    StartDownload(UpdateTarget),
    DismissUpdate,
    NeverUpdate,
    NeverExpired,
    RestartApp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivePopup {
    InitErrors,
    Updater,
    VersionNotice,
    HomeChangelog,
    CatExport,
    CatFilter,
    CatOrb,
    EnemyExport,
    EnemyFilter,
    StageFilter,
    StageAttributes,
    ModsImport,
    ModsExport,
    ModsManage,
    ModsAudit,
    ModsMerge,
    ModsPassword,
    ModsRig,
    ModsNotice,
    SettingsKeys,
    SettingsExceptions,
    SettingsBackups,
    SettingsPem,
    SettingsCloud,
    SettingsSource,
    SettingsProvider,
    SettingsAccount,
    UtilityExport,
    UtilitySettings,
    StudioManage,
    StudioOnion,
    StudioShipout,
    StudioExport,
    SandboxAcknowledge,
    SandboxFault,
    SandboxPurpose,
    SandboxSnag,
    SandboxSnagSaved,
    SandboxFilter,
    SandboxUnit,
    SandboxOrb,
    SandboxVersion,
    SandboxReplayUnit,
    SandboxDiagnostics,
    SandboxLineupExport,
    SandboxReplayExport,
    SandboxJailbreakGlobal,
    SandboxJailbreakCat,
    SandboxJailbreakUnit,
    SandboxJailbreakExport,
    SandboxJailbreakFilter,
    SandboxLineupManage,
    SeedtrackUnit,
    SeedtrackOptions,
    SeedtrackHistory,
    SeedtrackPlan,
    SeedtrackTargets,
    SeedtrackPeek,
    SeedtrackOdds,
}

impl ActivePopup {
    #[cfg(test)]
    const ALL: [Self; 59] = [
        Self::InitErrors,
        Self::Updater,
        Self::VersionNotice,
        Self::HomeChangelog,
        Self::CatExport,
        Self::CatFilter,
        Self::CatOrb,
        Self::EnemyExport,
        Self::EnemyFilter,
        Self::StageFilter,
        Self::StageAttributes,
        Self::ModsImport,
        Self::ModsExport,
        Self::ModsManage,
        Self::ModsAudit,
        Self::ModsMerge,
        Self::ModsPassword,
        Self::ModsRig,
        Self::ModsNotice,
        Self::SettingsKeys,
        Self::SettingsExceptions,
        Self::SettingsBackups,
        Self::SettingsPem,
        Self::SettingsCloud,
        Self::SettingsSource,
        Self::SettingsProvider,
        Self::SettingsAccount,
        Self::UtilityExport,
        Self::UtilitySettings,
        Self::StudioManage,
        Self::StudioOnion,
        Self::StudioShipout,
        Self::StudioExport,
        Self::SandboxAcknowledge,
        Self::SandboxFault,
        Self::SandboxPurpose,
        Self::SandboxSnag,
        Self::SandboxSnagSaved,
        Self::SandboxFilter,
        Self::SandboxUnit,
        Self::SandboxOrb,
        Self::SandboxVersion,
        Self::SandboxReplayUnit,
        Self::SandboxDiagnostics,
        Self::SandboxLineupExport,
        Self::SandboxReplayExport,
        Self::SandboxJailbreakGlobal,
        Self::SandboxJailbreakCat,
        Self::SandboxJailbreakUnit,
        Self::SandboxJailbreakExport,
        Self::SandboxJailbreakFilter,
        Self::SandboxLineupManage,
        Self::SeedtrackUnit,
        Self::SeedtrackOptions,
        Self::SeedtrackHistory,
        Self::SeedtrackPlan,
        Self::SeedtrackTargets,
        Self::SeedtrackPeek,
        Self::SeedtrackOdds,
    ];

    fn kind(self) -> popup::Kind {
        match self {
            Self::InitErrors => popup::Kind::InitErrors,
            Self::Updater => popup::Kind::Updater,
            Self::VersionNotice => popup::Kind::Notice,
            Self::HomeChangelog => popup::Kind::Changelog,
            Self::CatExport => popup::Kind::CatAnimationExport,
            Self::CatFilter => popup::Kind::CatFilter,
            Self::CatOrb => popup::Kind::CatOrb,
            Self::SandboxLineupManage => popup::Kind::LineupManage,
            Self::EnemyExport => popup::Kind::EnemyAnimationExport,
            Self::EnemyFilter => popup::Kind::EnemyFilter,
            Self::StageFilter => popup::Kind::StageFilter,
            Self::StageAttributes => popup::Kind::StageAttributes,
            Self::ModsImport => popup::Kind::ModImport,
            Self::ModsExport => popup::Kind::ModExport,
            Self::ModsManage => popup::Kind::ModManage,
            Self::ModsAudit => popup::Kind::ModAudit,
            Self::ModsMerge => popup::Kind::ModMerge,
            Self::ModsPassword => popup::Kind::ModPassword,
            Self::ModsRig => popup::Kind::ModRig,
            Self::ModsNotice => popup::Kind::ModNotice,
            Self::SettingsKeys => popup::Kind::Keys,
            Self::SettingsExceptions => popup::Kind::Exceptions,
            Self::SettingsBackups => popup::Kind::Backups,
            Self::SettingsPem => popup::Kind::Pem,
            Self::SettingsCloud => popup::Kind::Cloud,
            Self::SettingsSource => popup::Kind::Source,
            Self::SettingsProvider => popup::Kind::Provider,
            Self::SettingsAccount => popup::Kind::Account,
            Self::SeedtrackUnit => popup::Kind::SeedtrackUnit,
            Self::SeedtrackOptions => popup::Kind::SeedtrackOptions,
            Self::SeedtrackHistory => popup::Kind::SeedtrackHistory,
            Self::SeedtrackPlan => popup::Kind::SeedtrackPlan,
            Self::SeedtrackTargets => popup::Kind::SeedtrackTargets,
            Self::SeedtrackPeek => popup::Kind::SeedtrackPeek,
            Self::SeedtrackOdds => popup::Kind::SeedtrackOdds,
            Self::UtilityExport => popup::Kind::UtilityAnimationExport,
            Self::UtilitySettings => popup::Kind::UtilityAnimationSettings,
            Self::StudioManage => popup::Kind::StudioManage,
            Self::StudioOnion => popup::Kind::StudioOnion,
            Self::StudioShipout => popup::Kind::StudioShipout,
            Self::StudioExport => popup::Kind::Animator,
            Self::SandboxAcknowledge => popup::Kind::Acknowledgment,
            Self::SandboxFault => popup::Kind::Fault,
            Self::SandboxPurpose => popup::Kind::Purpose,
            Self::SandboxSnag => popup::Kind::Snag,
            Self::SandboxSnagSaved => popup::Kind::SnagSaved,
            Self::SandboxFilter => popup::Kind::SandboxFilter,
            Self::SandboxUnit => popup::Kind::SandboxUnit,
            Self::SandboxOrb => popup::Kind::SandboxOrb,
            Self::SandboxVersion => popup::Kind::ReplayVersion,
            Self::SandboxReplayUnit => popup::Kind::ReplayUnit,
            Self::SandboxDiagnostics => popup::Kind::Diagnostics,
            Self::SandboxLineupExport => popup::Kind::SandboxAnimationExport,
            Self::SandboxReplayExport => popup::Kind::ReplayAnimationExport,
            Self::SandboxJailbreakGlobal => popup::Kind::SandboxJailbreakGlobal,
            Self::SandboxJailbreakCat => popup::Kind::SandboxJailbreakCat,
            Self::SandboxJailbreakUnit => popup::Kind::SandboxJailbreakUnit,
            Self::SandboxJailbreakExport => popup::Kind::JailbreakAnimationExport,
            Self::SandboxJailbreakFilter => popup::Kind::JailbreakFilter,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    AutoSave,
    StagesAuthored(u64, Vec<Result<editor::Fresh, String>>),
    GraphicsSurveyed(graphics::Report),
    GraphicsListed(Vec<GraphicsBackend>),
    DownloadTick,
    FramePainted,
    ShowWindow,
    ListsPatience,
    Navigate(Page),
    CloseRequested(window::Id),
    CloseWithMode(window::Id, window::Mode),
    ToggleSidebar,
    WindowResized(Size),
    WindowScaled(f32),
    ToggleFullscreen,
    Updater(UpdaterMsg),
    UpdaterAction(UpdaterAction),
    UpdaterPopup(popup::Message),
    UpdaterStatusExpired,
    Notice(popup::Message),
    AcknowledgeNotice,
    NoticeMusic,
    InitErrorPopup(popup::Message),
    AcknowledgeInitError,
    OpenUrl(String),
    VaultHydrated(Arc<Vault>),
    TablesLoaded(Box<(Param, Localizable)>),
    VaultValidated { vault: Option<Arc<Vault>>, key: Option<u64>, mounted: Option<String> },
    IndexPersisted,
    FilesChanged(Change),
    Home(home::Message),
    Cat(cat::Message),
    Enemy(enemy::Message),
    Stage(stage::Message),
    Mod(mods::Message),
    Files(files::Message),
    Import(import::Message),
    Mining(mining::Message),
    Seedtrack(seedtrack::Message),
    Studio(studio::Message),
    Sandbox(sandbox::Message),
    Help(help::Message),
    Utilities(utilities::Message),
    Prototype(prototype::Message),
    Settings(gui_settings::Message),
    Editor(editor::Message),
}

pub struct HaganeApp {
    pub current_page: Page,
    pub sidebar_open: bool,
    pub window_size: Size,
    density: f32,
    window_measured: bool,
    backends_listed: bool,
    active_popups: Vec<ActivePopup>,
    notice_popup: popup::State,
    notice_open: bool,
    notice_items: Vec<markdown::Item>,
    notice_music: notice::Music,
    init_errors: errors::State,
    rebuild_running: bool,
    rebuild_queued: bool,
    index_persisting: bool,
    index_dirty: bool,
    index_persisted_at: Option<Instant>,
    last_change_at: Option<Instant>,
    replay: Vec<PathBuf>,
    validated_key: Option<u64>,
    frames_painted: u8,
    window_shown: bool,
    settled: Arc<AtomicBool>,
    listed: u8,
    pub(crate) boot: Option<Instant>,

    pub home_state: home::State,
    pub cat_state: cat::State,
    pub enemy_state: enemy::EnemyState,
    pub stage_state: stage::State,
    pub mods_state: mods::State,
    pub files_state: files::State,
    pub import_state: import::State,
    pub mining_state: mining::State,
    pub seedtrack_state: seedtrack::State,
    pub studio_state: studio::State,
    pub sandbox_state: sandbox::State,
    pub help_state: help::State,
    pub utilities_state: utilities::State,
    pub prototype_state: prototype::State,
    pub settings_state: gui_settings::State,
    pub(crate) editor: editor::State,

    pub settings: Settings,

    pub vault: Arc<Vault>,
    pub vault_ready: bool,

    pub app_state: AppState,

    pub param: Param,
    pub localizable: Localizable,
    pub treasure: Bonus,
    pub sandbox_treasure: Bonus,
    pub treasure_catalog: Arc<Catalog>,
    pub names: Arc<NameBook>,
    pub last_saved_hash: u64,
    pub last_saved_state_hash: u64,

    pub updater_handle: Option<task::Handle>,
    pub updater_status: UpdateStatus,
    pub updater_status_handle: Option<task::Handle>,
    updater_popup: popup::State,
    updater_popup_open: bool,
    updater_never_confirm: Slot<()>,
    pub download_progress: f32,

    pub app_theme: AppTheme,
}

impl Default for HaganeApp {
    fn default() -> Self {
        Self {
            current_page: Page::Home,
            sidebar_open: false,
            window_size: Size::new(800.0, 600.0),
            density: 1.0,
            window_measured: false,
            backends_listed: false,
            active_popups: Vec::new(),
            notice_popup: popup::State::default(),
            notice_open: false,
            notice_items: notice::parse_content(),
            notice_music: notice::Music::default(),
            init_errors: errors::State::default(),
            rebuild_running: false,
            rebuild_queued: false,
            index_persisting: false,
            index_dirty: false,
            index_persisted_at: None,
            last_change_at: None,
            replay: Vec::new(),
            validated_key: None,
            frames_painted: 0,
            window_shown: false,
            settled: Arc::default(),
            listed: 0,
            boot: None,
            home_state: home::State::default(),
            cat_state: cat::State::default(),
            enemy_state: enemy::EnemyState::default(),
            stage_state: stage::State::default(),
            mods_state: mods::State::new(foundry::domains::mods::ModDataState::default()),
            files_state: files::State::default(),
            import_state: import::State::default(),
            mining_state: mining::State::default(),
            seedtrack_state: seedtrack::State::default(),
            studio_state: studio::State::default(),
            sandbox_state: sandbox::State::default(),
            help_state: help::State::default(),
            utilities_state: utilities::State::default(),
            prototype_state: prototype::State::default(),
            settings_state: gui_settings::State::default(),
            editor: editor::State::default(),
            settings: Settings::default(),
            vault: Arc::new(Vault::new(&Settings::default())),
            vault_ready: false,
            app_state: AppState::default(),
            param: Param::default(),
            localizable: Localizable::default(),
            treasure: Bonus::default(),
            sandbox_treasure: Bonus::default(),
            treasure_catalog: Arc::default(),
            names: Arc::default(),
            last_saved_hash: 0,
            last_saved_state_hash: 0,
            updater_handle: None,
            updater_status: UpdateStatus::Idle,
            updater_status_handle: None,
            updater_popup: popup::State::default(),
            updater_popup_open: false,
            updater_never_confirm: Slot::default(),
            download_progress: 0.0,
            app_theme: AppTheme::default(),
        }
    }
}

impl HaganeApp {
    pub fn theme(&self) -> Theme {
        self.app_theme.to_iced_theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            window::resize_events().map(|(_, size)| Message::WindowResized(size)),
            iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::AutoSave),
            self.cat_state.subscription().map(Message::Cat),
            self.enemy_state.subscription().map(Message::Enemy),
            self.import_state.subscription().map(Message::Import),
            self.utilities_state.subscription(self.current_page == Page::Utilities).map(Message::Utilities),
            Subscription::run(watcher::changes).map(Message::FilesChanged),
            window::close_requests().map(Message::CloseRequested),
            iced::event::listen_with(fullscreen_key),
            iced::event::listen_with(window_rescaled),
        ];

        if self.updater_popup_open && matches!(self.updater_status, UpdateStatus::Downloading(_)) {
            subs.push(iced::time::every(std::time::Duration::from_millis(16)).map(|_| Message::DownloadTick));
        }

        if self.current_page == Page::Settings {
            subs.push(self.settings_state.subscription().map(Message::Settings));
        }

        if self.current_page == Page::Sandbox {
            subs.push(self.sandbox_state.subscription().map(Message::Sandbox));
        }

        if self.current_page == Page::Seedtrack {
            subs.push(self.seedtrack_state.subscription().map(Message::Seedtrack));
        }

        if self.current_page == Page::Files {
            subs.push(self.files_state.subscription().map(Message::Files));
        }

        if self.current_page == Page::Prototype {
            subs.push(iced::time::every(self.prototype_state.pace()).map(|_| Message::Prototype(prototype::Message::Tick)));
            subs.push(iced::keyboard::listen().filter_map(rewind_key));
        }

        if self.current_page == Page::Studio {
            if let Some(pace) = self.studio_state.pace() {
                subs.push(iced::time::every(pace).map(|_| Message::Studio(studio::Message::Tick)));
            }

            subs.push(iced::keyboard::listen().filter_map(undo_key));
            subs.push(iced::event::listen_with(drop_key));
        }

        if !self.window_shown {
            subs.push(window::frames().map(|_| Message::FramePainted));
        }

        if self.editor.stepping() {
            subs.push(iced::time::every(animation::PLAYING_TICK).map(|_| Message::Editor(editor::Message::PortraitTick)));
        }

        subs.push(self.editor.subscription().map(Message::Editor));

        if self.sandbox_state.transitioning() {
            subs.push(
                iced::time::every(host::STEP_TIME)
                    .map(|_| Message::Sandbox(sandbox::Message::Tick)),
            );
        }

        Subscription::batch(subs)
    }

    fn reveal_when_ready(&mut self) -> Task<Message> {
        if self.window_shown || self.frames_painted < FRAMES_BEFORE_SHOW || self.listed != LISTED_ALL {
            return Task::none();
        }

        self.show_window()
    }

    fn show_window(&mut self) -> Task<Message> {
        self.window_shown = true;

        if let Some(boot) = self.boot {
            info!(ms = boot.elapsed().as_millis(), "Window revealed");
        }

        self.apply_window_mode()
    }

    fn apply_window_mode(&self) -> Task<Message> {
        let mode = if self.settings.window.fullscreen { window::Mode::Fullscreen } else { window::Mode::Windowed };

        window::latest().and_then(move |id| window::set_mode(id, mode))
    }

    fn set_fullscreen(&mut self, enabled: bool) -> Task<Message> {
        self.settings.window.fullscreen = enabled;

        self.apply_window_mode()
    }

    fn navigate(&mut self, page: Page) -> Task<Message> {
        let flush_task = self.editor.flush_drafts(&self.vault.vfs).map(Message::Editor);

        if self.current_page == Page::Files && page != Page::Files {
            self.files_state.leave(&self.vault.vfs);
        }

        if self.current_page == Page::Studio && page != Page::Studio {
            self.studio_state.flush_now();
        }

        self.current_page = page;

        let task = match page {
            Page::Home => {
                self.sync_home_status();
                Task::none()
            }
            Page::Files => {
                let task = self.files_state.sync(&self.vault.vfs, &self.settings.files, false);
                self.files_state.sync_state(&mut self.app_state.files);

                task.map(Message::Files)
            }
            Page::Cats => {
                let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() };
                let sheets_task = self.cat_state.update(cat::Message::SheetsCheck, &mut self.settings, &mut self.app_state, global_ctx).map(Message::Cat);
                let scroll_task = operation::scroll_to(
                    cat::State::list_scrollable_id(),
                    scrollable::AbsoluteOffset { x: 0.0, y: self.cat_state.list_scroll_offset() },
                );
                Task::batch([sheets_task, scroll_task, self.cat_state.filter_scroll_task(), self.cat_state.export_scroll_task()])
            }
            Page::Enemies => {
                let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() };
                let sheets_task = self.enemy_state.update(enemy::Message::SheetsCheck, &mut self.settings, &mut self.app_state, global_ctx).map(Message::Enemy);
                let scroll_task = operation::scroll_to(
                    enemy::EnemyState::list_scrollable_id(),
                    scrollable::AbsoluteOffset { x: 0.0, y: self.enemy_state.list_scroll_offset() },
                );
                Task::batch([sheets_task, scroll_task, self.enemy_state.filter_scroll_task(), self.enemy_state.export_scroll_task()])
            }
            Page::Stages => {
                self.stage_state.enter();
                Task::none()
            }
            Page::Utilities => self.utilities_state.export_scroll_task(),
            Page::Prototype => self.prototype_state.enter(&self.vault).map(Message::Prototype),
            Page::Studio => self.studio_state.export_scroll_task(),
            Page::Sandbox => {
                let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.sandbox_treasure, names: &self.names, bodies: self.bodies() };

                self.stage_state.enter();
                self.sandbox_state.set_invadable(&self.stage_state.data.registry);

                let entered = self.sandbox_state.enter(&self.app_state, &self.settings, global_ctx).map(Message::Sandbox);

                self.sync_sandbox_popups();

                entered
            }
            Page::Mining => {
                let scope = mining::Scope {
                    cats: &self.cat_state.data.cats,
                    foes: &self.enemy_state.data.enemies,
                    registry: &self.stage_state.data.registry,
                    global: GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() },
                    settings: &self.settings,
                };

                self.mining_state.enter(scope, self.window_size).map(Message::Mining)
            }
            Page::Seedtrack => self
                .seedtrack_state
                .enter(seedtrack::Sources {
                    cats: &self.cat_state.data.cats,
                    vfs: &self.vault.vfs,
                    priority: &self.settings.general.language_priority,
                    order: self.settings.seedtrack.unit_order,
                })
                .map(Message::Seedtrack),
            Page::Import => self.import_state.enter().map(Message::Import),
            Page::Help => operation::scroll_to(
                help::State::content_scrollable_id(),
                scrollable::AbsoluteOffset { x: 0.0, y: self.help_state.scroll_offset() },
            ),
            Page::Settings if !self.backends_listed => {
                self.backends_listed = true;

                Task::perform(smol::unblock(graphics::available), Message::GraphicsListed)
            }
            _ => Task::none(),
        };

        self.sync_editor(false);

        Task::batch([task, flush_task, self.editor.restore_scroll(self)])
    }

    pub(crate) fn sync_home_status(&mut self) {
        if !self.vault_ready || self.rebuild_running {
            return;
        }

        self.home_state.set_game_empty(self.vault.vfs.count(architecture::GAME) == 0);
    }

    fn apply_changes(&mut self, paths: Vec<PathBuf>, relist: bool) -> Task<Message> {
        self.sandbox_state.forget_assets();

        if !self.vault_ready {
            return Task::none();
        }

        let paths: Vec<PathBuf> =
            paths.into_iter().filter(|path| watcher::mount_of(path).is_some()).collect();

        if paths.is_empty() {
            return Task::none();
        }

        let started = Instant::now();

        if self.rebuild_running {
            self.replay.extend(paths.iter().cloned());
        }

        let mut units = HashSet::new();
        let mut cat_data = HashSet::new();
        let mut enemies = HashSet::new();
        let mut items = HashSet::new();
        let mut stage_coarse = false;
        let mut remounted_mods = HashSet::new();
        let mut restyled_mods = HashSet::new();
        let mut pruned = false;
        let mut evicted = Evicted::default();
        let mut tables: Vec<&str> = Vec::new();
        let mut edited: Vec<&str> = Vec::new();
        let mut renamed = false;
        let stages_before = self.vault.vds.stages.clone();

        for path in &paths {
            let Some(mount) = watcher::mount_of(path) else { continue; };
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue; };

            edited.push(name);
            renamed |= mount == architecture::GAME || self.vault.vfs.rooted(architecture::GAME, name).is_none();

            let hit = if mount != architecture::GAME || path.is_file() { self.vault.evict(name) } else { Evicted::default() };

            if hit.scanned() {
                tables.push(name);
            }

            evicted |= hit;

            if mount != architecture::GAME {

                if name.eq_ignore_ascii_case(foundry_mods::ICON) {
                    restyled_mods.insert(mount.clone());
                }

                let patched = if path.is_file() {
                    self.vault
                        .vfs
                        .create((mount.as_str(), path.as_path()))
                        .inspect_err(|err| warn!(path = %path.display(), "Failed to re-index a changed mod file: {}", err))
                        .is_ok()
                } else if self.vault.vfs.tracked(mount.as_str(), path.as_path()) {
                    self.vault.vfs.destroy((mount.as_str(), path.as_path()));

                    true
                } else {
                    false
                };

                if !patched {
                    remounted_mods.insert(mount);
                }
            } else if path.is_file() {
                if let Err(err) = self.vault.vfs.create((mount.as_str(), path.as_path())) {
                    warn!(path = %path.display(), "Failed to index a changed file: {}", err);
                }
            } else if !path.exists() {
                let dropped = self.vault.vfs.prune(mount.as_str(), path.as_path());

                trace!(path = %path.display(), files = dropped.len(), "Dropped deleted paths from the index");
                self.vault.purge(&dropped);

                let pruned_tables = self.vault.vds.evict(name);

                if pruned_tables.scanned() {
                    tables.push(name);
                }

                evicted |= pruned_tables;

                pruned |= !dropped.is_empty();
            }

            let is_image = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png"));

            if let Some(id) = cat_files::stats_id(name).or_else(|| cat_files::explanation_id(name)) {
                cat_data.insert(id);
            }

            match watcher::asset(name) {
                Some(Asset::Unit(id)) => { units.insert(id); }
                Some(Asset::Enemy(id)) => { enemies.insert(id); }
                Some(Asset::Item(id)) => { items.insert(id); }
                None if is_image => stage_coarse = true,
                None => {}
            }

        }

        let wiped = !architecture::game_present() && self.vault.vfs.count(architecture::GAME) > 0;

        if wiped {
            let dropped = self.vault.vfs.prune(architecture::GAME, Path::new(architecture::GAME));
            warn!(files = dropped.len(), "The game folder is gone; dropped every indexed file");
            self.vault.purge(&dropped);
            pruned = true;
        }

        if pruned {
            self.sync_home_status();
        }

        self.report_conflicts();

        if !remounted_mods.is_empty() {
            self.mods_state.resync(&self.vault, &remounted_mods);
        }

        if !restyled_mods.is_empty() {
            self.mods_state.invalidate_assets(&restyled_mods);
        }

        let files_task = if self.current_page == Page::Files {
            let task = self.files_state.apply_changes(&self.vault.vfs, &paths, &self.settings.files);
            self.files_state.sync_state(&mut self.app_state.files);

            task.map(Message::Files)
        } else {
            Task::none()
        };

        if wiped {
            return self.rebuild_content();
        }

        let indexed = started.elapsed();
        let cat_config = self.settings.scanner_config(None);
        let touched_cats = evicted.cats.then(|| cat_scanner::touched(&self.cat_state.data.cats, &self.vault, &tables));

        if let Some(touched) = &touched_cats {
            cat_data.extend(&touched.rows);
        }

        let enemy_data = if evicted.enemies {
            enemy_scanner::touched(&self.enemy_state.data.enemies, &self.vault, &tables)
        } else {
            HashSet::new()
        };

        let stage_rescan = if evicted.stages {
            self.refresh_stages(&stages_before, &tables, relist)
        } else {
            Task::none()
        };

        let changed = cat::CatChanges { images: &units, data: &cat_data, items: &items };

        self.cat_state.invalidate_assets(&changed, &self.vault, &cat_config);
        self.enemy_state.invalidate_assets(&enemies, &enemy_data, &self.vault, self.settings.show_invalid_enemies());

        let reshared = touched_cats.is_some_and(|touched| touched.shared);

        if reshared {
            self.cat_state.reshare(&self.vault);
        }

        let rescanned = started.elapsed();

        self.cat_state.reload_selected(&self.vault, &cat_config);
        self.enemy_state.reload_selected(&self.vault, self.settings.show_invalid_enemies());
        self.stage_state.reload_selected(&self.vault, self.settings.stages.show_invalid_stages);

        let reselected = started.elapsed();

        if !enemy_data.is_empty() {
            self.stage_state.sync_enemies(&self.enemy_state.data.enemies, &self.vault);
        }
        self.refresh_treasure();
        self.stage_state.refresh_summary(GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() });

        self.stage_state.invalidate_assets(&items, &enemies, stage_coarse, &self.vault);
        self.editor.forget_enemies(enemies.union(&enemy_data));

        let shift = editor::Shift {
            cats: evicted.cats || !cat_data.is_empty() || !units.is_empty() || !items.is_empty(),
            enemies: evicted.enemies || !enemies.is_empty() || !enemy_data.is_empty(),
            stages: evicted.stages || !enemies.is_empty() || !enemy_data.is_empty() || !items.is_empty(),
            other: evicted.other || !items.is_empty(),
        };

        let refreshed = started.elapsed();
        let finder_task = match renamed || pruned || !remounted_mods.is_empty() || editor::retouch(self, &edited, shift) {
            true => self.outdate_finder(),
            false => {
                self.mark_finder();

                Task::none()
            }
        };

        self.index_dirty = true;
        self.last_change_at = Some(Instant::now());

        let found = started.elapsed();
        let relisted = !units.is_empty() || !cat_data.is_empty() || reshared;
        let sandbox_task = match (relisted, evicted.cats) {
            (true, _) => self.adopt_sandbox_cats(),
            (false, true) => self.retable_sandbox(),
            (false, false) => Task::none(),
        };
        let total = started.elapsed();

        debug!(
            files = paths.len(),
            indexed_ms = indexed.as_millis(),
            rescanned_ms = (rescanned - indexed).as_millis(),
            reselected_ms = (reselected - rescanned).as_millis(),
            refreshed_ms = (refreshed - reselected).as_millis(),
            finder_ms = (found - refreshed).as_millis(),
            sandbox_ms = (total - found).as_millis(),
            total_ms = total.as_millis(),
            relisted,
            "File changes applied"
        );

        self.share_peaks();

        Task::batch([files_task, stage_rescan, finder_task, sandbox_task])
    }

    fn bodies(&self) -> Bodies {
        Bodies::over(self.cat_state.data.cats.iter().flat_map(|cat| cat.stats.iter().flatten()), self.enemy_state.data.enemies.iter().map(|enemy| &enemy.stats))
    }

    fn share_peaks(&mut self) {
        if let Some(peaks) = self.stage_state.fresh_peaks() {
            self.enemy_state.adopt_peaks(peaks);
        }
    }

    fn refresh_stages(&mut self, before: &StageStore, tables: &[&str], relist: bool) -> Task<Message> {
        match stage_scanner::touched(&self.stage_state.data.registry, before, &self.vault, tables) {
            Touch::Maps(maps) => {
                debug!(maps = maps.len(), "Reloading the maps a stage table change reached");
                self.stage_state.reload_maps(&maps, &self.vault, self.settings.stages.show_invalid_stages);

                Task::none()
            }
            Touch::Everything if relist => {
                info!("A stage table changed with no baseline to diff against, rescanning stages");

                self.stage_state.rescan(&self.settings, &self.vault, self.mods_state.active_mod()).map(Message::Stage)
            }
            Touch::Everything => Task::none(),
        }
    }

    fn replay_changes(&mut self) -> Task<Message> {
        let pending = std::mem::take(&mut self.replay);

        if pending.is_empty() {
            return Task::none();
        }

        info!(paths = pending.len(), "Replaying changes that landed while the index was rebuilding");

        self.apply_changes(pending, false)
    }

    fn quiet(&self) -> bool {
        self.last_change_at.is_none_or(|at| at.elapsed() >= INDEX_QUIET_WINDOW)
    }

    fn finish_validation(&mut self, vault: Option<Arc<Vault>>, key: Option<u64>, mounted: Option<String>) -> Task<Message> {
        self.rebuild_running = false;
        let queued = std::mem::take(&mut self.rebuild_queued);

        if mounted != self.mods_state.intended_mod() {
            warn!(?mounted, "The active mod changed while indexing, discarding the stale index");
            return self.rebuild_content();
        }

        if let Some(rebuilt) = vault {
            info!("Swapping in the rebuilt file index");
            self.cat_state.clear_caches();
            self.enemy_state.clear_caches();
            self.stage_state.clear_caches();
            self.mining_state.clear_caches();
            self.vault.vds.clear();

            let adopted = self.adopt_vault(rebuilt, false);
            let replayed = self.replay_changes();
            let refreshed = Task::batch([
                self.utilities_state.invalidate(&self.vault).map(Message::Utilities),
                self.prototype_state.invalidate(&self.vault).map(Message::Prototype),
            ]);

            if !queued {
                return Task::batch([adopted, replayed, refreshed]);
            }

            info!("More changes landed mid-validation, indexing again");
            return Task::batch([adopted, replayed, refreshed, self.rebuild_content()]);
        }

        self.replay.clear();

        if queued {
            info!("More changes landed mid-validation, indexing again");
            return self.rebuild_content();
        }

        self.report_conflicts();

        let Some(key) = key else {
            self.clear_indexing();
            return Task::none();
        };

        self.validated_key = Some(key);
        self.reconcile_caches()
    }

    fn restock_seedtrack(&mut self) -> Task<Message> {
        if self.current_page != Page::Seedtrack {
            return Task::none();
        }

        self.seedtrack_state
            .enter(seedtrack::Sources {
                cats: &self.cat_state.data.cats,
                vfs: &self.vault.vfs,
                priority: &self.settings.general.language_priority,
                order: self.settings.seedtrack.unit_order,
            })
            .map(Message::Seedtrack)
    }

    fn restock_mining(&mut self) -> Task<Message> {
        let window = self.window_size;
        let scope = mining::Scope {
            cats: &self.cat_state.data.cats,
            foes: &self.enemy_state.data.enemies,
            registry: &self.stage_state.data.registry,
            global: GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() },
            settings: &self.settings,
        };

        if self.current_page != Page::Mining {
            self.mining_state.restock(scope);

            return Task::none();
        }

        self.mining_state.refresh(scope, window).map(Message::Mining)
    }

    pub(crate) fn reconcile_caches(&mut self) -> Task<Message> {
        let Some(key) = self.validated_key else {
            return Task::none();
        };

        let cached = [self.cat_state.cached_key(), self.enemy_state.cached_key(), self.stage_state.cached_key()];

        if cached.iter().any(Option::is_none) {
            return Task::none();
        }

        self.validated_key = None;

        if cached.iter().all(|entry| *entry == Some(key)) {
            self.clear_indexing();
            return Task::none();
        }

        info!(key, "Scanner caches drifted from the current settings, rescanning");
        self.vault.vds.clear();
        self.rescan_units()
    }

    fn reveal_pick(&mut self, pick: &editor::Pick) -> Task<Message> {
        let Some(mount) = editor::place_loose(self, pick) else {
            warn!(?pick, "The mod editor could not bring this file into the mod");

            return self.editor.choice_failed().map(Message::Editor);
        };

        let jump = self.files_state.reveal_in(&self.vault.vfs, &mount, pick.file()).map(Message::Files);

        self.files_state.sync_state(&mut self.app_state.files);

        Task::batch([jump, self.navigate(Page::Files)])
    }

    fn open_pick(&mut self, pick: editor::Pick) -> Task<Message> {
        if pick.loose() {
            return self.reveal_pick(&pick);
        }

        let Some(planned) = editor::chosen(self, &pick) else {
            warn!(?pick, "The mod editor found nothing to open for this entry");

            return self.editor.choice_failed().map(Message::Editor);
        };

        if self.editor.begin_pick(pick, planned, &self.vault.vfs) {
            return Task::none();
        }

        self.editor.choice_failed().map(Message::Editor)
    }

    fn reset_pick(&mut self, pick: editor::Pick) -> Task<Message> {
        self.editor.flush_mod(&self.vault.vfs);

        if pick.loose() {
            if !editor::drop_loose(self, &pick) {
                warn!(?pick, "The mod editor could not sync this file with game");

                return self.editor.reset_failed().map(Message::Editor);
            }

            self.editor.unmark();
            self.sync_editor(false);

            return Task::none();
        }

        let Some(planned) = editor::chosen(self, &pick) else {
            warn!(?pick, "The mod editor found nothing to sync for this entry");

            return self.editor.reset_failed().map(Message::Editor);
        };

        if !self.editor.reset_pick(planned, &self.vault.vfs) {
            warn!(?pick, "The mod editor could not sync this entry with game");

            return self.editor.reset_failed().map(Message::Editor);
        }

        self.editor.unmark();
        self.sync_editor(false);

        Task::none()
    }

    fn outdate_finder(&mut self) -> Task<Message> {
        if self.editor.editing() {
            return self.editor.outdate().map(Message::Editor);
        }

        self.refresh_finder();

        Task::none()
    }

    fn refresh_finder(&mut self) {
        if !self.editor.finding() {
            return;
        }

        let started = Instant::now();
        let catalog = editor::catalog(self);

        self.editor.refind(catalog);
        self.mark_finder();

        debug!(ms = started.elapsed().as_millis(), "Edit Mod list rebuilt");
    }

    fn bar(&mut self) -> Option<&'static str> {
        self.mods_state.rekey();

        let reason = self.mods_state.barred();

        self.settings_state.bar(reason.is_some());
        self.editor.bar(reason.is_some());
        self.files_state.bar(reason.is_some());
        self.sync_popup(ActivePopup::ModsNotice, self.mods_state.notice_open());

        if reason.is_some() {
            self.settings.files.unlock_game_mount = false;
        }

        reason
    }

    fn refuse(&mut self) {
        self.mods_state.notify();
        self.sync_popup(ActivePopup::ModsNotice, self.mods_state.notice_open());
    }

    fn studio_mod(&self) -> Option<String> {
        self.mods_state.active_mod().filter(|_| self.mods_state.barred().is_none())
    }

    fn mark_finder(&mut self) {
        let Some(target) = self.mods_state.editable_mod() else {
            return;
        };

        let wanted = self.editor.unmarked();

        if wanted.is_empty() {
            return;
        }

        let marks = editor::marks(self, &wanted, &target);

        self.editor.marked(marks);
    }

    fn sync_editor(&mut self, force: bool) {
        let force = force || self.init_errors.watcher_failed();

        let Some(update) = editor::refresh(self, &self.editor, force) else {
            return;
        };

        self.editor.apply(update, &self.vault.vfs);
    }

    fn clear_indexing(&mut self) {
        self.cat_state.clear_indexing();
        self.enemy_state.clear_indexing();
        self.stage_state.clear_indexing();
    }

    pub(crate) fn rebuild_content(&mut self) -> Task<Message> {
        self.sandbox_state.forget_assets();

        if self.rebuild_running || !self.vault_ready || self.mods_state.mounting() {
            self.rebuild_queued = true;
            return Task::none();
        }

        info!("Rebuilding the file index and rescanning every module");
        self.rebuild_queued = false;

        self.spawn_vault_build(false)
    }

    fn persist_index(&mut self) -> Task<Message> {
        if self.index_persisting || self.rebuild_running || self.rebuild_queued {
            return Task::none();
        }

        if !architecture::game_present() {
            return Task::none();
        }

        if self.index_persisted_at.is_some_and(|at| at.elapsed() < INDEX_PERSIST_COOLDOWN) {
            self.index_dirty = true;
            return Task::none();
        }

        self.index_dirty = false;
        self.index_persisted_at = Some(Instant::now());
        self.index_persisting = true;
        let vault = Arc::clone(&self.vault);
        let active_mod = self.mods_state.active_mod();

        Task::perform(
            smol::unblock(move || {
                let hash = vault.hash(active_mod.as_deref());
                vault.vfs.persist(hash);
                trace!(hash, "Re-persisted the file index after a live change");
            }),
            |()| Message::IndexPersisted,
        )
    }

    fn persist_content(&self) {
        let vault = Arc::clone(&self.vault);
        let config = self.settings.scanner_config(self.mods_state.active_mod());

        thread::spawn(move || {
            ContentStore::capture(&vault.vds).save(vault.key(&config));
        });
    }

    pub(super) fn load_tables(&self) -> Task<Message> {
        let vault = Arc::clone(&self.vault);
        let (tx, rx) = mpsc::unbounded();

        thread::spawn(move || {
            let tables = (param(&vault.vfs).unwrap_or_default(), localizable(&vault.vfs));
            let _ = tx.unbounded_send(Message::TablesLoaded(Box::new(tables)));
        });

        Task::stream(rx)
    }

    fn names_dynamic(&self) -> bool {
        if !self.vault.vds.names.english(&self.vault.vfs) {
            return true;
        }

        self.mods_state.active_mod().is_some() && !self.settings.mods.force_name_fallbacks
    }

    fn refresh_treasure(&mut self) {
        let dynamic = self.names_dynamic();

        self.names = Arc::new(if dynamic {
            self.vault.vds.names.book(&self.vault.vfs, &self.localizable)
        } else {
            self.vault.vds.names.plain(&self.vault.vfs)
        });
        self.sandbox_state.set_names_dynamic(dynamic);
        self.treasure_catalog = self.vault.vds.treasures.catalog(&self.vault.vfs);
        self.treasure = Bonus::resolve(&self.treasure_catalog, &self.settings.general.treasures);
        self.cat_state.set_treasure(self.treasure);
        self.enemy_state.set_treasure(self.treasure);
        self.stage_state.set_treasure(self.treasure, &self.vault);
        self.refresh_sandbox_treasure();
    }

    fn refresh_sandbox_treasure(&mut self) {
        self.sandbox_treasure = Bonus::resolve(&self.treasure_catalog, &self.app_state.sandbox.config.treasure);
        self.sandbox_state.set_treasure(self.sandbox_treasure, &self.treasure_catalog, &self.app_state.sandbox.config);
    }

    fn relocalize(&mut self) -> Task<Message> {
        info!(priority = ?self.settings.general.language_priority, "Language priority settled, dropping every resolved file");
        self.vault.priority(&self.settings.general.language_priority);
        self.refresh_treasure();
        self.editor.relocalize();

        let sheets = Task::batch([
            self.cat_state.relocalize(&self.vault.vfs).map(Message::Cat),
            self.enemy_state.relocalize(&self.vault.vfs).map(Message::Enemy),
            self.mining_state.relocalize(&self.vault.vfs, self.window_size).map(Message::Mining),
        ]);

        Task::batch([sheets, self.rescan_units()])
    }

    fn scanner_fingerprint(&self) -> u64 {
        let mut config = self.settings.scanner_config(self.mods_state.active_mod());
        let mut hasher = FxHasher::default();

        config.language_priority.clear();
        config.hash(&mut hasher);

        hasher.finish()
    }

    fn rescan_units(&mut self) -> Task<Message> {
        let active_mod = self.mods_state.active_mod();

        Task::batch([
            self.load_tables(),
            self.cat_state.rescan(&self.settings, &self.vault, active_mod.clone()).map(Message::Cat),
            self.enemy_state.rescan(&self.settings, &self.vault, active_mod.clone()).map(Message::Enemy),
            self.stage_state.rescan(&self.settings, &self.vault, active_mod).map(Message::Stage),
        ])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let label = label(&message);
        let listed = match &message {
            Message::Cat(cat::Message::Loaded(..)) => LISTED_CATS,
            Message::Enemy(enemy::Message::Loaded(..)) => LISTED_ENEMIES,
            Message::Stage(stage::Message::Loaded(..)) => LISTED_STAGES,
            _ => 0,
        };

        let started = Instant::now();
        let task = self.handle(message);
        let spent = started.elapsed();

        if spent >= SLOW_PASS {
            warn!(ms = spent.as_millis(), "Slow update: {}", label);
        }

        self.listed |= listed;

        if self.listed == LISTED_ALL {
            self.settled.store(true, Ordering::Relaxed);
        }

        let task = Task::batch([task, self.reveal_when_ready()]);

        let Some(ticket) = self.mining_state.take_wanted() else {
            return task;
        };

        let vetting = mining::vet(
            ticket,
            Arc::clone(&self.vault),
            self.cat_state.data.cats.clone(),
            self.enemy_state.data.enemies.clone(),
            &self.settings,
        );

        Task::batch([task, vetting.map(Message::Mining)])
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowResized(size) => {
                self.window_size = size;
                self.window_measured = true;

                self.sandbox_state.resize(size.width, size.height);

                if !self.settings.window.fullscreen {
                    self.settings.window.width = size.width;
                    self.settings.window.height = size.height;
                }

                window::latest().and_then(window::scale_factor).map(Message::WindowScaled)
            }
            Message::WindowScaled(scale) => {
                self.density = scale;
                self.sandbox_state.set_density(scale);

                Task::none()
            }
            Message::ToggleFullscreen => self.set_fullscreen(!self.settings.window.fullscreen),
            Message::StagesAuthored(epoch, made) => self.seat_stages(epoch, made),
            Message::AutoSave => {
                self.check_auto_save();
                self.check_auto_save_state();

                if !self.index_dirty || !self.quiet() {
                    return Task::none();
                }

                self.persist_index()
            }
            Message::FramePainted => {
                if self.window_shown {
                    return Task::none();
                }

                self.frames_painted = self.frames_painted.saturating_add(1);

                if self.frames_painted != 1 {
                    return self.reveal_when_ready();
                }

                if let Some(boot) = self.boot {
                    info!(ms = boot.elapsed().as_millis(), "First frame painted");
                }

                let patience = Task::future(Timer::after(LISTS_PATIENCE)).map(|_| Message::ListsPatience);

                Task::batch([patience, self.reveal_when_ready()])
            }
            Message::ShowWindow => {
                if self.window_shown || self.frames_painted > 0 {
                    return Task::none();
                }

                warn!("First frame never reported; revealing the window on the startup fallback");
                self.show_window()
            }
            Message::GraphicsSurveyed(report) => {
                self.settings.general.graphics_auto = report.auto;
                self.app_state.sandbox.settle_display(report.cpu);
                self.settings_state.set_graphics(report);

                Task::none()
            }
            Message::GraphicsListed(available) => {
                self.settings_state.set_backends(available);

                Task::none()
            }
            Message::ListsPatience => {
                if self.window_shown {
                    return Task::none();
                }

                info!(listed = self.listed, "Lists still loading after the first frame; revealing the window without them");
                self.show_window()
            }
            Message::DownloadTick => {
                self.download_progress += 0.01;
                if self.download_progress > 1.0 {
                    self.download_progress = 0.0;
                }
                Task::none()
            }
            Message::Updater(msg) => {
                let mut task = Task::none();
                match msg {
                    UpdaterMsg::UpdateFound(target) => {
                        self.updater_status = UpdateStatus::UpdateFound(target);
                        self.set_updater_popup(true);
                    }
                    UpdaterMsg::UpToDate => {
                        self.updater_status = UpdateStatus::UpToDate;
                        task = self.schedule_updater_status_expiry();
                    }
                    UpdaterMsg::CheckFailed(reason) => {
                        self.updater_status = UpdateStatus::CheckFailed(reason);
                        task = self.schedule_updater_status_expiry();
                    }
                    UpdaterMsg::DownloadStarted(version) => {
                        self.updater_status = UpdateStatus::Downloading(version);
                        self.download_progress = 0.0;
                        self.set_updater_popup(true);
                    }
                    UpdaterMsg::DownloadFinished(version) => {
                        self.updater_status = UpdateStatus::RestartPending(version);
                        self.set_updater_popup(true);
                    }
                    UpdaterMsg::SilentFail => {
                        self.updater_status = UpdateStatus::Idle;
                        self.set_updater_popup(false);
                    }
                }
                task
            }
            Message::UpdaterPopup(msg) => {
                if updater::update_popup(&mut self.updater_popup, msg) {
                    self.dismiss_updater_popup();
                }
                Task::none()
            }
            Message::UpdaterStatusExpired => {
                if matches!(self.updater_status, UpdateStatus::UpToDate | UpdateStatus::CheckFailed(_)) {
                    self.updater_status = UpdateStatus::Idle;
                }
                self.updater_status_handle = None;
                Task::none()
            }
            Message::CloseRequested(id) => {
                self.editor.flush_now(&self.vault.vfs);
                self.studio_state.flush_now();
                self.mods_state.flush_metadata();
                self.files_state.leave(&self.vault.vfs);
                architecture::work_purge();
                updater::cleanup_replace_artifacts();

                window::mode(id).map(move |mode| Message::CloseWithMode(id, mode))
            }
            Message::CloseWithMode(id, mode) => {
                self.settings.window.fullscreen = mode == window::Mode::Fullscreen;
                self.check_auto_save();
                self.check_auto_save_state();

                window::close(id)
            }
            Message::Navigate(page) => self.navigate(page),
            Message::ToggleSidebar => {
                self.sidebar_open = !self.sidebar_open;
                Task::none()
            }
            Message::UpdaterAction(action) => {
                match action {
                    UpdaterAction::StartDownload(target) => self.download_and_install(target),
                    UpdaterAction::DismissUpdate => {
                        self.updater_never_confirm.expire();
                        self.dismiss_updater_popup();
                        Task::none()
                    }
                    UpdaterAction::NeverExpired => {
                        self.updater_never_confirm.expire();
                        Task::none()
                    }
                    UpdaterAction::NeverUpdate => {
                        if !self.updater_never_confirm.take(&()) {
                            return self
                                .updater_never_confirm
                                .set((), Message::UpdaterAction(UpdaterAction::NeverExpired));
                        }

                        info!("User selected Never update, changing mode to Ignore");
                        self.settings.general.update_mode = UpdateMode::Ignore;
                        self.updater_status = UpdateStatus::Idle;
                        self.set_updater_popup(false);
                        Task::none()
                    }
                    UpdaterAction::RestartApp => {
                        updater::restart_app();
                        Task::none()
                    }
                }
            }
            Message::OpenUrl(url) => {
                if let Err(e) = open::that(&url) {
                    warn!("Failed to open URL {}: {}", url, e);
                }
                Task::none()
            }
            Message::Notice(msg) => {
                if notice::update(&mut self.notice_popup, msg) {
                    self.notice_open = false;
                    self.notice_music.stop();
                }
                self.sync_popup(ActivePopup::VersionNotice, self.notice_open);
                Task::none()
            }
            Message::AcknowledgeNotice => {
                let hash = notice::hash();
                if !self.app_state.notice.acknowledged.contains(&hash) {
                    info!("Notice {} acknowledged", hash);
                    self.app_state.notice.acknowledged.push(hash);
                }
                self.notice_open = false;
                self.notice_music.stop();
                self.sync_popup(ActivePopup::VersionNotice, false);
                Task::none()
            }
            Message::NoticeMusic => {
                self.notice_music.toggle(&self.vault.vfs);
                Task::none()
            }
            Message::InitErrorPopup(msg) => {
                self.init_errors.update(msg);
                self.sync_popup(ActivePopup::InitErrors, self.init_errors.is_open());
                Task::none()
            }
            Message::AcknowledgeInitError => {
                self.init_errors.acknowledge();
                self.sync_popup(ActivePopup::InitErrors, self.init_errors.is_open());
                Task::none()
            }
            Message::VaultHydrated(vault) => {
                let started = Instant::now();
                let task = self.adopt_vault(vault, true);

                info!(
                    ms = started.elapsed().as_millis(),
                    since_boot_ms = self.boot.map_or(0, |boot| boot.elapsed().as_millis()),
                    "Cached file index adopted"
                );

                task
            }
            Message::TablesLoaded(tables) => {
                let (param, localizable) = *tables;
                info!("Core tables loaded");
                self.param = param;
                self.localizable = localizable;
                self.refresh_treasure();
                self.stage_state.refresh_summary(GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() });
                Task::none()
            }
            Message::VaultValidated { vault, key, mounted } => self.finish_validation(vault, key, mounted),
            Message::FilesChanged(Change::Unavailable(lapse)) => {
                warn!(?lapse, "File watcher could not be initialized; reporting it as an initialization error");
                self.init_errors.report_watcher_failure(lapse, self.settings.general.ignore_watcher_failure);
                self.sandbox_state.unwatch();
                self.sync_popup(ActivePopup::InitErrors, self.init_errors.is_open());
                Task::none()
            }
            Message::FilesChanged(Change::Bulk) => {
                info!("File watcher reported a bulk change, re-indexing everything");

                let relisted = self.sandbox_state.relist_replays(&self.settings, &self.localizable).map(Message::Sandbox);

                Task::batch([self.rebuild_content(), relisted])
            }
            Message::FilesChanged(Change::Batch(paths)) => {
                let replays = paths.iter().any(|path| sandbox::State::is_replay(path));
                let utilities = Task::batch([
                    self.utilities_state.files_changed(&paths, &self.vault).map(Message::Utilities),
                    self.prototype_state.files_changed(&paths, &self.vault).map(Message::Prototype),
                ]);
                let task = self.apply_changes(paths, true);
                self.sync_editor(true);

                if !replays {
                    return Task::batch([task, utilities]);
                }

                let relisted = self.sandbox_state.relist_replays(&self.settings, &self.localizable).map(Message::Sandbox);

                Task::batch([task, relisted, utilities])
            }
            Message::IndexPersisted => {
                self.index_persisting = false;
                Task::none()
            }
            Message::Home(msg) => {
                let task = match msg {
                    home::Message::Navigate(page) => self.navigate(page),
                    home::Message::NavigateSettingsAddOns => Task::batch([
                        self.navigate(Page::Settings),
                        self.update(Message::Settings(gui_settings::Message::TabSelected(gui_settings::Tab::AddOns))),
                    ]),
                    home::Message::NavigateSettingsKeys => Task::batch([
                        self.navigate(Page::Settings),
                        self.update(Message::Settings(gui_settings::Message::TabSelected(gui_settings::Tab::General))),
                        self.update(Message::Settings(gui_settings::Message::OpenKeysPopup)),
                    ]),
                    _ => self.home_state.update(msg).map(Message::Home),
                };
                self.sync_popup(ActivePopup::HomeChangelog, self.home_state.changelog_popup_open());
                task
            }
            Message::Cat(msg) => {
                let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() };
                let loaded = matches!(msg, cat::Message::Loaded(..));
                let retabbed = matches!(msg, cat::Message::SelectTab(..));
                let task = self.cat_state.update(msg, &mut self.settings, &mut self.app_state, global_ctx).map(Message::Cat);
                self.cat_state.sync_state(&mut self.app_state.cat);
                self.sync_editor(loaded);

                let task = match loaded {
                    true => Task::batch([task, self.outdate_finder()]),
                    false => task,
                };

                self.sync_popup(ActivePopup::CatExport, self.cat_state.export_popup_open());
                self.sync_popup(ActivePopup::CatFilter, self.cat_state.filter_popup_open());
                self.sync_popup(ActivePopup::CatOrb, self.cat_state.orb_popup_open());

                if loaded {
                    let started = Instant::now();
                    let tracked = self.restock_seedtrack();
                    let mined = self.restock_mining();
                    let mined_ms = started.elapsed().as_millis();
                    let adopted = self.adopt_sandbox_cats();
                    let adopted_ms = started.elapsed().as_millis() - mined_ms;
                    let ruled = self.sync_sandbox_rules();
                    let reconciled = self.reconcile_caches();

                    self.sync_sandbox_popups();

                    debug!(mined_ms, adopted_ms, total_ms = started.elapsed().as_millis(), "Cat list handed to mining and sandbox");

                    return Task::batch([task, tracked, mined, adopted, ruled, reconciled]);
                }

                if retabbed {
                    return Task::batch([task, self.editor.restore_scroll(self)]);
                }

                task
            }
            Message::Enemy(enemy::Message::NavigateAppearances(id)) => Task::batch([
                self.navigate(Page::Stages),
                self.update(Message::Stage(stage::Message::ShowEnemyAppearances(id))),
            ]),
            Message::Enemy(msg) => {
                let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() };
                let enemies_loaded = matches!(msg, enemy::Message::Loaded(..));
                let retabbed = matches!(msg, enemy::Message::SelectTab(..));

                let task = self.enemy_state.update(msg, &mut self.settings, &mut self.app_state, global_ctx).map(Message::Enemy);
                if enemies_loaded {
                    self.stage_state.sync_enemies(&self.enemy_state.data.enemies, &self.vault);
                }
                self.enemy_state.sync_state(&mut self.app_state.enemy);
                self.sync_editor(enemies_loaded);

                let task = match enemies_loaded {
                    true => Task::batch([task, self.outdate_finder()]),
                    false => task,
                };

                self.sync_popup(ActivePopup::EnemyFilter, self.enemy_state.filter_popup_open());
                self.sync_popup(ActivePopup::EnemyExport, self.enemy_state.export_popup_open());

                if enemies_loaded {
                    let mined = self.restock_mining();

                    return Task::batch([task, mined, self.reconcile_caches()]);
                }

                if retabbed {
                    return Task::batch([task, self.editor.restore_scroll(self)]);
                }

                task
            }
            Message::Stage(stage::Message::JumpToUnit(id, form, level, plus_level)) => Task::batch([
                self.navigate(Page::Cats),
                self.update(Message::Cat(cat::Message::JumpToUnitAtLevel(id, form, level, plus_level))),
            ]),
            Message::Stage(stage::Message::JumpToEnemy(id, mag_input)) => Task::batch([
                self.navigate(Page::Enemies),
                self.update(Message::Enemy(enemy::Message::JumpToEnemyMagnified(id, mag_input))),
                self.update(Message::Enemy(enemy::Message::SelectTab(enemy::DetailTab::Abilities))),
            ]),
            Message::Stage(msg) => {
                let stages_loaded = matches!(msg, stage::Message::Loaded(..));
                let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() };
                let task = self.stage_state.update(msg, global_ctx).map(Message::Stage);

                self.share_peaks();

                if stages_loaded {
                    self.persist_content();
                }
                self.stage_state.sync_state(&mut self.app_state.stage);
                self.sync_popup(ActivePopup::StageFilter, self.stage_state.filter_popup_open());

                let attributes_opened = self.stage_state.attributes_popup_open() && !self.active_popups.contains(&ActivePopup::StageAttributes);

                self.sync_popup(ActivePopup::StageAttributes, self.stage_state.attributes_popup_open());
                self.sync_editor(stages_loaded);

                let task = match stages_loaded {
                    true => Task::batch([task, self.outdate_finder()]),
                    false => task,
                };


                let task = Task::batch([task, self.sync_sandbox_rules()]);

                if stages_loaded {
                    self.sandbox_state.set_invadable(&self.stage_state.data.registry);
                }

                if stages_loaded {
                    let mined = self.restock_mining();

                    return Task::batch([task, mined, self.reconcile_caches()]);
                }

                if attributes_opened {
                    return Task::batch([task, self.update(Message::Enemy(enemy::Message::SheetsCheck))]);
                }

                task
            }
            Message::Mod(mods::Message::EditMod) => {
                if self.mods_state.barred().is_some() {
                    self.refuse();
                    return Task::none();
                }

                if self.mods_state.editable_mod().is_none() {
                    return Task::none();
                }

                let catalog = (!self.editor.finding()).then(|| editor::catalog(self));

                self.editor.find(catalog);
                self.mark_finder();

                Task::none()
            }
            Message::Mod(msg) => {
                let mount_settled = matches!(msg, mods::Message::MountFinished { .. });

                if msg.leaves() {
                    self.editor.flush_mod(&self.vault.vfs);
                }

                let mounted = self.mods_state.active_mod();
                let task = self.mods_state.update(msg, &self.settings, &self.vault, &self.stage_state.data.registry).map(Message::Mod);
                self.mods_state.sync_state(&mut self.app_state.mods);
                self.editor.follow_mod(self.mods_state.editable_mod().as_deref(), &self.vault.vfs);

                if self.mods_state.active_mod() != mounted {
                    self.studio_state.remount(self.studio_mod());
                }

                self.sync_popup(ActivePopup::StudioShipout, self.studio_state.shipping_to());

                self.sync_popup(ActivePopup::ModsImport, self.mods_state.import_popup_open());
                self.sync_popup(ActivePopup::ModsExport, self.mods_state.export_popup_open());
                self.sync_popup(ActivePopup::ModsManage, self.mods_state.manage_popup_open());
                self.sync_popup(ActivePopup::ModsAudit, self.mods_state.audit_popup_open());
                self.mods_state.aim_at(
                    &studio::Muster {
                        cats: &self.cat_state.data.cats,
                        enemies: &self.enemy_state.data.enemies,
                        vfs: &self.vault.vfs,
                    },
                    &self.stage_state.data.registry,
                );
                self.sync_popup(ActivePopup::ModsMerge, self.mods_state.merge_popup_open());
                self.sync_popup(ActivePopup::ModsPassword, self.mods_state.password_popup_open());
                self.sync_popup(ActivePopup::ModsRig, self.mods_state.rig_popup_open());
                self.sync_popup(ActivePopup::ModsNotice, self.mods_state.notice_open());

                let task = Task::batch([task, self.author_stages()]);

                if !mount_settled {
                    return task;
                }

                self.report_conflicts();

                if self.rebuild_queued {
                    info!("Changes landed while mounting, indexing again");
                    return Task::batch([task, self.rebuild_content()]);
                }

                Task::batch([task, self.rescan_units()])
            }
            Message::Import(msg) => {
                let task = self.import_state.update(msg, &mut self.settings, &mut self.app_state).map(Message::Import);

                if !self.import_state.take_import_success() {
                    return task;
                }

                Task::batch([task, self.reload_game_data()])
            }
            Message::Mining(mining::Message::CreateBase) => {
                self.mining_state.begin(mining::Chore::Snapshot).map(Message::Mining)
            }
            Message::Mining(mining::Message::CreateDiff) => {
                self.mining_state.begin(mining::Chore::Diff).map(Message::Mining)
            }
            Message::Mining(mining::Message::ClearDiff) => {
                let scope = mining::Scope {
                    cats: &self.cat_state.data.cats,
                    foes: &self.enemy_state.data.enemies,
                    registry: &self.stage_state.data.registry,
                    global: GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() },
                    settings: &self.settings,
                };

                self.mining_state.wipe(scope, self.window_size).map(Message::Mining)
            }
            Message::Mining(mining::Message::Mined(recorded)) => {
                let scope = mining::Scope {
                    cats: &self.cat_state.data.cats,
                    foes: &self.enemy_state.data.enemies,
                    registry: &self.stage_state.data.registry,
                    global: GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() },
                    settings: &self.settings,
                };

                self.mining_state.settle(scope, recorded, self.window_size).map(Message::Mining)
            }
            Message::Mining(mining::Message::OpenCategory(category)) => {
                self.stage_state.reveal();

                let select = self.update(Message::Stage(stage::Message::List(stage::list::Message::SelectCategory(category))));

                Task::batch([select, self.navigate(Page::Stages)])
            }
            Message::Mining(mining::Message::OpenMap(map)) => {
                self.stage_state.reveal();

                let category = self.update(Message::Stage(stage::Message::List(stage::list::Message::SelectCategory(map.category.clone()))));
                let select = self.update(Message::Stage(stage::Message::List(stage::list::Message::SelectMap(map))));

                Task::batch([category, select, self.navigate(Page::Stages)])
            }
            Message::Mining(mining::Message::OpenStage(stage_id, crown)) => {
                let map = GlobalMapId { category: stage_id.category.clone(), map: stage_id.map };

                let category = self.update(Message::Stage(stage::Message::List(stage::list::Message::SelectCategory(stage_id.category.clone()))));
                let chapter = self.update(Message::Stage(stage::Message::List(stage::list::Message::SelectMap(map))));
                let select = self.update(Message::Stage(stage::Message::List(stage::list::Message::SelectStage(stage_id))));

                let crowned = crown
                    .map(|highest| self.update(Message::Stage(stage::Message::SelectCrown(highest))))
                    .unwrap_or_else(Task::none);

                self.stage_state.conceal();

                Task::batch([category, chapter, select, crowned, self.navigate(Page::Stages)])
            }
            Message::Mining(mining::Message::OpenEnemy(enemy_id)) => {
                let jump = self.update(Message::Enemy(enemy::Message::JumpToEnemyMagnified(enemy_id, "100".to_string())));

                Task::batch([jump, self.navigate(Page::Enemies)])
            }
            Message::Mining(mining::Message::OpenUnit(cat_id)) => {
                let select = self.update(Message::Cat(cat::Message::SelectCat(cat_id)));

                Task::batch([select, self.navigate(Page::Cats)])
            }
            Message::Mining(mining::Message::OpenForm(cat_id, form)) => {
                let jump = self.update(Message::Cat(cat::Message::JumpToUnit(cat_id, form)));

                Task::batch([jump, self.navigate(Page::Cats)])
            }
            Message::Mining(mining::Message::OpenTalents(cat_id, form)) => {
                let Some(levels) = self.mining_state.enabled_levels(cat_id) else {
                    return Task::none();
                };

                let jump = self.update(Message::Cat(cat::Message::JumpToUnit(cat_id, form)));

                self.cat_state.apply_talent_selection(cat_id, levels);
                self.cat_state.sync_state(&mut self.app_state.cat);

                Task::batch([jump, self.navigate(Page::Cats)])
            }
            Message::Mining(mining::Message::OpenFile(name)) => {
                let jump = self.files_state.reveal(&self.vault.vfs, &name).map(Message::Files);

                self.files_state.sync_state(&mut self.app_state.files);

                Task::batch([jump, self.navigate(Page::Files)])
            }
            Message::Mining(msg) => {
                let task = self.mining_state.update(msg, self.window_size).map(Message::Mining);

                if !self.mining_state.take_revet() {
                    return task;
                }

                Task::batch([task, self.restock_mining()])
            }
            Message::Files(msg) => {
                let task = self.files_state.update(msg, &self.vault.vfs, &self.settings.files).map(Message::Files);
                self.files_state.sync_state(&mut self.app_state.files);

                if self.files_state.take_refused() {
                    self.refuse();
                }

                task
            }
            Message::Help(msg) => {
                let task = self.help_state.update(msg).map(Message::Help);
                self.help_state.sync_state(&mut self.app_state.help);
                task
            }
            Message::Utilities(msg) => {
                let task = self.utilities_state.update(msg, &mut self.settings, &mut self.app_state, &self.vault).map(Message::Utilities);
                self.sync_popup(ActivePopup::UtilityExport, self.utilities_state.export_popup_visible());
                self.sync_popup(ActivePopup::UtilitySettings, self.utilities_state.settings_popup_visible());
                task
            }
            Message::Prototype(msg) => {
                let active = self.mods_state.active_mod();

                if matches!(msg, prototype::Message::Export) && active.is_some() && self.mods_state.barred().is_some() {
                    self.refuse();
                    return Task::none();
                }

                self.prototype_state.update(msg, &self.vault, &mut self.app_state.background, active.as_deref()).map(Message::Prototype)
            }
            Message::Editor(editor::Message::Opened(at, target)) => {
                let context = editor::context(self, target);
                self.editor.open(at, &context, &self.vault.vfs);
                Task::none()
            }
            Message::Studio(msg) => {
                let muster = studio::Muster {
                    cats: &self.cat_state.data.cats,
                    enemies: &self.enemy_state.data.enemies,
                    vfs: &self.vault.vfs,
                };
                let task = self
                    .studio_state
                    .update(msg, &mut self.settings, &mut self.app_state.animation, &muster)
                    .map(Message::Studio);

                self.studio_state.sync_state(&mut self.app_state.studio);
                self.sync_popup(ActivePopup::StudioManage, self.studio_state.managing());
                self.studio_state.aim_at(&studio::Muster {
                    cats: &self.cat_state.data.cats,
                    enemies: &self.enemy_state.data.enemies,
                    vfs: &self.vault.vfs,
                });

                self.sync_popup(ActivePopup::StudioOnion, self.studio_state.onioning());
                self.sync_popup(ActivePopup::StudioShipout, self.studio_state.shipping_to());
                self.sync_popup(ActivePopup::StudioExport, self.studio_state.export_popup_visible());

                task
            }
            Message::Sandbox(msg) => {
                let disagreed = matches!(msg, sandbox::Message::Disagree);
                let redirected = matches!(msg, sandbox::Message::PurposeOkay);

                if let sandbox::Message::Stage(staged) = msg {
                    return self.update(Message::Stage(staged));
                }

                if let sandbox::Message::Watch(checked) = msg {
                    let source = self.settings.sandbox.replay_source;

                    let look = self.sandbox_state.replay_collision().then(|| self.settings.animation.combat_look(self.bodies()));

                    self.sandbox_state.set_collision(look);
                    self.sandbox_state.watch(self.window_size.width, self.window_size.height, &self.app_state.sandbox, source, checked);
                }

                if matches!(msg, sandbox::Message::SnagReport) {
                    self.sandbox_state.set_modded(self.mods_state.active_mod());
                }

                let mut gathering: Option<Task<Message>> = None;

                if let sandbox::Message::Play(checked) = msg
                    && !self.sandbox_state.outdated(checked)
                    && let Some(entry) = self.staged_entry()
                {
                    let setup = self.sandbox_state.setup(&self.app_state, entry);

                    let label = (!self.settings.sandbox.disable_replays).then(|| self.replay_label());
                    let lineup = foundry::domains::sandbox::replay::Save { setup: host::tape_setup(&setup, "", ""), ..Default::default() };
                    let recording = label.is_some();

                    let auto_save = self.settings.sandbox.auto_save_bcv.then_some(self.settings.sandbox.saved_bcv_name);

                    let look = self.app_state.sandbox.show_collision.then(|| self.settings.animation.combat_look(self.bodies()));
                    let guard = (self.app_state.sandbox.purpose != purpose::agreement()).then(|| self.mods_state.active_mod().map_or(host::Guard::Unmodded, host::Guard::Mod));

                    self.sandbox_state.set_collision(look);
                    self.sandbox_state.guard(guard);
                    self.sandbox_state.start(self.window_size.width, self.window_size.height, &self.app_state.sandbox, setup, label, auto_save);

                    if recording {
                        let config = self.settings.scanner_config(self.mods_state.active_mod());

                        gathering = Some(self.sandbox_state.gather_keepsakes(Arc::clone(&self.vault), lineup, config).map(Message::Sandbox));
                    }
                }

                let retuned = msg.retunes_treasure();
                let resurfaced = msg.resurfaces_editor() || self.sandbox_state.ends_drag(&msg);
                let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.sandbox_treasure, names: &self.names, bodies: self.bodies() };

                self.sandbox_state.set_settled(self.vault_ready && !self.rebuild_running && !self.rebuild_queued && !self.mods_state.mounting());

                let task = self.sandbox_state.update(msg, &mut self.settings, &mut self.app_state, global_ctx).map(Message::Sandbox);

                if retuned {
                    self.refresh_sandbox_treasure();
                }

                let task = Task::batch([task, self.sync_sandbox_rules()]);

                self.sync_sandbox_popups();
                self.sync_editor(false);

                let restored = resurfaced.then(|| self.editor.restore_scroll(self));
                let task = Task::batch([task, gathering.unwrap_or_else(Task::none)].into_iter().chain(restored));

                if disagreed {
                    return Task::batch([task, self.navigate(Page::Home)]);
                }

                if redirected {
                    return Task::batch([task, self.navigate(Page::Mods)]);
                }

                task
            }
            Message::Editor(msg) => {
                let task = self
                    .editor
                    .update(msg, &self.vault.vfs, &mut self.studio_state)
                    .map(Message::Editor);

                let task = Task::batch([task, self.editor.furnish(&self.vault, self.density).map(Message::Editor)]);

                if self.editor.take_refused() {
                    self.refuse();
                }

                if self.editor.trailing() {
                    self.refresh_finder();
                }

                let target = self.editor.choosing().then(|| self.mods_state.editable_mod()).flatten();

                let task = match self.editor.take_choice(target, self.settings.files.editor_mode) {
                    Some(pick) => Task::batch([task, self.open_pick(pick)]),
                    None => task,
                };

                let target = self.editor.resetting().then(|| self.mods_state.editable_mod()).flatten();

                let task = match self.editor.take_reset(target) {
                    Some(pick) => Task::batch([task, self.reset_pick(pick)]),
                    None => task,
                };

                self.mark_finder();

                let dropped = self.editor.take_dropped().map(|cell| {
                    self.update(Message::Sandbox(sandbox::Message::dropping(cell)))
                });

                let rescan = self.editor.take_rescan().then(|| {
                    let active = self.mods_state.active_mod();

                    self.stage_state.rescan(&self.settings, &self.vault, active).map(Message::Stage)
                });

                let exported = self.editor.take_exported().map(|held| self.files_state.report_export(&held.name, held.fault).map(Message::Files));

                let Some(page) = self.editor.take_opened() else {
                    return Task::batch([task].into_iter().chain(rescan).chain(dropped).chain(exported));
                };

                Task::batch([task, self.navigate(page)].into_iter().chain(rescan).chain(dropped).chain(exported))
            }
            Message::Settings(gui_settings::Message::OpenAccount) => {
                let region = self.seedtrack_state.region().unwrap_or_else(|| region_of(&self.settings.general.language_priority));
                let creatable = has_game_data(&self.vault.vfs);

                self.settings_state.open_account(creatable, region);
                self.sync_popup(ActivePopup::SettingsAccount, true);

                Task::none()
            }
            Message::Seedtrack(seedtrack::Message::OpenCat(cat_id)) => {
                let select = self.update(Message::Cat(cat::Message::SelectCat(cat_id)));

                Task::batch([select, self.navigate(Page::Cats)])
            }
            Message::Seedtrack(msg) => {
                let sources = seedtrack::Sources {
                    cats: &self.cat_state.data.cats,
                    vfs: &self.vault.vfs,
                    priority: &self.settings.general.language_priority,
                    order: self.settings.seedtrack.unit_order,
                };
                let task = self.seedtrack_state.update(msg, sources).map(Message::Seedtrack);

                self.seedtrack_state.sync_state(&mut self.app_state.seedtrack);
                self.sync_popup(ActivePopup::SeedtrackUnit, self.seedtrack_state.unit_open());
                self.sync_popup(ActivePopup::SeedtrackOptions, self.seedtrack_state.options_open());
                self.sync_popup(ActivePopup::SeedtrackHistory, self.seedtrack_state.history_open());
                self.sync_popup(ActivePopup::SeedtrackPlan, self.seedtrack_state.plan_open());
                self.sync_popup(ActivePopup::SeedtrackTargets, self.seedtrack_state.targets_open());
                self.sync_popup(ActivePopup::SeedtrackPeek, self.seedtrack_state.peek_open());
                self.sync_popup(ActivePopup::SeedtrackOdds, self.seedtrack_state.odds_open());

                task
            }
            Message::Settings(msg) => {
                if matches!(msg, gui_settings::Message::General(gui_settings::general::Message::ManualUpdateCheck)) {
                    info!("Manual update check requested from Settings");
                    return self.check_for_updates(true);
                }
                if let gui_settings::Message::General(gui_settings::general::Message::ToggleFullscreen(enabled)) = msg {
                    return self.set_fullscreen(enabled);
                }
                if matches!(msg, gui_settings::Message::General(gui_settings::general::Message::ShowUpdatePopup)) {
                    self.set_updater_popup(true);
                    popup::raise(ActivePopup::Updater.kind());
                    return Task::none();
                }
                let conflicts_toggled =
                    matches!(msg, gui_settings::Message::General(gui_settings::general::Message::ToggleIgnoreConflicts(_)));
                let watcher_toggled =
                    matches!(msg, gui_settings::Message::General(gui_settings::general::Message::ToggleIgnoreWatcherFailure(_)));

                let scanned_with = self.scanner_fingerprint();
                let treasures_before = self.settings.general.treasures.clone();
                let forced_before = self.settings.mods.force_name_fallbacks;
                let keyed = matches!(msg, gui_settings::Message::Keys(_));
                let pried = matches!(msg, gui_settings::Message::ToggleUnlockGameMount(true));
                let task = self.settings_state.update(msg, &mut self.settings, &mut self.app_state).map(Message::Settings);

                if keyed {
                    self.bar();
                    self.studio_state.remount(self.studio_mod());
                    self.editor.follow_mod(self.mods_state.editable_mod().as_deref(), &self.vault.vfs);
                }

                if pried {
                    self.refuse();
                }

                if self.settings.general.treasures != treasures_before || self.settings.mods.force_name_fallbacks != forced_before {
                    self.refresh_treasure();
                }

                if conflicts_toggled && !self.rebuild_running {
                    self.report_conflicts();
                }

                if watcher_toggled {
                    self.init_errors.refresh_watcher(self.settings.general.ignore_watcher_failure);
                    self.sync_popup(ActivePopup::InitErrors, self.init_errors.is_open());
                }

                self.sync_editor(false);
                self.sandbox_state.set_banner_form(self.settings.sandbox.banner_form);

                let relocalize = self.settings_state.take_language_change().then(|| self.relocalize());

                let rescan = (relocalize.is_none() && self.scanner_fingerprint() != scanned_with).then(|| {
                    info!("A scanner setting changed, rescanning every module");
                    self.rescan_units()
                });

                let left_nightly = (self.current_page.nightly() && !self.settings.general.enable_nightly)
                    .then(|| self.navigate(Page::Home));
                self.sync_popup(ActivePopup::SettingsKeys, self.settings_state.keys_popup_open());
                self.sync_popup(ActivePopup::SettingsExceptions, self.settings_state.exceptions_popup_open());
                self.sync_popup(ActivePopup::SettingsBackups, self.settings_state.backups_popup_open());
                self.sync_popup(ActivePopup::SettingsPem, self.settings_state.pem_popup_open());
                self.sync_popup(ActivePopup::SettingsCloud, self.settings_state.cloud_popup_open());
                self.sync_popup(ActivePopup::SettingsSource, self.settings_state.source_popup_open());
                self.sync_popup(ActivePopup::SettingsProvider, self.settings_state.provider_popup_open());
                self.sync_popup(ActivePopup::SettingsAccount, self.settings_state.account_popup_open());

                let reloaded = self.settings_state.take_source_refresh().then(|| {
                    info!("Game data was replaced from its source, reloading everything");
                    self.reload_game_data()
                });

                let restored = self.settings_state.take_restored().map(|name| self.restored_backup(&name));

                Task::batch(iter::once(task).chain(relocalize).chain(rescan).chain(left_nightly).chain(reloaded).chain(restored))
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let started = Instant::now();
        let composed = self.compose();
        let spent = started.elapsed();

        timing::record(timing::Span::View, spent);

        if spent >= SLOW_PASS {
            warn!(ms = spent.as_millis(), page = ?self.current_page, "Slow view");
        }

        composed
    }

    fn compose(&self) -> Element<'_, Message> {
        popup::begin_view();

        let content = match self.current_page {
            Page::Home => self.home_state.view(self.settings.general.enable_nightly).map(Message::Home),
            Page::Cats => self.cat_state.view(&self.settings, &self.app_state, GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() }).map(Message::Cat),
            Page::Enemies => self.enemy_state.view(&self.settings, &self.app_state, GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() }).map(Message::Enemy),
            Page::Stages => self.stage_state.view(&self.settings, GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() }, false).map(Message::Stage),
            Page::Mods => self.mods_state.view().map(Message::Mod),
            Page::Files => self.files_state.view().map(Message::Files),
            Page::Import => self.import_state.view(&self.app_state).map(Message::Import),
            Page::Seedtrack => self.seedtrack_state.view().map(Message::Seedtrack),
            Page::Mining => self.mining_state.view(&self.cat_state.data.cats, &self.enemy_state.data.enemies, &self.stage_state.data.registry, GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() }, &self.settings, self.window_size).map(Message::Mining),
            Page::Studio => self
                .studio_state
                .view(&self.settings, &self.app_state.animation)
                .map(Message::Studio),
            Page::Sandbox => {
                let staged = (self.app_state.sandbox.tab == crate::app::state::SandboxTab::Stage).then(|| {
                    self.stage_state.view(&self.settings, GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.sandbox_treasure, names: &self.names, bodies: self.bodies() }, true)
                });
                let playable = self.sandbox_state.playable(&self.app_state, self.staged_entry().is_some());

                self.sandbox_state.view(&self.app_state, staged, playable, &self.treasure_catalog).map(Message::Sandbox)
            }
            Page::Utilities => self.utilities_state.view(&self.settings, &self.app_state).map(Message::Utilities),
            Page::Prototype => self.prototype_state.view(&self.app_state.background).map(Message::Prototype),
            Page::Help => {
                let ui_theme = self.theme();
                self.help_state.view(&ui_theme).map(Message::Help)
            }
            Page::Settings => self.settings_state.view(&self.settings, &self.app_state.sandbox, &self.updater_status, &self.treasure_catalog).map(Message::Settings),
        };

        let content_container = container(content)
            .width(Length::Fill)
            .height(Length::Fill);

        let sidebar_overlay = self.view_sidebar_overlay();

        let expanded: Option<Element<'_, Message>> = match self.current_page {
            Page::Cats => self.cat_state.expanded_animation_view(&self.settings, &self.app_state).map(|view| view.map(Message::Cat)),
            Page::Enemies => self.enemy_state.expanded_animation_view(&self.settings, &self.app_state).map(|view| view.map(Message::Enemy)),
            Page::Sandbox => self.sandbox_state.expanded_animation_view(&self.settings, &self.app_state).map(|view| view.map(Message::Sandbox)),
            Page::Utilities => self.utilities_state.expanded_view(&self.settings, &self.app_state).map(|view| view.map(Message::Utilities)),
            Page::Studio => self
                .studio_state
                .expanded_view(&self.settings, &self.app_state.animation)
                .map(|view| view.map(Message::Studio)),
            _ => None,
        };

        let mut popups = self.build_popups();

        popups.extend(
            self.editor
                .popup_view(self, self.window_size)
                .into_iter()
                .map(|(raised, kind, view)| (raised, kind, view.map(Message::Editor))),
        );

        popups.sort_by_key(|(raised, ..)| *raised);

        let barring = popups.iter().position(|(_, kind, _)| *kind == popup::Kind::ModNotice).map(|at| popups.remove(at));
        let popups = popup::layered(popups.into_iter().map(|(_, kind, view)| (kind, view)).collect());
        let barring = barring.map(|(_, kind, view)| popup::layered(vec![(kind, view)]));

        let modal = self.active_popups.iter().any(|popup| matches!(popup, ActivePopup::SandboxAcknowledge | ActivePopup::SettingsProvider));

        let mut layers = match (expanded, modal) {
            (Some(expanded), true) => stack![content_container, sidebar_overlay, expanded, crate::widget::scrim(), popups],
            (Some(expanded), false) => stack![content_container, sidebar_overlay, expanded, popups],
            (None, true) => stack![content_container, sidebar_overlay, crate::widget::scrim(), popups],
            (None, false) => stack![content_container, popups, sidebar_overlay],
        };

        if let Some(notice) = barring {
            layers = layers.push(crate::widget::scrim()).push(notice);
        }

        let watched = editor::watch(layers, &self.editor, Message::Editor);

        let above: Vec<Element<'_, Message>> = [
            self.sandbox_state.diagnostics_view(self.window_size),
            self.sandbox_state.fault_view(self.window_size),
            self.sandbox_state.purpose_view(self.window_size, self.theme()),
            self.sandbox_state.snag_view(self.window_size),
            self.sandbox_state.snag_saved_view(self.window_size),
            Some(self.sandbox_state.cut_toast()),
            Some(self.sandbox_state.quality_toast()),
        ]
            .into_iter()
            .map(|view| view.map_or_else(|| Space::new().into(), |view| view.map(Message::Sandbox)))
            .collect();

        let hosted = host::overlay(
            watched,
            iced::widget::Stack::with_children(above).width(iced::Length::Fill).height(iced::Length::Fill).into(),
            host::Feed {
                frame: self.sandbox_state.curtain_frame(),
                sheets: self.sandbox_state.curtain_sheets(),
                touches: self.sandbox_state.curtain_touches(),
                engaged: self.sandbox_state.transitioning(),
                covered: self.sandbox_state.curtain_covered(),
                frozen: self.sandbox_state.frozen(),
                aspect: self.sandbox_state.aspect(),
                surfaced: self.sandbox_state.surfaced(),
                scale: self.app_state.sandbox.render_scale(),
                padded: self.app_state.sandbox.padded(),
            },
        );

        crate::widget::snap(hosted, self.density)
    }

    fn sync_sandbox_rules(&mut self) -> Task<Message> {
        let savings = self.app_state.sandbox.config.savings();

        self.stage_state.set_savings(savings, GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() });

        let data = &self.stage_state.data;
        let rules = data.selected_stage.as_ref().and_then(|picked| {
            let stage = data.registry.stages.get(picked)?;
            let map = foundry::domains::stage::GlobalMapId { category: picked.category.clone(), map: picked.map };

            Some(foundry::domains::sandbox::rules::Rules::of(stage, data.registry.maps.get(&map), self.stage_state.selected_crown as i8))
        });

        let global = data.selected_stage.as_ref().and_then(|picked| {
            let map = foundry::domains::stage::GlobalMapId { category: picked.category.clone(), map: picked.map };

            i32::try_from(data.registry.addresses.get(&map)?.global?).ok()
        });

        let scored = foundry::domains::sandbox::scored::score_stage_maps(&self.vault.vfs);

        self.app_state.sandbox.usable_items = global.map_or([true; 6], |map_id| {
            emulator::runtime::usable_items(map_id, scored.contains(&map_id))
        });
        let castle = data.selected_stage.as_ref().and_then(|picked| data.registry.stages.get(picked)).and_then(|stage| i32::try_from(stage.anim_base_id).ok());
        let cat_god = data.selected_stage.as_ref().zip(global).is_some_and(|(picked, map_id)| {
            i32::try_from(picked.stage).is_ok_and(|stage| {
                emulator::runtime::offers_cat_god(emulator::runtime::StageEntry {
                    map_id,
                    stage: map_screen_slot(map_id, stage),
                    variant: self.staged_variant(picked),
                    ..emulator::runtime::StageEntry::default()
                })
            })
        });
        let special_rules = data.selected_stage.as_ref().and_then(|picked| {
            let map = foundry::domains::stage::GlobalMapId { category: picked.category.clone(), map: picked.map };

            data.registry.maps.get(&map)?.special_rules.as_ref()
        });
        let war_funds = special_rules.is_some_and(|rules| rules.draws_war_funds());
        let expenses = special_rules.is_some_and(|rules| rules.draws_expenses());

        let roamed = data.selected_map.as_ref().and_then(|map| i32::try_from(data.registry.addresses.get(map)?.global?).ok());
        let jailbreak = global.or(roamed).map(|map_id| (map_id, i32::from(self.stage_state.selected_crown), self.vault.vfs.fingerprint(), self.cat_state.data.cats.len()));
        let stage = data.selected_stage.as_ref().and_then(|picked| i32::try_from(picked.stage).ok()).unwrap_or(0);

        self.sandbox_state.set_jailbreak_stage(stage, &self.app_state);

        let run = if self.sandbox_state.jailbreak_key() == jailbreak {
            Task::none()
        } else {
            let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.sandbox_treasure, names: &self.names, bodies: self.bodies() };
            let board = jailbreak.filter(|_| !self.cat_state.data.cats.is_empty()).and_then(|(map_id, crown, ..)| foundry::domains::sandbox::jailbreak::Board::load(global_ctx, &self.cat_state.data.cats, map_id, crown));

            self.sandbox_state.set_jailbreak(jailbreak, board, &self.app_state, global_ctx).map(Message::Sandbox)
        };

        self.sandbox_state.set_stage_gimmicks(cat_god, war_funds, expenses, self.sandbox_state.jailbreak_ready());
        self.sandbox_state.set_rules(rules.unwrap_or_default(), &self.app_state);
        self.sandbox_state.set_castle(castle, &self.app_state);

        run
    }

    fn replay_label(&self) -> host::Label {
        let data = &self.stage_state.data;
        let picked = data.selected_stage.as_ref();
        let map = picked.map(|picked| foundry::domains::stage::GlobalMapId { category: picked.category.clone(), map: picked.map });

        host::Label {
            app: self.mods_state.active_mod().unwrap_or_else(|| foundry::domains::sandbox::replay::VANILLA_APP.to_owned()),
            map: map.and_then(|map| data.registry.maps.get(&map)).map_or_else(String::new, |map| match map.category {
                Category::ZombieOutbreaks => format!("{} ({OUTBREAK_TAG})", map.name),
                _ => map.name.clone(),
            }),
            stage: picked.map_or_else(String::new, |picked| {
                let name = data.registry.stages.get(picked).map(|stage| stage.name.as_str()).unwrap_or_default();
                let map = GlobalMapId { category: picked.category.clone(), map: picked.map };
                let invaded = self.invaded_slot(picked).and_then(|slot| {
                    data.registry.stages.get(&GlobalStageId { category: picked.category.clone(), map: picked.map, stage: slot })
                });

                match invaded {
                    Some(invaded) => format!("{} ({INVASION_TAG})", invaded.name),
                    None if is_invader(&data.registry, &map) => format!("{name} ({INVASION_TAG})"),
                    None => name.to_owned(),
                }
            }),
            keepsakes: Vec::new(),
        }
    }

    fn invaded_slot(&self, picked: &GlobalStageId) -> Option<u32> {
        let invasions = &self.app_state.sandbox.config.invasions;

        is_invasion(&self.stage_state.data.registry, picked).then_some(if picked.category == Category::ZombieOutbreaks {
            invasions.filibuster_outbreak
        } else {
            invasions.filibuster
        })
    }

    fn staged_variant(&self, picked: &GlobalStageId) -> emulator::runtime::StageVariant {
        if invaded_stage(&self.stage_state.data.registry, picked).is_some() {
            return emulator::runtime::StageVariant::ExInvasion;
        }

        match (picked.category == Category::ZombieOutbreaks, self.invaded_slot(picked).is_some()) {
            (false, false) => emulator::runtime::StageVariant::Plain,
            (true, false) => emulator::runtime::StageVariant::Outbreak,
            (false, true) => emulator::runtime::StageVariant::Invasion,
            (true, true) => emulator::runtime::StageVariant::ZombieInvasion,
        }
    }

    fn staged_entry(&self) -> Option<emulator::runtime::StageEntry> {
        let picked = self.stage_state.data.selected_stage.as_ref()?;
        let map = foundry::domains::stage::GlobalMapId { category: picked.category.clone(), map: picked.map };
        let global = self.stage_state.data.registry.addresses.get(&map)?.global?;

        if let Some(target) = invaded_stage(&self.stage_state.data.registry, picked) {
            return Some(emulator::runtime::StageEntry {
                map_id: i32::try_from(target.map_id).ok()?,
                stage: i32::try_from(target.stage).ok()?,
                layout: None,
                crown: i32::from(target.crown),
                dungeon_stage: None,
                variant: emulator::runtime::StageVariant::ExInvasion,
            });
        }

        let map_id = i32::try_from(global).ok()?;
        let variant = self.staged_variant(picked);
        let stage = self.invaded_slot(picked).unwrap_or(picked.stage);
        let layout = map_screen_slot(map_id, i32::try_from(stage).ok()?);
        let slot = Lottery::load(&self.vault.vfs).slot_for(map_id, layout);

        Some(emulator::runtime::StageEntry {
            map_id,
            stage: slot.unwrap_or(layout),
            layout: slot.map(|_| layout),
            crown: i32::from(self.stage_state.selected_crown),
            dungeon_stage: None,
            variant,
        })
    }

    fn sync_sandbox_popups(&mut self) {
        self.sync_popup(ActivePopup::SandboxAcknowledge, self.sandbox_state.prompt_open());
        self.sync_popup(ActivePopup::SandboxFault, self.sandbox_state.fault_open());
        self.sync_popup(ActivePopup::SandboxPurpose, self.sandbox_state.purpose_open());
        self.sync_popup(ActivePopup::SandboxSnag, self.sandbox_state.snag_open());
        self.sync_popup(ActivePopup::SandboxSnagSaved, self.sandbox_state.snag_saved_open());
        self.sync_popup(ActivePopup::SandboxDiagnostics, self.sandbox_state.diagnostics_open());
        self.sync_popup(ActivePopup::SandboxFilter, self.sandbox_state.filter_popup_open());
        self.sync_popup(ActivePopup::SandboxUnit, self.sandbox_state.unit_popup_open());
        self.sync_popup(ActivePopup::SandboxOrb, self.sandbox_state.orb_popup_open());
        self.sync_popup(ActivePopup::SandboxVersion, self.sandbox_state.version_popup_open());
        self.sync_popup(ActivePopup::SandboxReplayUnit, self.sandbox_state.replay_unit_open());
        self.sync_popup(ActivePopup::SandboxLineupExport, self.sandbox_state.lineup_export_open());
        self.sync_popup(ActivePopup::SandboxReplayExport, self.sandbox_state.replay_export_open());
        self.sync_popup(ActivePopup::SandboxJailbreakGlobal, self.sandbox_state.jailbreak_global_open());
        self.sync_popup(ActivePopup::SandboxJailbreakCat, self.sandbox_state.jailbreak_cat_open());
        self.sync_popup(ActivePopup::SandboxJailbreakUnit, self.sandbox_state.jailbreak_unit_open());
        self.sync_popup(ActivePopup::SandboxJailbreakExport, self.sandbox_state.jailbreak_export_open());
        self.sync_popup(ActivePopup::SandboxJailbreakFilter, self.sandbox_state.jailbreak_filter_open());
        self.sync_popup(ActivePopup::SandboxLineupManage, self.sandbox_state.lineup_manage_open());
    }

    fn retable_sandbox(&mut self) -> Task<Message> {
        let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.sandbox_treasure, names: &self.names, bodies: self.bodies() };

        self.sandbox_state.retable(&self.app_state, global_ctx).map(Message::Sandbox)
    }

    fn adopt_sandbox_cats(&mut self) -> Task<Message> {
        let global_ctx = GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.sandbox_treasure, names: &self.names, bodies: self.bodies() };

        self.sandbox_state.adopt_cats(&self.cat_state.data.cats, &mut self.app_state, global_ctx).map(Message::Sandbox)
    }

    fn restored_backup(&mut self, name: &str) -> Task<Message> {
        if backup::is_game(name) {
            info!("Game data was restored from a backup, reloading everything");
            self.settings.files.source_stamp = None;

            return self.reload_game_data();
        }

        info!(mod_name = name, "A mod was restored from a backup");

        self.mods_state.restored(name, &self.vault).map(Message::Mod)
    }

    fn reload_game_data(&mut self) -> Task<Message> {
        let packs = self.files_state.reload_packs().map(Message::Files);
        let scope = mining::Scope {
            cats: &self.cat_state.data.cats,
            foes: &self.enemy_state.data.enemies,
            registry: &self.stage_state.data.registry,
            global: GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.treasure, names: &self.names, bodies: self.bodies() },
            settings: &self.settings,
        };

        let mined = self.mining_state.reload(scope, self.window_size).map(Message::Mining);

        Task::batch([packs, mined, self.rebuild_content()])
    }

    fn seat_stages(&mut self, epoch: u64, made: Vec<Result<editor::Fresh, String>>) -> Task<Message> {
        let made: Vec<Result<bcu::Seat, String>> = made
            .into_iter()
            .map(|made| {
                made.map(|fresh| {
                    let id = GlobalStageId { category: fresh.category, map: fresh.map, stage: fresh.stage };

                    bcu::Seat::Stage(bcu::Ground::fresh(&id, fresh.ground, fresh.table, fresh.titles, fresh.global))
                })
            })
            .collect();

        let task = self.mods_state.granted(epoch, made, &self.vault).map(Message::Mod);

        Task::batch([task, self.author_stages()])
    }

    fn author_stages(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();

        if let Some(wishes) = self.mods_state.take_wishes() {
            let (epoch, target) = (wishes.epoch, wishes.target);
            let wanted: Vec<editor::Wanted> = wishes
                .wanted
                .into_iter()
                .map(|(wish, group)| match wish.map {
                    Some(map) => editor::Wanted::Stage(GlobalMapId { category: wish.category, map }),
                    None => editor::Wanted::Map { category: wish.category, group },
                })
                .collect();

            let drafts = editor::plan(self, &target, &wanted);
            let vault = Arc::clone(&self.vault);

            tasks.push(Task::perform(smol::unblock(move || editor::build(drafts, &vault.vfs)), move |made| Message::StagesAuthored(epoch, made)));
        }

        if self.mods_state.take_refresh() {
            tasks.push(self.stage_state.rescan(&self.settings, &self.vault, self.mods_state.active_mod()).map(Message::Stage));
        }

        Task::batch(tasks)
    }

    fn sync_popup(&mut self, popup: ActivePopup, open: bool) {
        if open {
            if !self.active_popups.contains(&popup) {
                self.active_popups.push(popup);
                popup::raise(popup.kind());
            }
        } else {
            self.active_popups.retain(|active| *active != popup);
        }
    }

    fn set_updater_popup(&mut self, open: bool) {
        self.updater_popup_open = open;
        self.sync_popup(ActivePopup::Updater, open);
    }

    fn dismiss_updater_popup(&mut self) {
        if !matches!(self.updater_status, UpdateStatus::Downloading(_)) {
            self.updater_status = UpdateStatus::Idle;
        }

        self.set_updater_popup(false);
    }

    fn build_popups(&self) -> Vec<(u64, popup::Kind, Element<'_, Message>)> {
        self.active_popups
            .iter()
            .filter_map(|popup| {
                let view = match popup {
                    ActivePopup::InitErrors => self.init_errors.view(self.window_size),
                    ActivePopup::Updater => updater::view(&self.updater_popup, &self.updater_status, self.window_size, self.download_progress, self.updater_never_confirm.is_set()),
                    ActivePopup::VersionNotice => self
                        .window_measured
                        .then(|| notice::view(&self.notice_popup, self.window_size, self.theme(), &self.notice_items, &self.notice_music)),
                    ActivePopup::HomeChangelog => {
                        if !matches!(self.current_page, Page::Home) {
                            return None;
                        }

                        self.home_state.changelog_popup_view(self.window_size, self.theme()).map(|view| view.map(Message::Home))
                    }
                    ActivePopup::CatExport => {
                        if !matches!(self.current_page, Page::Cats) || !self.cat_state.export_popup_visible() {
                            return None;
                        }

                        self.cat_state.export_popup_view(self.window_size).map(|view| view.map(Message::Cat))
                    }
                    ActivePopup::CatFilter => {
                        if !matches!(self.current_page, Page::Cats) {
                            return None;
                        }

                        self.cat_state.filter_popup_view(self.window_size, &self.names).map(|view| view.map(Message::Cat))
                    }
                    ActivePopup::CatOrb => {
                        if !matches!(self.current_page, Page::Cats) {
                            return None;
                        }

                        self.cat_state.orb_popup_view(self.window_size, &self.names, &self.vault).map(|view| view.map(Message::Cat))
                    }
                    ActivePopup::SandboxLineupManage => {
                        if !matches!(self.current_page, Page::Sandbox) || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup {
                            return None;
                        }

                        self.sandbox_state.lineup_manage_view(self.window_size, &self.app_state).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::EnemyExport => {
                        if !matches!(self.current_page, Page::Enemies) || !self.enemy_state.export_popup_visible() {
                            return None;
                        }

                        self.enemy_state.export_popup_view(self.window_size).map(|view| view.map(Message::Enemy))
                    }
                    ActivePopup::EnemyFilter => {
                        if !matches!(self.current_page, Page::Enemies) {
                            return None;
                        }

                        self.enemy_state.filter_popup_view(self.window_size, &self.names).map(|view| view.map(Message::Enemy))
                    }
                    ActivePopup::StageFilter => {
                        let sandboxed = matches!(self.current_page, Page::Sandbox)
                            && self.app_state.sandbox.tab == crate::app::state::SandboxTab::Stage;

                        if !matches!(self.current_page, Page::Stages) && !sandboxed {
                            return None;
                        }

                        self.stage_state.filter_popup_view(self.window_size, &self.names).map(|view| view.map(Message::Stage))
                    }
                    ActivePopup::StageAttributes => {
                        let sandboxed = matches!(self.current_page, Page::Sandbox)
                            && self.app_state.sandbox.tab == crate::app::state::SandboxTab::Stage;

                        if !matches!(self.current_page, Page::Stages) && !sandboxed {
                            return None;
                        }

                        self.stage_state
                            .attributes_popup_view(self.enemy_state.filter_art(), self.window_size, &self.names)
                            .map(|view| view.map(Message::Stage))
                    }
                    ActivePopup::ModsNotice => self.mods_state.notice_view(self.window_size).map(|view| view.map(Message::Mod)),
                    ActivePopup::ModsImport => {
                        if !matches!(self.current_page, Page::Mods) {
                            return None;
                        }

                        self.mods_state.import_popup_view(self.window_size).map(|view| view.map(Message::Mod))
                    }
                    ActivePopup::ModsExport => {
                        if !matches!(self.current_page, Page::Mods) {
                            return None;
                        }

                        self.mods_state.export_popup_view(self.window_size).map(|view| view.map(Message::Mod))
                    }
                    ActivePopup::ModsManage => {
                        if !matches!(self.current_page, Page::Mods) {
                            return None;
                        }

                        self.mods_state.manage_popup_view(self.window_size).map(|view| view.map(Message::Mod))
                    }
                    ActivePopup::ModsAudit => {
                        if !matches!(self.current_page, Page::Mods) {
                            return None;
                        }

                        self.mods_state.audit_popup_view(self.window_size).map(|view| view.map(Message::Mod))
                    }
                    ActivePopup::ModsMerge => {
                        if !matches!(self.current_page, Page::Mods) {
                            return None;
                        }

                        self.mods_state.merge_popup_view(self.window_size).map(|view| view.map(Message::Mod))
                    }
                    ActivePopup::ModsPassword => {
                        if !matches!(self.current_page, Page::Mods) {
                            return None;
                        }

                        self.mods_state.password_popup_view(self.window_size).map(|view| view.map(Message::Mod))
                    }
                    ActivePopup::ModsRig => {
                        if !matches!(self.current_page, Page::Mods) {
                            return None;
                        }

                        self.mods_state.rig_popup_view(self.window_size).map(|view| view.map(Message::Mod))
                    }
                    ActivePopup::SettingsKeys => {
                        if !matches!(self.current_page, Page::Settings) {
                            return None;
                        }

                        self.settings_state.keys_popup_view(self.window_size).map(|view| view.map(Message::Settings))
                    }
                    ActivePopup::SettingsExceptions => {
                        if !matches!(self.current_page, Page::Settings) {
                            return None;
                        }

                        self.settings_state.exceptions_popup_view(self.window_size).map(|view| view.map(Message::Settings))
                    }
                    ActivePopup::SettingsBackups => {
                        if !matches!(self.current_page, Page::Settings) {
                            return None;
                        }

                        self.settings_state.backups_popup_view(self.window_size).map(|view| view.map(Message::Settings))
                    }
                    ActivePopup::SettingsAccount => {
                        if !matches!(self.current_page, Page::Settings) {
                            return None;
                        }

                        self.settings_state.account_popup_view(self.window_size).map(|view| view.map(Message::Settings))
                    }
                    ActivePopup::SeedtrackUnit => {
                        if !matches!(self.current_page, Page::Seedtrack) {
                            return None;
                        }

                        self.seedtrack_state.unit_popup_view(self.window_size).map(|view| view.map(Message::Seedtrack))
                    }
                    ActivePopup::SeedtrackOptions => {
                        if !matches!(self.current_page, Page::Seedtrack) {
                            return None;
                        }

                        self.seedtrack_state.options_popup_view(self.window_size).map(|view| view.map(Message::Seedtrack))
                    }
                    ActivePopup::SeedtrackHistory => {
                        if !matches!(self.current_page, Page::Seedtrack) {
                            return None;
                        }

                        self.seedtrack_state.history_popup_view(self.window_size).map(|view| view.map(Message::Seedtrack))
                    }
                    ActivePopup::SeedtrackPlan => {
                        if !matches!(self.current_page, Page::Seedtrack) {
                            return None;
                        }

                        self.seedtrack_state.plan_popup_view(self.window_size).map(|view| view.map(Message::Seedtrack))
                    }
                    ActivePopup::SeedtrackTargets => {
                        if !matches!(self.current_page, Page::Seedtrack) {
                            return None;
                        }

                        self.seedtrack_state.targets_popup_view(self.window_size).map(|view| view.map(Message::Seedtrack))
                    }
                    ActivePopup::SeedtrackPeek => {
                        if !matches!(self.current_page, Page::Seedtrack) {
                            return None;
                        }

                        self.seedtrack_state.peek_popup_view(self.window_size).map(|view| view.map(Message::Seedtrack))
                    }
                    ActivePopup::SeedtrackOdds => {
                        if !matches!(self.current_page, Page::Seedtrack) {
                            return None;
                        }

                        self.seedtrack_state.odds_popup_view(self.window_size).map(|view| view.map(Message::Seedtrack))
                    }
                    ActivePopup::UtilityExport => {
                        if !matches!(self.current_page, Page::Utilities) || !self.utilities_state.export_popup_visible() {
                            return None;
                        }

                        self.utilities_state.export_popup_view(self.window_size).map(|view| view.map(Message::Utilities))
                    }
                    ActivePopup::UtilitySettings => {
                        if !matches!(self.current_page, Page::Utilities) {
                            return None;
                        }

                        self.utilities_state
                            .settings_popup_view(&self.settings, self.window_size)
                            .map(|view| view.map(Message::Utilities))
                    }
                    ActivePopup::StudioManage => {
                        if !matches!(self.current_page, Page::Studio) {
                            return None;
                        }

                        self.studio_state.manage_popup_view(self.window_size).map(|view| view.map(Message::Studio))
                    }
                    ActivePopup::StudioShipout => {
                        if !matches!(self.current_page, Page::Studio) {
                            return None;
                        }

                        self.studio_state.ship_popup_view(self.window_size).map(|view| view.map(Message::Studio))
                    }
                    ActivePopup::StudioOnion => {
                        if !matches!(self.current_page, Page::Studio) {
                            return None;
                        }

                        self.studio_state
                            .onion_popup_view(&self.settings, self.window_size)
                            .map(|view| view.map(Message::Studio))
                    }
                    ActivePopup::StudioExport => {
                        if !matches!(self.current_page, Page::Studio) {
                            return None;
                        }

                        self.studio_state.export_popup_view(self.window_size).map(|view| view.map(Message::Studio))
                    }
                    ActivePopup::SandboxFault
                    | ActivePopup::SandboxPurpose
                    | ActivePopup::SandboxSnag
                    | ActivePopup::SandboxSnagSaved
                    | ActivePopup::SandboxDiagnostics => None,
                    ActivePopup::SandboxFilter => {
                        if !matches!(self.current_page, Page::Sandbox)
                            || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup
                        {
                            return None;
                        }

                        self.sandbox_state.filter_popup_view(self.window_size, &self.names).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxUnit => {
                        if !matches!(self.current_page, Page::Sandbox)
                            || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup
                            || self.sandbox_state.animation_expanded(&self.app_state)
                        {
                            return None;
                        }

                        self.sandbox_state
                            .unit_popup_view(
                                self.window_size,
                                &self.settings,
                                &self.app_state,
                                GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.sandbox_treasure, names: &self.names, bodies: self.bodies() },
                            )
                            .map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxLineupExport => {
                        if !matches!(self.current_page, Page::Sandbox)
                            || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup
                        {
                            return None;
                        }

                        self.sandbox_state.lineup_export_view(self.window_size).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxReplayExport => {
                        if !matches!(self.current_page, Page::Sandbox)
                            || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Replay
                        {
                            return None;
                        }

                        self.sandbox_state.replay_export_view(self.window_size).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxJailbreakGlobal => {
                        if !matches!(self.current_page, Page::Sandbox) || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup || !self.sandbox_state.jailbreak_ready() {
                            return None;
                        }

                        self.sandbox_state.jailbreak_global_view(self.window_size).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxJailbreakCat => {
                        if !matches!(self.current_page, Page::Sandbox) || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup || !self.sandbox_state.jailbreak_ready() {
                            return None;
                        }

                        self.sandbox_state.jailbreak_cat_view(self.window_size).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxJailbreakUnit => {
                        if !matches!(self.current_page, Page::Sandbox)
                            || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup
                            || !self.sandbox_state.jailbreak_ready()
                            || self.sandbox_state.animation_expanded(&self.app_state)
                        {
                            return None;
                        }

                        self.sandbox_state
                            .jailbreak_unit_view(
                                self.window_size,
                                &self.settings,
                                &self.app_state,
                                GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.sandbox_treasure, names: &self.names, bodies: self.bodies() },
                            )
                            .map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxJailbreakExport => {
                        if !matches!(self.current_page, Page::Sandbox) || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup || !self.sandbox_state.jailbreak_ready() {
                            return None;
                        }

                        self.sandbox_state.jailbreak_export_view(self.window_size).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxJailbreakFilter => {
                        if !matches!(self.current_page, Page::Sandbox) || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup || !self.sandbox_state.jailbreak_ready() {
                            return None;
                        }

                        self.sandbox_state.jailbreak_filter_view(self.window_size, &self.names).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxOrb => {
                        if !matches!(self.current_page, Page::Sandbox)
                            || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Lineup
                        {
                            return None;
                        }

                        self.sandbox_state.orb_popup_view(self.window_size, &self.names, &self.vault).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxReplayUnit => {
                        if !matches!(self.current_page, Page::Sandbox)
                            || self.app_state.sandbox.tab != crate::app::state::SandboxTab::Replay
                            || self.sandbox_state.animation_expanded(&self.app_state)
                        {
                            return None;
                        }

                        self.sandbox_state
                            .replay_unit_view(
                                self.window_size,
                                &self.settings,
                                &self.app_state,
                                GlobalContext { param: &self.param, localizable: &self.localizable, vault: &self.vault, treasure: &self.sandbox_treasure, names: &self.names, bodies: self.bodies() },
                            )
                            .map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxVersion => {
                        if !matches!(self.current_page, Page::Sandbox) {
                            return None;
                        }

                        self.sandbox_state.version_view(self.window_size).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SandboxAcknowledge => {
                        if !matches!(self.current_page, Page::Sandbox) {
                            return None;
                        }

                        self.sandbox_state.prompt_view(self.window_size, self.theme()).map(|view| view.map(Message::Sandbox))
                    }
                    ActivePopup::SettingsPem => {
                        if !matches!(self.current_page, Page::Settings) {
                            return None;
                        }

                        self.settings_state.pem_popup_view(self.window_size).map(|view| view.map(Message::Settings))
                    }
                    ActivePopup::SettingsCloud => {
                        if !matches!(self.current_page, Page::Settings) {
                            return None;
                        }

                        self.settings_state.cloud_popup_view(self.window_size).map(|view| view.map(Message::Settings))
                    }
                    ActivePopup::SettingsSource => {
                        self.settings_state.source_popup_view(self.window_size).map(|view| view.map(Message::Settings))
                    }
                    ActivePopup::SettingsProvider => {
                        self.settings_state.provider_popup_view(self.window_size, self.theme()).map(|view| view.map(Message::Settings))
                    }
                }?;

                let kind = popup.kind();

                Some((popup::order(kind), kind, view))
            })
            .collect()
    }

    fn view_sidebar_overlay(&self) -> Element<'_, Message> {
        let arrow_text = if self.sidebar_open { "▶" } else { "◀" };
        let toggle_btn = button(
            theme::centered_text(arrow_text)
                .font(fonts::MISC_SYMBOLS)
                .size(20)
                .width(Length::Fill)
                .height(Length::Fill),
        )
            .width(Length::Fixed(theme::NAV_TOGGLE_SIZE))
            .height(Length::Fixed(theme::NAV_TOGGLE_SIZE))
            .padding(0)
            .on_press(Message::ToggleSidebar)
            .style(theme::primary_button);

        let toggle_container = column![toggle_btn]
            .padding(iced::Padding {
                top: theme::NAV_TOGGLE_TOP,
                right: theme::NAV_TOGGLE_RIGHT,
                bottom: 0.0,
                left: 0.0,
            });

        let mut tabs: iced::widget::Column<'_, Message> = column![].spacing(TAB_SPACING);
        for slot in nav::sidebar(|spot| Page::listed(spot, self.settings.general.enable_nightly)) {
            let nav::Slot::Tab(entry) = slot else {
                tabs = tabs.push(container(rule::horizontal(TAB_RULE_HEIGHT)).padding([TAB_RULE_GAP, 0.0]));
                continue;
            };

            let page = entry.page;
            let is_active = self.current_page == page;
            let label: Element<'_, Message> = if page.nightly() {
                nightly_label(entry.title, TAB_TEXT_SIZE)
            } else {
                theme::button_label(entry.title).size(TAB_TEXT_SIZE).into()
            };
            let btn = button(container(label).center_y(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fixed(TAB_HEIGHT))
                .padding([0, 10])
                .on_press(Message::Navigate(page))
                .style(move |theme: &Theme, status| theme::toggle_button(theme, status, is_active));

            tabs = tabs.push(btn);
        }

        let listed = fade(|reveal| {
            let rail = scrollable::Scrollbar::new()
                .width(SIDEBAR_BAR_WIDTH)
                .scroller_width(SIDEBAR_BAR_WIDTH)
                .margin(SIDEBAR_BAR_MARGIN);

            let inset = container(tabs).padding(iced::Padding::default().right(SIDEBAR_PADDING));

            smooth_scroll(
                scrollable(inset)
                    .direction(scrollable::Direction::Vertical(rail))
                    .style(move |theme: &Theme, _| theme::fading_rail(theme, reveal.get()))
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .into()
        });

        let sidebar_panel = container(listed)
            .width(Length::Fixed(SIDEBAR_WIDTH))
            .height(Length::Fill)
            .padding(iced::Padding {
                top: SIDEBAR_PADDING,
                right: 0.0,
                bottom: SIDEBAR_PADDING,
                left: SIDEBAR_PADDING,
            })
            .style(theme::sidebar_container);

        let layer = row![toggle_container, opaque(slide(sidebar_panel, self.sidebar_open, Slide::Right))]
            .height(Length::Fill);

        container(layer)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_right(Length::Fill)
            .into()
    }

    fn check_auto_save(&mut self) {
        let saved = startup::Saved::of(self);
        let Ok(json_string) = serde_json::to_string(&saved) else { return; };

        let mut hasher = FxHasher::default();
        json_string.hash(&mut hasher);
        let current_hash = hasher.finish();

        if self.last_saved_hash != current_hash {
            trace!("Settings changed. Saving to settings.json");
            if let Err(err) = json::persist(json::config_file("settings.json"), &saved) {
                warn!("Failed to save settings.json: {}", err);
                return;
            }
            self.last_saved_hash = current_hash;
        }
    }

    fn check_auto_save_state(&mut self) {
        self.app_state.popups = popup::snapshot();

        let Ok(json_string) = serde_json::to_string(&self.app_state) else { return; };

        let mut hasher = FxHasher::default();
        json_string.hash(&mut hasher);
        let current_hash = hasher.finish();

        if self.last_saved_state_hash != current_hash {
            trace!("App state changed. Saving to state.json");
            if let Err(err) = json::persist(json::state_file("state.json"), &self.app_state) {
                warn!("Failed to save state.json: {}", err);
                return;
            }
            self.last_saved_state_hash = current_hash;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_popup_kind_is_claimed_exactly_once() {
        let mut claimed: Vec<popup::Kind> = ActivePopup::ALL.into_iter().map(ActivePopup::kind).collect();
        claimed.extend(editor::State::kinds());

        for (index, kind) in claimed.iter().enumerate() {
            assert!(!claimed[index + 1..].contains(kind), "{kind:?} is claimed by two popups");
        }

        assert_eq!(claimed.len(), popup::KIND_COUNT, "a popup kind is claimed by nobody, or a popup is missing from ActivePopup::ALL");
    }
}

#[cfg(test)]
mod boot {
    use std::mem::size_of;
    use std::thread;

    use super::HaganeApp;

    const WINDOWS_STACK: usize = 1024 * 1024;

    // Windows gives the main thread 1 MB where Linux gives 8, and the whole app state is
    // built on it before the window opens. At 520 KB it no longer fit and the app died at launch.
    #[test]
    fn the_app_state_is_built_on_a_windows_sized_stack() {
        assert!(size_of::<HaganeApp>() < WINDOWS_STACK / 8, "the app state is {} bytes", size_of::<HaganeApp>());

        let built = thread::Builder::new().stack_size(WINDOWS_STACK).spawn(|| drop(HaganeApp::default())).unwrap().join();

        assert!(built.is_ok());
    }
}

