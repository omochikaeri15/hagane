pub(crate) mod account;
mod addons;
mod backups;
mod cloud;
mod disk;
mod snapshot;
mod exceptions;
pub(crate) mod general;
mod keys;
mod pem;
pub(crate) mod source;

use iced::mouse::Interaction;
use iced::widget::{
    column, container, mouse_area, pick_list, row, rule, scrollable, text, text_input, Space, Stack,
};
use iced::{Alignment, Element, Length, Size, Task, Theme};

use foundry::common::game::region::Region;
use foundry::common::nav;
use foundry::domains::cat::files as cat_files;
use foundry::systems::treasure::Catalog;
use foundry::domains::sandbox::keybind::Bind;
use foundry::domains::sandbox::{purpose, TERMS};
use foundry::domains::settings::{lang, nightly, UnitOrder, CombatLayer, HitPositions, ContextScope, COMBAT_HEIGHT_FLOOR, COMBAT_OPACITY_CEILING, EditorMode, ReplaySource, SavedBcvName, Utf8Mode};
use foundry::domains::settings::{
    AnimSettings, CatDataSettings, ExportBehavior, FrameCount, ImportStructure, ScrubBehavior, Settings as CoreSettings,
    SidebarBehavior,
};

use crate::app::state::{AppState, SandboxState};
use crate::app::theme;
use crate::app::UpdateStatus;
use crate::widget::{combo_row, hover_hint, list_row, smooth_scroll, toggle_row};

const SECTION_SPACING: f32 = 20.0;
const NOTICE_HINT: &str = "Pop-up state is already default and can not be reset";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BannerForm(usize);

impl std::fmt::Display for BannerForm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(cat_files::form_name(self.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    General,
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
    Animation,
    AddOns,
    About,
}

impl Tab {
    const fn of(spot: nav::Page) -> Option<Self> {
        match spot {
            nav::Page::Sandbox => Some(Self::Sandbox),
            nav::Page::Cats => Some(Self::Cats),
            nav::Page::Enemies => Some(Self::Enemies),
            nav::Page::Stages => Some(Self::Stages),
            nav::Page::Seedtrack => Some(Self::Seedtrack),
            nav::Page::Mods => Some(Self::Mods),
            nav::Page::Studio => Some(Self::Studio),
            nav::Page::Utilities => Some(Self::Utilities),
            nav::Page::Import => Some(Self::Import),
            nav::Page::Files => Some(Self::Files),
            nav::Page::Mining => Some(Self::Mining),
            nav::Page::Home | nav::Page::Prototype | nav::Page::Manual | nav::Page::Settings => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    TabSelected(Tab),
    General(general::Message),
    PreferredBannerSelected(usize),
    SandboxBannerSelected(usize),
    ReplaySourceSelected(ReplaySource),
    ToggleDisableReplays(bool),
    ToggleAutoSaveBcv(bool),
    SavedBcvNameSelected(SavedBcvName),
    KeyCapture(Bind),
    KeyCaptured(String),
    KeysReset,
    ResetAgreement,
    ResetPurpose,
    ToggleInvalidCats(bool),
    ToggleExpandSpirit(bool),
    DefaultLevelChanged(String),
    ToggleAutoLevel(bool),
    ToggleBumpUltra(bool),
    ToggleInvalidEnemies(bool),
    ToggleAutoFaults(bool),
    ScrubBehaviorSelected(ScrubBehavior),
    SidebarBehaviorSelected(SidebarBehavior),
    ToggleInvalidStages(bool),
    UnitOrderSelected(UnitOrder),
    ExportBehaviorSelected(ExportBehavior),
    ToggleForceNames(bool),
    ToggleKeyValidation(bool),
    ToggleIgnoreModifiedApp(bool),
    ImportStructureSelected(ImportStructure),
    FrameCountSelected(FrameCount),
    StudioFrameCountSelected(FrameCount),
    Keys(keys::Message),
    OpenKeysPopup,
    Account(account::Message),
    OpenAccount,
    Exceptions(exceptions::Message),
    Disk(disk::Message),
    Backups(backups::Message),
    Snapshot(snapshot::Message),
    Pem(pem::Message),
    Cloud(cloud::Message),
    Source(source::Message),
    Addons(addons::Message),
    ToggleUnlockGameMount(bool),
    Utf8ModeSelected(Utf8Mode),
    ContextScopeSelected(ContextScope),
    EditorModeSelected(EditorMode),
    ToggleAutoCamera(bool),
    ShowcaseWalkChanged(String),
    ShowcaseIdleChanged(String),
    ShowcaseKbChanged(String),
    CombatFadeChanged(String),
    CombatHeightChanged(String),
    CombatOffsetChanged(String),
    CombatOpacityChanged(String),
    ToggleCombatLayer(CombatLayer, bool),
    HitPositionsSelected(HitPositions),
}

pub struct State {
    pub active_tab: Tab,

    pub default_cat_level_buffer: String,
    pub showcase_walk_buffer: String,
    pub showcase_idle_buffer: String,
    pub showcase_kb_buffer: String,
    pub combat_fade_buffer: String,
    pub combat_height_buffer: String,
    pub combat_offset_buffer: String,
    pub combat_opacity_buffer: String,

    capturing: Option<Bind>,
    terms_hash: String,
    purpose_hash: String,
    general: general::State,
    keys: keys::State,
    account: account::State,
    exceptions: exceptions::State,
    pem: pem::State,
    cloud: cloud::State,
    addons: addons::State,
    disk: disk::State,
    backups: backups::State,
    snapshot: snapshot::State,
    source: source::State,
    barred: bool,
}

const LICENSES: &str = concat!(
    "========================================================================\nHAGANE\n========================================================================\n",
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSE")),
    "\n",
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../foundry/assets/licenses.txt")),
);
const KEY_PROMPT: &str = "Press a key...";
const KEY_UNBOUND: &str = "Unbound";
const KEY_LABEL_WIDTH: f32 = 230.0;
const KEY_BUTTON_WIDTH: f32 = 140.0;

fn key_label(name: &str) -> String {
    match name {
        " " => "Space".to_owned(),
        single if single.chars().count() == 1 => single.to_uppercase(),
        named => named.to_owned(),
    }
}

fn captured_key(event: iced::Event, _status: iced::event::Status, _window: iced::window::Id) -> Option<Message> {
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, repeat: false, .. }) = event else {
        return None;
    };

    crate::domains::sandbox::key_name(&key).map(Message::KeyCaptured)
}

impl Default for State {
    fn default() -> Self {
        Self {
            active_tab: Tab::General,
            default_cat_level_buffer: String::new(),
            showcase_walk_buffer: String::new(),
            showcase_idle_buffer: String::new(),
            showcase_kb_buffer: String::new(),
            combat_fade_buffer: String::new(),
            combat_height_buffer: String::new(),
            combat_offset_buffer: String::new(),
            combat_opacity_buffer: String::new(),
            capturing: None,
            terms_hash: TERMS.agreement(),
            purpose_hash: purpose::agreement(),
            general: general::State::default(),
            keys: keys::State::default(),
            account: account::State::default(),
            exceptions: exceptions::State::default(),
            pem: pem::State::default(),
            cloud: cloud::State::default(),
            addons: addons::State::default(),
            disk: disk::State::default(),
            backups: backups::State::default(),
            snapshot: snapshot::State::default(),
            source: source::State::default(),
            barred: false,
        }
    }
}

impl State {
    pub fn update(&mut self, message: Message, core_settings: &mut CoreSettings, app_state: &mut AppState) -> Task<Message> {
        match message {
            Message::KeyCapture(bind) => {
                self.capturing = (self.capturing != Some(bind)).then_some(bind);

                Task::none()
            }
            Message::KeyCaptured(name) => {
                if let Some(bind) = self.capturing.take() {
                    core_settings.sandbox.keys.set(bind, &name);
                }

                Task::none()
            }
            Message::KeysReset => {
                self.capturing = None;
                core_settings.sandbox.keys.reset();

                Task::none()
            }
            Message::ResetAgreement => {
                app_state.sandbox.agreement.clear();

                Task::none()
            }
            Message::ResetPurpose => {
                app_state.sandbox.purpose.clear();

                Task::none()
            }
            Message::TabSelected(tab) => {
                self.capturing = None;
                self.active_tab = tab;
                match tab {
                    Tab::General => {
                        lang::ensure_complete_list(&mut core_settings.general.language_priority);
                        nightly::settle(&mut core_settings.general.enable_nightly);
                    }
                    Tab::Cats => self.default_cat_level_buffer = shown(core_settings.cat_data.default_level, CatDataSettings::default().default_level),
                    Tab::Files => return self.disk.update(disk::Message::Refresh).map(Message::Disk),
                    Tab::Mining => {
                        return self.snapshot.update(snapshot::Message::Refresh).map(Message::Snapshot);
                    }
                    Tab::Animation => {
                        self.showcase_walk_buffer = shown(core_settings.animation.default_showcase_walk, AnimSettings::default().default_showcase_walk);
                        self.showcase_idle_buffer = shown(core_settings.animation.default_showcase_idle, AnimSettings::default().default_showcase_idle);
                        self.showcase_kb_buffer = shown(core_settings.animation.default_showcase_kb, AnimSettings::default().default_showcase_kb);
                        self.combat_fade_buffer = shown(core_settings.animation.combat_hit_fade, AnimSettings::default().combat_hit_fade);
                        self.combat_height_buffer = shown(core_settings.animation.combat_height, AnimSettings::default().combat_height);
                        self.combat_offset_buffer = shown(core_settings.animation.combat_offset, AnimSettings::default().combat_offset);
                        self.combat_opacity_buffer = shown(core_settings.animation.combat_opacity, AnimSettings::default().combat_opacity);
                    }
                    _ => {}
                }
                Task::none()
            }

            Message::General(msg) => self.general.update(msg, core_settings).map(Message::General),

            Message::PreferredBannerSelected(val) => {
                core_settings.cat_data.preferred_banner_form = val;
                Task::none()
            }
            Message::SandboxBannerSelected(val) => {
                core_settings.sandbox.banner_form = val;
                Task::none()
            }
            Message::ReplaySourceSelected(source) => {
                core_settings.sandbox.replay_source = source;
                Task::none()
            }
            Message::ToggleDisableReplays(val) => {
                core_settings.sandbox.disable_replays = val;
                Task::none()
            }
            Message::ToggleAutoSaveBcv(val) => {
                core_settings.sandbox.auto_save_bcv = val;
                Task::none()
            }
            Message::SavedBcvNameSelected(naming) => {
                core_settings.sandbox.saved_bcv_name = naming;
                Task::none()
            }
            Message::ToggleInvalidCats(val) => {
                core_settings.cat_data.show_invalid_cats = val;
                Task::none()
            }
            Message::ToggleExpandSpirit(val) => {
                core_settings.cat_data.expand_spirit_details = val;
                Task::none()
            }
            Message::DefaultLevelChanged(val) => {
                self.default_cat_level_buffer = val.clone();
                if let Some(held) = overridden(&self.default_cat_level_buffer, CatDataSettings::default().default_level) {
                    core_settings.cat_data.default_level = held;
                }
                Task::none()
            }
            Message::ToggleAutoLevel(val) => {
                core_settings.cat_data.auto_level_calculations = val;
                Task::none()
            }
            Message::ToggleBumpUltra(val) => {
                core_settings.cat_data.bump_ultra_60 = val;
                Task::none()
            }

            Message::ToggleAutoFaults(val) => {
                core_settings.studio.auto_faults = val;
                Task::none()
            }

            Message::ScrubBehaviorSelected(val) => {
                core_settings.studio.scrub = val;
                Task::none()
            }
            Message::ToggleInvalidEnemies(val) => {
                core_settings.enemy_data.show_invalid_enemies = val;
                Task::none()
            }

            Message::FrameCountSelected(val) => {
                core_settings.utilities.frame_count = val;
                Task::none()
            }

            Message::StudioFrameCountSelected(val) => {
                core_settings.studio.frame_count = val;
                Task::none()
            }

            Message::SidebarBehaviorSelected(val) => {
                core_settings.stages.sidebar_behavior = val;
                Task::none()
            }
            Message::ToggleInvalidStages(val) => {
                core_settings.stages.show_invalid_stages = val;
                Task::none()
            }

            Message::UnitOrderSelected(val) => {
                core_settings.seedtrack.unit_order = val;
                Task::none()
            }

            Message::ExportBehaviorSelected(val) => {
                core_settings.mods.export_behavior = val;
                Task::none()
            }
            Message::ToggleForceNames(val) => {
                core_settings.mods.force_name_fallbacks = val;
                Task::none()
            }
            Message::Pem(msg) => self.pem.update(msg).map(Message::Pem),
            Message::Cloud(msg) => self.cloud.update(msg).map(Message::Cloud),
            Message::Source(msg) => self.source.update(msg, core_settings, &mut app_state.source).map(Message::Source),

            Message::ToggleKeyValidation(val) => {
                core_settings.game_data.enforce_key_validation = val;
                Task::none()
            }
            Message::ToggleIgnoreModifiedApp(val) => {
                core_settings.game_data.ignore_modified_app = val;
                Task::none()
            }
            Message::ImportStructureSelected(structure) => {
                core_settings.game_data.import_structure = structure;
                Task::none()
            }
            Message::Keys(msg) => self.keys.update(msg).map(Message::Keys),
            Message::OpenKeysPopup => self.keys.update(keys::Message::Open).map(Message::Keys),
            Message::Account(msg) => self.account.update(msg).map(Message::Account),
            Message::OpenAccount => Task::none(),
            Message::Exceptions(msg) => self.exceptions.update(msg).map(Message::Exceptions),
            Message::Disk(disk::Message::OpenBackups) => self.backups.update(backups::Message::Open).map(Message::Backups),
            Message::Backups(msg) => self.backups.update(msg).map(Message::Backups),
            Message::Disk(msg) => {
                if matches!(msg, disk::Message::DeleteFinished(disk::Target::Game)) {
                    core_settings.files.source_stamp = None;
                }

                self.disk.update(msg).map(Message::Disk)
            }
            Message::Snapshot(msg) => self.snapshot.update(msg).map(Message::Snapshot),

            Message::Addons(msg) => self.addons.update(msg).map(Message::Addons),

            Message::Utf8ModeSelected(mode) => {
                core_settings.files.utf8_mode = mode;
                Task::none()
            }
            Message::ContextScopeSelected(scope) => {
                core_settings.files.context_scope = scope;
                Task::none()
            }
            Message::EditorModeSelected(mode) => {
                core_settings.files.editor_mode = mode;
                Task::none()
            }
            Message::ToggleUnlockGameMount(val) => {
                core_settings.files.unlock_game_mount = val && !self.barred;
                Task::none()
            }
            Message::ToggleAutoCamera(val) => {
                core_settings.animation.auto_set_camera_region = val;
                Task::none()
            }
            Message::ShowcaseWalkChanged(val) => {
                self.showcase_walk_buffer = val.clone();
                if let Some(held) = overridden(&self.showcase_walk_buffer, AnimSettings::default().default_showcase_walk) {
                    core_settings.animation.default_showcase_walk = held;
                }
                Task::none()
            }
            Message::ShowcaseIdleChanged(val) => {
                self.showcase_idle_buffer = val.clone();
                if let Some(held) = overridden(&self.showcase_idle_buffer, AnimSettings::default().default_showcase_idle) {
                    core_settings.animation.default_showcase_idle = held;
                }
                Task::none()
            }
            Message::ShowcaseKbChanged(val) => {
                self.showcase_kb_buffer = val.clone();
                if let Some(held) = overridden(&self.showcase_kb_buffer, AnimSettings::default().default_showcase_kb) {
                    core_settings.animation.default_showcase_kb = held;
                }
                Task::none()
            }
            Message::CombatFadeChanged(val) => {
                self.combat_fade_buffer = digits(&val);
                if let Some(held) = overridden(&self.combat_fade_buffer, AnimSettings::default().combat_hit_fade) {
                    core_settings.animation.combat_hit_fade = held;
                }
                Task::none()
            }
            Message::CombatHeightChanged(val) => {
                self.combat_height_buffer = digits(&val);
                if let Some(held) = overridden(&self.combat_height_buffer, AnimSettings::default().combat_height) {
                    core_settings.animation.combat_height = held.max(COMBAT_HEIGHT_FLOOR);
                }
                Task::none()
            }
            Message::CombatOffsetChanged(val) => {
                self.combat_offset_buffer = signed(&val);
                if let Some(held) = overridden(&self.combat_offset_buffer, AnimSettings::default().combat_offset) {
                    core_settings.animation.combat_offset = held;
                }
                Task::none()
            }
            Message::CombatOpacityChanged(val) => {
                self.combat_opacity_buffer = digits(&val);
                if let Some(held) = overridden(&self.combat_opacity_buffer, AnimSettings::default().combat_opacity) {
                    core_settings.animation.combat_opacity = held.min(COMBAT_OPACITY_CEILING);
                }
                Task::none()
            }
            Message::HitPositionsSelected(positions) => {
                core_settings.animation.combat_hit_positions = positions;
                Task::none()
            }
            Message::ToggleCombatLayer(layer, shown) => {
                core_settings.animation.set_combat_layer(layer, shown);
                Task::none()
            }
        }
    }

    pub fn take_language_change(&mut self) -> bool {
        self.general.take_language_change()
    }

    pub(crate) fn set_graphics(&mut self, report: crate::app::graphics::Report) {
        self.general.set_graphics(report);
    }

    pub(crate) fn set_backends(&mut self, available: Vec<foundry::domains::settings::GraphicsBackend>) {
        self.general.set_backends(available);
    }

    pub fn keys_popup_open(&self) -> bool {
        self.keys.is_open
    }

    pub(crate) fn bar(&mut self, barred: bool) {
        self.barred = barred;
    }

    pub fn open_account(&mut self, creatable: bool, region: Region) {
        self.account.open(creatable, region);
    }

    pub fn account_popup_open(&self) -> bool {
        self.account.is_open
    }

    pub fn account_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.account.is_open.then(|| self.account.view(window).map(Message::Account))
    }

    pub fn exceptions_popup_open(&self) -> bool {
        self.exceptions.is_open
    }

    pub fn backups_popup_open(&self) -> bool {
        self.backups.is_open
    }

    pub fn backups_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.backups.is_open.then(|| self.backups.view(window).map(Message::Backups))
    }

    pub fn take_restored(&mut self) -> Option<String> {
        self.backups.take_restored()
    }

    pub fn pem_popup_open(&self) -> bool {
        self.pem.is_open
    }

    pub fn cloud_popup_open(&self) -> bool {
        self.cloud.is_open
    }

    pub fn source_popup_open(&self) -> bool {
        self.source.popup_open()
    }

    pub fn provider_popup_open(&self) -> bool {
        self.source.terms_open()
    }

    pub fn take_source_refresh(&mut self) -> bool {
        self.source.take_refresh()
    }

    pub fn keys_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.keys.is_open.then(|| self.keys.view(window).map(Message::Keys))
    }

    pub fn exceptions_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.exceptions.is_open.then(|| self.exceptions.view(window).map(Message::Exceptions))
    }

    pub fn pem_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.pem.is_open.then(|| self.pem.view(window).map(Message::Pem))
    }

    pub fn cloud_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.cloud.is_open.then(|| self.cloud.view(window).map(Message::Cloud))
    }

    pub fn source_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.source.popup_view(window).map(|view| view.map(Message::Source))
    }

    pub fn provider_popup_view(&self, window: Size, ui_theme: Theme) -> Option<Element<'_, Message>> {
        self.source.terms_view(window, ui_theme).map(|view| view.map(Message::Source))
    }

    pub(crate) fn view<'a>(&'a self, core_settings: &'a CoreSettings, sandbox: &'a SandboxState, updater_status: &'a UpdateStatus, catalog: &'a Catalog) -> Element<'a, Message> {
        let tab_area: Element<'a, Message> = if self.active_tab == Tab::About {
            container(self.view_about()).width(Length::Fill).height(Length::Fill).padding(15).into()
        } else {
            smooth_scroll(
                scrollable(container(self.view_tab_content(core_settings, sandbox, updater_status, catalog)).padding(15))
                    .width(Length::Fill)
                    .height(Length::Fill)
            ).into()
        };

        let main_content = row![self.view_sidebar(), tab_area].height(Length::Fill);

        let mut layers: Vec<Element<'a, Message>> = vec![main_content.into()];

        layers.extend(self.general.system_toasts(core_settings, self.active_tab == Tab::General));

        if self.active_tab == Tab::General && self.general.is_dragging() {
            layers.push(
                mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                    .interaction(Interaction::Grabbing)
                    .on_move(|point| Message::General(general::Message::LanguageDragMove(point)))
                    .on_release(Message::General(general::Message::LanguageDragEnd))
                    .into()
            );
        }

        Stack::with_children(layers).into()
    }

    fn view_sidebar<'a>(&'a self) -> Element<'a, Message> {
        const SIDEBAR_WIDTH: f32 = 110.0;

        let tabs = [(Tab::General, "General")]
            .into_iter()
            .chain(nav::pages(Tab::of).into_iter().map(|entry| (entry.page, entry.title)))
            .chain([(Tab::Animation, "Animation"), (Tab::AddOns, "Add-Ons"), (Tab::About, "About")]);

        let mut tab_list = column![].spacing(4);

        for (tab_enum, label) in tabs {
            let is_active = self.active_tab == tab_enum;
            let row_content = container(theme::button_label(label).size(14)).padding([8, 12]).width(Length::Fill);

            tab_list = tab_list.push(list_row(row_content, is_active, true, Length::Fill, Message::TabSelected(tab_enum)));
        }

        container(smooth_scroll(scrollable(tab_list).width(Length::Fill).height(Length::Fill)))
            .width(Length::Fixed(SIDEBAR_WIDTH))
            .height(Length::Fill)
            .padding(8)
            .style(theme::list_panel_container)
            .into()
    }

    fn view_tab_content<'a>(&'a self, core_settings: &'a CoreSettings, sandbox: &'a SandboxState, updater_status: &'a UpdateStatus, catalog: &'a Catalog) -> Element<'a, Message> {
        match self.active_tab {
            Tab::General => column![
                header_section(text("Keys & IV").size(24), self.view_keys(core_settings)),
                self.general.view(core_settings, updater_status, catalog).map(Message::General),
            ].spacing(SECTION_SPACING).into(),
            Tab::Sandbox => self.view_sandbox(core_settings, sandbox),
            Tab::Cats => self.view_cats(core_settings),
            Tab::Enemies => self.view_enemies(core_settings),
            Tab::Stages => self.view_stages(core_settings),
            Tab::Seedtrack => Self::view_seedtrack(core_settings),
            Tab::Mods => self.view_mods(core_settings),
            Tab::Files => self.view_files(core_settings),
            Tab::Import => self.view_import(core_settings),
            Tab::Mining => self.view_mining(),
            Tab::Studio => Self::view_studio(core_settings),
            Tab::Utilities => self.view_utilities(core_settings),
            Tab::Animation => self.view_animation(core_settings),
            Tab::AddOns => self.addons.view().map(Message::Addons),
            Tab::About => self.view_about(),
        }
    }

    pub fn subscription(&self) -> iced::Subscription<Message> {
        if self.capturing.is_none() {
            return iced::Subscription::none();
        }

        iced::event::listen_with(captured_key)
    }

    fn view_sandbox<'a>(&'a self, core_settings: &'a CoreSettings, sandbox: &'a SandboxState) -> Element<'a, Message> {
        let banner_options: Vec<BannerForm> = (0..cat_files::FORM_COUNT).map(BannerForm).collect();

        let list_content = row![
            text("Lineup Banner Form"),
            pick_list(
                banner_options,
                Some(BannerForm(core_settings.sandbox.banner_form)),
                |form| Message::SandboxBannerSelected(form.0),
            ).style(theme::combo_box).menu_style(theme::combo_box_menu),
        ].spacing(10).align_y(Alignment::Center);

        let mut binds = column![
            theme::sized_button("Set to Default", theme::STATUS_BUTTON_WIDTH, theme::danger_button).on_press(Message::KeysReset),
        ].spacing(10);

        for bind in Bind::ALL {
            let held = core_settings.sandbox.keys.key(bind);
            let shown = match (self.capturing == Some(bind), held.is_empty()) {
                (true, _) => KEY_PROMPT.to_owned(),
                (false, true) => KEY_UNBOUND.to_owned(),
                (false, false) => key_label(held),
            };
            let listening = self.capturing == Some(bind);
            let style = move |theme: &iced::Theme, status| if listening { theme::success_button(theme, status) } else { theme::neutral_button(theme, status) };

            binds = binds.push(
                row![
                    text(bind.label()).width(Length::Fixed(KEY_LABEL_WIDTH)),
                    theme::sized_button(shown, KEY_BUTTON_WIDTH, style).on_press(Message::KeyCapture(bind)),
                ].spacing(10).align_y(Alignment::Center),
            );
        }

        column![
            header_section(text("Lineup List").size(24), list_content),
            header_section(
                text("Replay").size(24),
                column![
                    combo_row(
                        "Replay Source",
                        "Hybrid plays a replay with the game files it was recorded with and your own files for anything it did not keep, BCV uses the recorded files only, VFS uses your own game files only",
                        ReplaySource::ALL,
                        Some(core_settings.sandbox.replay_source),
                        Some(Message::ReplaySourceSelected),
                    ),
                    combo_row(
                        "Saved BCV Name",
                        "The automatic naming convention of saved BCV files",
                        SavedBcvName::ALL,
                        Some(core_settings.sandbox.saved_bcv_name),
                        Some(Message::SavedBcvNameSelected),
                    ),
                    hover_hint(
                        toggle_row(core_settings.sandbox.disable_replays, text("Disable Replays"), Some(Message::ToggleDisableReplays)),
                        "Disables the replay set-up path\nMay improve battle start speeds",
                    ),
                    hover_hint(
                        toggle_row(core_settings.sandbox.auto_save_bcv, text("Auto-Save BCV"), Some(Message::ToggleAutoSaveBcv)),
                        "Automatically saves the BCV file of every battle to disk during the exit sequence",
                    ),
                ].spacing(10),
            ),
            header_section(
                text("Notices").size(24),
                column![
                    notice_button(sandbox.agreement == self.terms_hash, "Reset Agreement", "Active Agreement", Message::ResetAgreement),
                    notice_button(sandbox.purpose == self.purpose_hash, "Reset Intended Use", "Active Intended Use", Message::ResetPurpose),
                ].spacing(10),
            ),
            header_section(text("Keybinds").size(24), binds),
        ].spacing(20).into()
    }

    fn view_cats<'a>(&'a self, core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let banner_options: Vec<BannerForm> = (0..cat_files::FORM_COUNT).map(BannerForm).collect();

        let list_content = column![
            row![
                text("Preferred Banner Form"),
                pick_list(
                    banner_options,
                    Some(BannerForm(core_settings.cat_data.preferred_banner_form)),
                    |form| Message::PreferredBannerSelected(form.0),
                ).style(theme::combo_box).menu_style(theme::combo_box_menu),
            ].spacing(10).align_y(Alignment::Center),

            toggle_row(core_settings.cat_data.show_invalid_cats, text("Show Invalid Cats"), Some(Message::ToggleInvalidCats)),
        ].spacing(10);

        let ability_content = toggle_row(core_settings.cat_data.expand_spirit_details, text("Expand Spirit Details by Default"), Some(Message::ToggleExpandSpirit));

        let level_content = column![
            row![
                text("Default Level"),
                text_input(&CatDataSettings::default().default_level.to_string(), &self.default_cat_level_buffer)
                    .on_input_maybe((!core_settings.cat_data.auto_level_calculations).then_some(Message::DefaultLevelChanged))
                    .width(Length::Fixed(60.0))
                    .style(theme::rounded_input),
            ].spacing(10).align_y(Alignment::Center),

            hover_hint(
                toggle_row(core_settings.cat_data.auto_level_calculations, text("Auto Level Calculations"), Some(Message::ToggleAutoLevel)),
                "Automatically calculates the max reasonable level for a unit based on their level caps",
            ),

            hover_hint(
                toggle_row(core_settings.cat_data.bump_ultra_60, text("Lv60 For Ultra"), Some(Message::ToggleBumpUltra)),
                "Automatically bumps the level to 60 (if not higher already) when an Ultra Form or Ultra Talent is selected",
            ),
        ].spacing(10);

        column![
            header_section(text("Cat List").size(24), list_content),
            header_section(text("Ability Display").size(24), ability_content),
            header_section(text("Level Display").size(24), level_content),
        ].spacing(SECTION_SPACING).into()
    }

    fn view_enemies<'a>(&'a self, core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let list_content = toggle_row(core_settings.enemy_data.show_invalid_enemies, text("Show Invalid Enemies"), Some(Message::ToggleInvalidEnemies));

        column![
            header_section(text("Enemy List").size(24), list_content),
        ].spacing(SECTION_SPACING).into()
    }

    fn view_stages<'a>(&'a self, core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let sidebar_options = vec!["Cover", "Push"];
        let current_sidebar = match core_settings.stages.sidebar_behavior {
            SidebarBehavior::Cover => "Cover",
            SidebarBehavior::Push => "Push",
        };

        let list_content = column![
            row![
                text("Sidebar Behavior"),
                pick_list(
                    sidebar_options,
                    Some(current_sidebar),
                    |val| {
                        let behavior = match val {
                            "Cover" => SidebarBehavior::Cover,
                            _ => SidebarBehavior::Push,
                        };
                        Message::SidebarBehaviorSelected(behavior)
                    }
                ).style(theme::combo_box).menu_style(theme::combo_box_menu),
            ].spacing(10).align_y(Alignment::Center),

            toggle_row(core_settings.stages.show_invalid_stages, text("Show Invalid Stages"), Some(Message::ToggleInvalidStages)),
        ].spacing(10);

        column![
            header_section(text("Stage List").size(24), list_content),
        ].spacing(SECTION_SPACING).into()
    }

    fn view_seedtrack<'a>(core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let account_content = column![
            hover_hint(
                theme::sized_button("Manage Account", theme::MANAGE_BUTTON_WIDTH, theme::primary_button).on_press(Message::OpenAccount),
                "The game account Seedtrack signs in with to read banner rates and dates\nStored only on this device",
            ),
        ].spacing(10);

        let owned_content = row![
            text("Unit Order"),
            pick_list(&UnitOrder::ALL[..], Some(core_settings.seedtrack.unit_order), Message::UnitOrderSelected).style(theme::combo_box).menu_style(theme::combo_box_menu),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        column![header_section(text("Account").size(24), account_content), header_section(text("Owned").size(24), owned_content)].spacing(SECTION_SPACING).into()
    }

    fn view_mods<'a>(&'a self, core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let export_options = vec!["Automatic", "Create", "Update"];
        let current_export = match core_settings.mods.export_behavior {
            ExportBehavior::Automatic => "Automatic",
            ExportBehavior::Create => "Create",
            ExportBehavior::Update => "Update",
        };

        let export_content = column![
            theme::sized_button("Manage PEM", theme::MANAGE_BUTTON_WIDTH, theme::primary_button).on_press(Message::Pem(pem::Message::Open)),
            theme::sized_button("Manage Cloud", theme::MANAGE_BUTTON_WIDTH, theme::primary_button).on_press(Message::Cloud(cloud::Message::Open)),
            row![
                hover_hint(
                    text("Export Behavior"),
                    "Determines whether to scan and automatically choose, always create a new APK, or always overwrite the input APK.",
                ),
                pick_list(
                    export_options,
                    Some(current_export),
                    |val| {
                        let behavior = match val {
                            "Automatic" => ExportBehavior::Automatic,
                            "Create" => ExportBehavior::Create,
                            _ => ExportBehavior::Update,
                        };
                        Message::ExportBehaviorSelected(behavior)
                    }
                ).style(theme::combo_box).menu_style(theme::combo_box_menu),
            ].spacing(10).align_y(Alignment::Center),
        ].spacing(10);

        let behavior_content = hover_hint(
            toggle_row(core_settings.mods.force_name_fallbacks, text("Force Name Fallbacks"), Some(Message::ToggleForceNames)),
            "Names abilities, traits and cannons with the app's own English words even while a mod is enabled\nWithout a mod they are always used, so a dictionary that a game update moved cannot mislabel\nanything while datamining. A language other than English, Base or None always reads the game files",
        );

        column![
            header_section(text("Export").size(24), export_content),
            header_section(text("Behavior").size(24), behavior_content),
        ].spacing(SECTION_SPACING).into()
    }

    fn view_keys<'a>(&'a self, core_settings: &'a CoreSettings) -> Element<'a, Message> {
        column![
            theme::sized_button("Manage Keys", theme::MANAGE_BUTTON_WIDTH, theme::primary_button).on_press(Message::Keys(keys::Message::Open)),
            hover_hint(
                toggle_row(core_settings.game_data.enforce_key_validation, text("Enforce Key Validation"), Some(Message::ToggleKeyValidation)),
                "Prevents decryption/encryption if the cryptographic keys don't match the known official file hashes\nTurn this off only if the game keys have changed and you haven't updated Hagane yet",
            ),
        ].spacing(10).into()
    }

    fn view_import<'a>(&'a self, core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let management_content = column![
            theme::sized_button("Manage Exceptions", theme::MANAGE_BUTTON_WIDTH, theme::primary_button).on_press(Message::Exceptions(exceptions::Message::Open)),

            hover_hint(
                row![
                    text("Import Structure"),
                    pick_list(
                        ImportStructure::ALL,
                        Some(core_settings.game_data.import_structure),
                        Message::ImportStructureSelected,
                    ).style(theme::combo_box).menu_style(theme::combo_box_menu),
                ].spacing(10).align_y(Alignment::Center),
                core_settings.game_data.import_structure.hint(),
            ),

            hover_hint(
                toggle_row(core_settings.game_data.ignore_modified_app, text("Ignore Modified App"), Some(Message::ToggleIgnoreModifiedApp)),
                "Imports modded versions of the app with Vanilla package names as if they are Vanilla intalls, bypassing the import refusal",
            ),
        ].spacing(10);

        header_section(text("Management").size(24), management_content)
    }

    fn view_mining(&self) -> Element<'_, Message> {
        header_section(text("Snapshot").size(24), self.snapshot.view().map(Message::Snapshot))
    }

    fn view_files<'a>(&'a self, core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let mount_row = hover_hint(
            toggle_row(
                core_settings.files.unlock_game_mount,
                text("Unlock \"game\" Mount"),
                Some(Message::ToggleUnlockGameMount),
            ),
            "Allows editing vanilla game files in place\nPrefer creating a Mod so the original data stays intact",
        );

        let utf8_mode = core_settings.files.utf8_mode;

        let utf8_mode_row = combo_row(
            "UTF-8 Mode",
            utf8_mode.hint(),
            Utf8Mode::ALL,
            Some(utf8_mode),
            Some(Message::Utf8ModeSelected),
        );

        let scope = core_settings.files.context_scope;

        let scope_row = combo_row(
            "Context Scope",
            scope.hint(),
            ContextScope::ALL,
            Some(scope),
            Some(Message::ContextScopeSelected),
        );

        let editor_mode = core_settings.files.editor_mode;

        let editor_mode_row = combo_row(
            "Editor Mode",
            editor_mode.hint(),
            EditorMode::ALL,
            Some(editor_mode),
            Some(Message::EditorModeSelected),
        );

        column![
            header_section(text("Disk").size(24), self.disk.view().map(Message::Disk)),
            header_section(text("Source").size(24), self.source.view(&core_settings.files).map(Message::Source)),
            header_section(text("Viewer").size(24), utf8_mode_row),
            header_section(text("Editor").size(24), column![scope_row, editor_mode_row, mount_row].spacing(10)),
        ].spacing(SECTION_SPACING).into()
    }

    fn view_studio<'a>(core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let frames = frame_count_row(core_settings.studio.frame_count, Message::StudioFrameCountSelected);

        let information = hover_hint(
            toggle_row(
                core_settings.studio.auto_faults,
                text("Auto Set Fault"),
                Some(Message::ToggleAutoFaults),
            ),
            "Studio checks a rig against the side it is installed on, picked under Option page 2\nTurn this on to have opening a cat or an enemy pick that side for you, rather than leaving it where you set it",
        );

        let timeline = hover_hint(
            row![
                text("Scrub Behavior"),
                pick_list(
                    ScrubBehavior::ALL,
                    Some(core_settings.studio.scrub),
                    Message::ScrubBehaviorSelected,
                )
                .style(theme::combo_box)
                .menu_style(theme::combo_box_menu),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            "Pause stops playback when the playhead is clicked to a new frame\nRetain leaves it playing, carrying on from where it landed",
        );

        column![
            header_section(text("Animation").size(24), column![frames, information].spacing(10)),
            header_section(text("Timeline").size(24), timeline),
        ]
        .spacing(SECTION_SPACING)
        .into()
    }

    fn view_utilities<'a>(&'a self, core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let animation_content = frame_count_row(core_settings.utilities.frame_count, Message::FrameCountSelected);

        column![header_section(text("Animation").size(24), animation_content)]
            .spacing(SECTION_SPACING)
            .into()
    }

    fn view_animation<'a>(&'a self, core_settings: &'a CoreSettings) -> Element<'a, Message> {
        let exporter_content = column![
            hover_hint(
                toggle_row(core_settings.animation.auto_set_camera_region, text("Auto-Set Camera Region"), Some(Message::ToggleAutoCamera)),
                "Automatically calculates a Units tight bounding box when exporting\nThis setting may cause lag spikes on some devices",
            ),
        ].spacing(10);

        let showcase_content = column![
            row![text("Walk Frames"), text_input(&AnimSettings::default().default_showcase_walk.to_string(), &self.showcase_walk_buffer).on_input(Message::ShowcaseWalkChanged).width(Length::Fixed(60.0)).style(theme::rounded_input)].spacing(10).align_y(Alignment::Center),
            row![text("Idle Frames"), text_input(&AnimSettings::default().default_showcase_idle.to_string(), &self.showcase_idle_buffer).on_input(Message::ShowcaseIdleChanged).width(Length::Fixed(60.0)).style(theme::rounded_input)].spacing(10).align_y(Alignment::Center),
            row![text("KB Frames"), text_input(&AnimSettings::default().default_showcase_kb.to_string(), &self.showcase_kb_buffer).on_input(Message::ShowcaseKbChanged).width(Length::Fixed(60.0)).style(theme::rounded_input)].spacing(10).align_y(Alignment::Center),
        ].spacing(10);

        let positions = core_settings.animation.combat_hit_positions;

        let mut combat_content = column![
            combo_row(
                "Hit Positions",
                positions.hint(),
                HitPositions::ALL,
                Some(positions),
                Some(Message::HitPositionsSelected),
            ),
            hover_hint(
                row![text("Hit Fade"), text_input(&AnimSettings::default().combat_hit_fade.to_string(), &self.combat_fade_buffer).on_input(Message::CombatFadeChanged).width(Length::Fixed(60.0)).style(theme::rounded_input)].spacing(10).align_y(Alignment::Center),
                "How many frames a hit box stays lit after its hit lands",
            ),
            hover_hint(
                row![text("System Height"), text_input(&AnimSettings::default().combat_height.to_string(), &self.combat_height_buffer).on_input(Message::CombatHeightChanged).width(Length::Fixed(60.0)).style(theme::rounded_input)].spacing(10).align_y(Alignment::Center),
                "How tall the boxes under the unit may grow, 3 at the least",
            ),
            hover_hint(
                row![text("System Offset"), text_input(&AnimSettings::default().combat_offset.to_string(), &self.combat_offset_buffer).on_input(Message::CombatOffsetChanged).width(Length::Fixed(60.0)).style(theme::rounded_input)].spacing(10).align_y(Alignment::Center),
                "Moves the boxes up from the ground by this much, or down when negative",
            ),
            hover_hint(
                row![text("Fill Opacity"), text_input(&AnimSettings::default().combat_opacity.to_string(), &self.combat_opacity_buffer).on_input(Message::CombatOpacityChanged).width(Length::Fixed(60.0)).style(theme::rounded_input)].spacing(10).align_y(Alignment::Center),
                "How solid a filled box is, from 0 to 100",
            ),
        ].spacing(10);

        for layer in CombatLayer::ALL {
            combat_content = combat_content.push(toggle_row(
                core_settings.animation.combat_layer(layer),
                text(layer.label()),
                Some(move |shown| Message::ToggleCombatLayer(layer, shown)),
            ));
        }

        column![
            header_section(text("Exporter").size(24), exporter_content),
            header_section(text("Showcase").size(18), showcase_content),
            header_section(text("Combat").size(24), combat_content),
        ].spacing(SECTION_SPACING).into()
    }

    fn view_about<'a>(&'a self) -> Element<'a, Message> {
        let header = column![
            text("About Hagane").size(32),
            text("Suite for a tower-defense cat game. Create custom characters, build unique combat encounters, and share your own grand adventures!"),
            text("Open Source & Legal Info").size(20),
        ].spacing(10);

        let legal_area = container(
            smooth_scroll(
                scrollable(text(LICENSES).size(11))
                    .width(Length::Fill)
                    .height(Length::Fill)
            )
        ).width(Length::Fill).height(Length::Fill);

        column![
            column![header, rule::horizontal(1)].spacing(15),
            legal_area,
        ].spacing(0).height(Length::Fill).into()
    }
}

fn frame_count_row<'a>(selected: FrameCount, on_select: impl Fn(FrameCount) -> Message + 'a) -> Element<'a, Message> {
    combo_row(
        "Frame Count Handling",
        "Automatic bounds an animation by its own looping data, and leaves one the file never ends unbounded\nContinuous leaves every animation unbounded, as the game itself plays them",
        FrameCount::ALL,
        Some(selected),
        Some(on_select),
    )
}

fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

fn shown(held: i32, fallback: i32) -> String {
    match held == fallback {
        true => String::new(),
        false => held.to_string(),
    }
}

fn overridden(typed: &str, fallback: i32) -> Option<i32> {
    match typed.trim() {
        "" => Some(fallback),
        typed => typed.parse::<i32>().ok(),
    }
}

fn signed(text: &str) -> String {
    let trimmed = text.trim_start();
    let sign = if trimmed.starts_with('-') { "-" } else { "" };

    format!("{sign}{}", digits(trimmed))
}

fn notice_button<'a>(dismissed: bool, reset: &'a str, active: &'a str, message: Message) -> Element<'a, Message> {
    if dismissed {
        return theme::sized_button(reset, theme::STATUS_BUTTON_WIDTH, theme::danger_button).on_press(message).into();
    }

    hover_hint(theme::sized_button(active, theme::STATUS_BUTTON_WIDTH, theme::danger_button), NOTICE_HINT)
}

fn header_section<'a, M: 'a>(header: impl Into<Element<'a, M>>, content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    column![header.into(), content.into()].spacing(10).into()
}

