mod export;
mod import;
mod list;
mod manage;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use iced::alignment::Horizontal;
use iced::futures::channel::mpsc;
use iced::widget::{
    button, column, container, markdown, row, rule, scrollable, space, text, text_editor, text_input, Container,
};
use iced::{Alignment, Element, Length, Size, Task, Theme};
use tracing::{info, warn};

use foundry::common::job::{JobEvent, JobOutcome};
use foundry::domains::mods::bcu::Seat;
use foundry::domains::mods::{self, ModDataState};
use foundry::domains::sandbox::purpose;
use foundry::domains::settings::Settings;
use foundry::domains::stage::StageRegistry;
use foundry::Vault;

use crate::app::state::ModsListState;
use crate::app::theme;
use crate::common::feedback::{Slot, CONFIRM_SHORT_LABEL};
use crate::domains::studio::Muster;
use crate::widget::{hover_hint, popup, section};

const RULE_THICKNESS: f32 = 1.0;
const RULE_PADDING: f32 = 8.0;
const SECTION_GAP: f32 = 16.0;

const SCROLLBAR_GAP: f32 = 2.0;

const MOD_LIST_WIDTH: f32 = 183.0;
const SIDEBAR_PADDING: f32 = 8.0;

const POPUP_PADDING: f32 = 16.0;
const PICKED_LABEL_MAX: usize = 22;
const PICKED_LABEL_TAIL: usize = 6;

const DETAILS_PADDING: f32 = 16.0;
const FIELD_LABEL_WIDTH: f32 = 90.0;
const FIELD_GAP: f32 = 8.0;
const FIELD_ROW_SPACING: f32 = 8.0;
const CONTENT_WIDTH: f32 = 532.0;
const ACTION_GAP: f32 = 8.0;
const ACTION_PADDING: [f32; 2] = [8.0, 6.0];
const ACTION_COUNT: f32 = 6.0;
const ACTION_WIDTH: f32 = (CONTENT_WIDTH - ACTION_GAP * (ACTION_COUNT - 1.0)) / ACTION_COUNT;

const CARD_PADDING: f32 = 12.0;

const EDIT_LOCKED_HINT: &str = "Enable this mod to edit it";

const NOTICE_POPUP: popup::Spec = popup::Spec::new(popup::Kind::ModNotice, Size::new(460.0, 260.0));
const NOTICE_PADDING: f32 = 20.0;
const NOTICE_GAP: f32 = 18.0;
const NOTICE_SIZE: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MetadataField {
    Author,
    Version,
    Package,
    Description,
}

#[derive(Debug, Clone)]
pub enum Message {
    List(list::Message),
    Import(import::Message),
    Export(export::Message),
    Manage(manage::Message),
    Notice(popup::Message),
    Dismiss,

    SearchChanged(String),
    RenameBufferChanged(String),
    CommitRename,
    ToggleModStatus(String),
    OpenFolder(String),
    EditMod,
    UpdateMetadata(MetadataField, String),
    DescriptionAction(text_editor::Action),
    CommitMetadata,
    MetadataPersisted,
    DeleteRequested,
    DeleteExpired,
    DeleteFinished(Result<(), String>),
    MountFinished { folder: String, enabled: bool, error: Option<String> },
}

impl Message {
    pub(crate) fn leaves(&self) -> bool {
        match self {
            Message::CommitRename
            | Message::DeleteRequested
            | Message::ToggleModStatus(_)
            | Message::List(list::Message::SelectMod(_)) => true,
            Message::Manage(msg) => msg.writes(),
            _ => false,
        }
    }

    fn pressed(&self) -> bool {
        matches!(
            self,
            Message::Import(import::Message::Open)
                | Message::Export(export::Message::Open)
                | Message::Manage(manage::Message::Open)
                | Message::OpenFolder(_)
                | Message::DeleteRequested
        )
    }
}

pub struct State {
    data: ModDataState,
    list: list::State,
    import: import::State,
    export: export::State,
    manage: manage::State,
    description: text_editor::Content,
    confirm_delete: Slot<()>,
    mounting: bool,
    mount_target: Option<String>,
    metadata_path: Option<PathBuf>,
    metadata_dirty: bool,
    metadata_writing: bool,
    barred: Option<&'static str>,
    notice: popup::State,
    notice_open: bool,
    notice_body: Vec<markdown::Item>,
}

impl State {
    pub fn new(mut data: ModDataState) -> Self {
        data.refresh_mods();

        let mut list = list::State::default();
        list.refresh(&data.loaded_mods, &data.search_query);

        Self {
            data,
            list,
            import: import::State::default(),
            export: export::State::default(),
            manage: manage::State::default(),
            description: text_editor::Content::new(),
            confirm_delete: Slot::default(),
            mounting: false,
            mount_target: None,
            metadata_path: None,
            metadata_dirty: false,
            metadata_writing: false,
            barred: mods::barred(),
            notice: popup::State::default(),
            notice_open: false,
            notice_body: crate::common::markdown::parse(&mods::notice()),
        }
    }

    pub(crate) fn rekey(&mut self) {
        self.barred = mods::barred();
        self.notice_open &= self.barred.is_some();
    }

    pub(crate) fn heed(&mut self, entered: bool) {
        self.notice_open = entered && self.barred.is_some();
    }

    pub(crate) fn notify(&mut self) {
        self.notice_open = self.barred.is_some();
    }

    pub fn notice_open(&self) -> bool {
        self.notice_open
    }

    pub fn notice_view(&self, window: Size, ui_theme: Theme) -> Option<Element<'_, Message>> {
        self.notice_open.then(|| self.notice.view(mods::NOTICE_TITLE, NOTICE_POPUP, window, Message::Notice, move || {
            column![
                scrollable(
                    markdown::view(&self.notice_body, markdown::Settings::with_text_size(NOTICE_SIZE, theme::markdown_style(&ui_theme)))
                        .map(|_| Message::Notice(popup::Message::Raise))
                )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .spacing(SCROLLBAR_GAP),
                space().height(NOTICE_GAP),
                theme::sized_button(purpose::OKAY, theme::POPUP_ACTION_BUTTON_WIDTH, theme::success_button).on_press(Message::Dismiss),
            ]
                .align_x(Alignment::Center)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(NOTICE_PADDING)
                .into()
        }, None))
    }

    pub(crate) fn barred(&self) -> Option<&'static str> {
        self.barred
    }

    pub fn icon_stream(&mut self) -> Task<Message> {
        self.list.result_stream().map(Message::List)
    }

    pub(crate) fn invalidate_assets(&mut self, folders: &HashSet<String>) {
        self.list.invalidate(folders, &self.data.loaded_mods);
    }

    pub(crate) fn resync(&self, vault: &Vault, folders: &HashSet<String>) {
        let Some(active) = self.active_mod() else {
            return;
        };

        if !folders.contains(&active) {
            return;
        }

        if let Err(err) = mods::enable(vault, &active) {
            warn!(mod_name = %active, "Failed to re-index a changed mod: {}", err);
        }
    }

    pub fn active_mod(&self) -> Option<String> {
        self.data.loaded_mods.iter().find(|m| m.enabled).map(|m| m.folder_name.clone())
    }

    pub(crate) fn restore_state(&mut self, state: &ModsListState) {
        self.data.search_query = state.search_query.clone();
        self.list.refresh(&self.data.loaded_mods, &self.data.search_query);

        let Some(folder) = state.selected_mod.as_ref() else {
            return;
        };

        if !self.data.loaded_mods.iter().any(|entry| &entry.folder_name == folder) {
            info!(mod_name = %folder, "Persisted mod selection no longer exists, starting with none selected");
            return;
        }

        self.select_mod(folder.clone());
    }

    pub(crate) fn sync_state(&self, state: &mut ModsListState) {
        if state.selected_mod != self.data.selected_mod {
            state.selected_mod = self.data.selected_mod.clone();
        }
        if state.search_query != self.data.search_query {
            state.search_query = self.data.search_query.clone();
        }
    }

    pub(crate) fn editable_mod(&self) -> Option<String> {
        let idx = self.get_selected_mod_idx()?;
        let selected = &self.data.loaded_mods[idx];

        (selected.enabled && !self.mounting).then(|| selected.folder_name.clone())
    }

    pub(crate) fn mounting(&self) -> bool {
        self.mounting
    }

    pub(crate) fn intended_mod(&self) -> Option<String> {
        if self.mounting {
            return self.mount_target.clone();
        }

        self.active_mod()
    }

    pub fn update(&mut self, message: Message, settings: &Settings, vault: &Arc<Vault>, stages: &StageRegistry) -> Task<Message> {
        if self.barred.is_some() && message.pressed() {
            return Task::none();
        }

        let task = self.update_inner(message, settings, vault, stages);

        self.list.refresh(&self.data.loaded_mods, &self.data.search_query);

        task
    }

    fn update_inner(&mut self, message: Message, settings: &Settings, vault: &Arc<Vault>, stages: &StageRegistry) -> Task<Message> {
        match message {
            Message::List(msg) => {
                if let list::Message::SelectMod(folder) = &msg {
                    self.select_mod(folder.clone());
                }
                self.list.update(msg);
                self.remount_managed(vault)
            }
            Message::Import(msg) => self.import.update(msg, &mut self.data, settings).map(Message::Import),
            Message::Export(msg) => {
                if matches!(msg, export::Message::Open) {
                    self.populate_export_metadata();
                }
                self.export.update(msg, &mut self.data, settings).map(Message::Export)
            }
            Message::Manage(msg) => self.manage_update(msg, settings, vault, stages),
            Message::Notice(msg) => {
                if self.notice.update(msg, NOTICE_POPUP) {
                    return Task::done(Message::Dismiss);
                }

                Task::none()
            }
            Message::Dismiss => {
                self.notice_open = false;
                Task::none()
            }

            Message::SearchChanged(query) => {
                self.data.search_query = query;
                Task::none()
            }
            Message::RenameBufferChanged(new_name) => {
                self.data.rename_buffer = new_name;
                Task::none()
            }
            Message::CommitRename => self.commit_rename(vault),
            Message::ToggleModStatus(mod_folder) => self.toggle_mod_status(mod_folder, vault),
            Message::OpenFolder(mod_folder) => {
                let mod_path = Path::new("mods").join(&mod_folder);
                let _ = open::that(mod_path);
                Task::none()
            }
            Message::EditMod => Task::none(),
            Message::UpdateMetadata(field, value) => self.update_metadata(field, value),
            Message::DescriptionAction(action) => {
                let is_edit = action.is_edit();
                self.description.perform(action);

                if !is_edit {
                    return Task::none();
                }

                self.update_metadata(MetadataField::Description, self.description.text())
            }
            Message::CommitMetadata => self.commit_metadata(),
            Message::MetadataPersisted => {
                self.metadata_writing = false;

                self.persist_metadata()
            }
            Message::DeleteRequested => {
                if self.confirm_delete.is_set() {
                    return self.delete_selected();
                }

                self.confirm_delete.set((), Message::DeleteExpired)
            }
            Message::DeleteExpired => {
                self.confirm_delete.expire();
                Task::none()
            }
            Message::MountFinished { folder, enabled, error } => {
                self.mounting = false;
                self.mount_target = None;

                for entry in self.data.loaded_mods.iter_mut() {
                    entry.enabled = false;
                }

                if let Some(err) = error {
                    warn!(mod_name = %folder, "Mount failed, mod left disabled: {}", err);
                    return Task::none();
                }

                if enabled && let Some(idx) = self.data.loaded_mods.iter().position(|m| m.folder_name == folder) {
                    self.data.loaded_mods[idx].enabled = true;
                }

                if enabled && self.barred.is_some() {
                    warn!(mod_name = %folder, "Proprietary information went missing while this mod mounted, disabling it");
                    return self.toggle_mod_status(folder, vault);
                }

                Task::none()
            }
            Message::DeleteFinished(result) => {
                if let Err(e) = result {
                    warn!("Failed to delete mod folder: {}", e);
                }
                self.data.refresh_mods();
                Task::none()
            }
        }
    }

    fn manage_update(&mut self, msg: manage::Message, settings: &Settings, vault: &Arc<Vault>, stages: &StageRegistry) -> Task<Message> {
        if msg.writes() {
            if self.mounting {
                return Task::none();
            }

            self.flush_metadata();
        }

        let task = self.manage.update(msg, vault, stages, settings.game_data.enforce_key_validation, self.mounting, self.barred).map(Message::Manage);

        if self.manage.take_restored() {
            self.reload_metadata();
        }

        Task::batch([task, self.remount_managed(vault)])
    }

    pub(crate) fn restored(&mut self, name: &str, vault: &Arc<Vault>) -> Task<Message> {
        self.data.refresh_mods();

        if self.data.selected_mod.as_deref() == Some(name) {
            self.reload_metadata();
        } else {
            self.list.invalidate(&HashSet::from([name.to_owned()]), &self.data.loaded_mods);
        }

        self.list.refresh(&self.data.loaded_mods, &self.data.search_query);

        if self.mounting || !self.data.loaded_mods.iter().any(|entry| entry.folder_name == name && entry.enabled) {
            return Task::none();
        }

        self.spawn_mount(vault, Some(name.to_owned()), Some(name.to_owned()), name.to_owned())
    }

    fn remount_managed(&mut self, vault: &Arc<Vault>) -> Task<Message> {
        let Some(folder) = self.manage.take_remount() else {
            return Task::none();
        };

        if self.mounting || !self.data.loaded_mods.iter().any(|entry| entry.folder_name == folder && entry.enabled) {
            return Task::none();
        }

        self.spawn_mount(vault, Some(folder.clone()), Some(folder.clone()), folder)
    }

    fn reload_metadata(&mut self) {
        let Some(idx) = self.get_selected_mod_idx() else { return; };
        let folder = self.data.loaded_mods[idx].folder_name.clone();
        let metadata = mods::ModMetadata::load(Path::new("mods").join(&folder));

        self.metadata_dirty = false;
        self.description = text_editor::Content::with_text(&metadata.description);
        self.data.loaded_mods[idx].metadata = metadata;
        self.populate_export_metadata();
        self.list.invalidate(&HashSet::from([folder]), &self.data.loaded_mods);
    }

    fn select_mod(&mut self, folder: String) {
        self.flush_metadata();
        self.metadata_path = None;
        self.confirm_delete.clear();
        self.manage.follow(Some(&folder));
        self.data.selected_mod = Some(folder.clone());
        self.data.rename_buffer = folder;

        let description = self.get_selected_mod_idx().map_or_else(
            text_editor::Content::new,
            |idx| text_editor::Content::with_text(&self.data.loaded_mods[idx].metadata.description),
        );
        self.description = description;

        self.populate_export_metadata();
    }

    fn toggle_mod_status(&mut self, mod_folder: String, vault: &Arc<Vault>) -> Task<Message> {
        if self.mounting || !self.data.loaded_mods.iter().any(|m| m.folder_name == mod_folder) {
            return Task::none();
        }

        self.confirm_delete.clear();

        let enabling = !self.data.loaded_mods.iter().any(|m| m.folder_name == mod_folder && m.enabled);

        if enabling && self.barred.is_some() {
            warn!(mod_name = %mod_folder, "Refusing to enable a mod, proprietary information is missing");
            return Task::none();
        }

        let previous = self.data.active_mod();

        self.spawn_mount(vault, previous, enabling.then(|| mod_folder.clone()), mod_folder)
    }

    fn spawn_mount(
        &mut self,
        vault: &Arc<Vault>,
        previous: Option<String>,
        target: Option<String>,
        folder: String,
    ) -> Task<Message> {
        self.mounting = true;
        self.mount_target = target.clone();

        let vault = Arc::clone(vault);
        let (tx, rx) = mpsc::unbounded();

        thread::spawn(move || {
            if let Some(name) = previous {
                mods::disable(&vault, &name);
            }

            let mut error = None;
            let enabled = target.is_some();

            if let Some(name) = target {
                match mods::enable(&vault, &name) {
                    Ok(conflicts) => {
                        for conflict in &conflicts {
                            warn!(key = %conflict.key, "duplicate filename in mod, all copies excluded: {:?}", conflict.paths);
                        }
                    }
                    Err(err) => error = Some(err.to_string()),
                }
            }

            let _ = tx.unbounded_send(Message::MountFinished { folder, enabled, error });
        });

        Task::stream(rx)
    }

    fn commit_rename(&mut self, vault: &Arc<Vault>) -> Task<Message> {
        let Some(idx) = self.get_selected_mod_idx() else { return Task::none(); };
        let old_name = self.data.loaded_mods[idx].folder_name.clone();
        let new_name = self.data.rename_buffer.clone();

        if self.mounting {
            self.data.rename_buffer = old_name;
            return Task::none();
        }

        if new_name.is_empty() || new_name == old_name {
            self.data.rename_buffer = old_name;
            return Task::none();
        }

        self.flush_metadata();
        self.metadata_path = None;

        let mods_root = Path::new("mods");
        let old_path = mods_root.join(&old_name);
        let new_path = mods_root.join(&new_name);

        let recasing = new_name.eq_ignore_ascii_case(&old_name);
        let clashes = !recasing && mods::taken(mods_root, &new_name);

        if clashes || !old_path.exists() || fs::rename(&old_path, &new_path).is_err() {
            self.data.rename_buffer = old_name;
            return Task::none();
        }

        let was_enabled = self.data.loaded_mods[idx].enabled;

        self.data.loaded_mods[idx].folder_name = new_name.clone();
        self.data.selected_mod = Some(new_name.clone());
        self.manage.follow(Some(&new_name));
        self.data.loaded_mods[idx].metadata.title = new_name.clone();

        if let Err(e) = self.data.loaded_mods[idx].metadata.save(&new_path) {
            warn!("Failed to save renamed metadata: {}", e);
        }

        if !was_enabled {
            return Task::none();
        }

        self.spawn_mount(vault, Some(old_name), Some(new_name.clone()), new_name)
    }

    fn update_metadata(&mut self, field: MetadataField, value: String) -> Task<Message> {
        let Some(idx) = self.get_selected_mod_idx() else { return Task::none(); };
        let meta = &mut self.data.loaded_mods[idx].metadata;

        match field {
            MetadataField::Author => meta.author = value,
            MetadataField::Version => meta.version = value,
            MetadataField::Package => meta.package = value,
            MetadataField::Description => meta.description = value,
        }

        self.commit_metadata()
    }

    fn commit_metadata(&mut self) -> Task<Message> {
        self.metadata_dirty = true;

        self.persist_metadata()
    }

    fn prepare_metadata(&mut self) -> Option<(PathBuf, mods::ModMetadata)> {
        let idx = self.get_selected_mod_idx()?;
        let folder = self.data.loaded_mods[idx].folder_name.clone();

        self.data.loaded_mods[idx].metadata.title = folder.clone();

        let path = self
            .metadata_path
            .get_or_insert_with(|| mods::ModMetadata::destination(Path::new("mods").join(&folder)))
            .clone();

        self.metadata_dirty = false;

        Some((path, self.data.loaded_mods[idx].metadata.clone()))
    }

    fn persist_metadata(&mut self) -> Task<Message> {
        if !self.metadata_dirty || self.metadata_writing {
            return Task::none();
        }

        let Some((path, metadata)) = self.prepare_metadata() else { return Task::none(); };

        self.metadata_writing = true;

        Task::perform(
            smol::unblock(move || {
                if let Err(err) = metadata.write(&path) {
                    tracing::error!(path = %path.display(), "Failed to commit metadata: {}", err);
                }
            }),
            |()| Message::MetadataPersisted,
        )
    }

    pub(crate) fn flush_metadata(&mut self) {
        if !self.metadata_dirty {
            return;
        }

        let Some((path, metadata)) = self.prepare_metadata() else { return; };

        if let Err(err) = metadata.write(&path) {
            tracing::error!(path = %path.display(), "Failed to commit metadata: {}", err);
        }
    }

    fn delete_selected(&mut self) -> Task<Message> {
        self.confirm_delete.clear();

        let Some(mod_folder) = self.data.selected_mod.clone() else { return Task::none(); };

        if self.data.loaded_mods.iter().any(|m| m.folder_name == mod_folder && m.enabled) {
            warn!(mod_name = %mod_folder, "Refusing to delete an enabled mod; disable it first");
            return Task::none();
        }

        let path = Path::new("mods").join(&mod_folder);

        self.data.selected_mod = None;
        self.manage.follow(None);

        Task::perform(
            async move { fs::remove_dir_all(&path).map_err(|e| e.to_string()) },
            Message::DeleteFinished,
        )
    }

    fn get_selected_mod_idx(&self) -> Option<usize> {
        self.data.selected_mod.as_ref().and_then(|id| {
            self.data.loaded_mods.iter().position(|m| &m.folder_name == id)
        })
    }

    fn populate_export_metadata(&mut self) {
        if let Some(idx) = self.get_selected_mod_idx() {
            let meta = &self.data.loaded_mods[idx].metadata;
            self.data.export.app_title = meta.title.clone();
            self.data.export.package_suffix = meta.package.clone();
        } else {
            self.data.export.app_title.clear();
            self.data.export.package_suffix.clear();
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        row![
            self.view_sidebar(),
            self.view_details()
        ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    pub fn import_popup_open(&self) -> bool {
        self.import.is_open
    }

    pub fn export_popup_open(&self) -> bool {
        self.export.is_open
    }

    pub fn manage_popup_open(&self) -> bool {
        self.manage.is_open
    }

    pub fn audit_popup_open(&self) -> bool {
        self.manage.auditing()
    }

    pub fn merge_popup_open(&self) -> bool {
        self.manage.merging()
    }

    pub fn password_popup_open(&self) -> bool {
        self.manage.asking()
    }

    pub fn rig_popup_open(&self) -> bool {
        self.manage.placing()
    }

    pub(crate) fn take_wishes(&mut self) -> Option<manage::Wishes> {
        self.manage.take_wishes()
    }

    pub(crate) fn granted(&mut self, epoch: u64, made: Vec<Result<Seat, String>>, vault: &Arc<Vault>) -> Task<Message> {
        self.manage.granted(epoch, made, vault).map(Message::Manage)
    }

    pub(crate) fn take_refresh(&mut self) -> bool {
        self.manage.take_refresh()
    }

    pub(crate) fn aim_at(&mut self, muster: &Muster<'_>, stages: &StageRegistry) {
        self.manage.aim_at(muster, stages);
    }

    pub fn merge_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.manage.merge_view(window).map(|view| view.map(Message::Manage))
    }

    pub fn password_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.manage.password_view(window).map(|view| view.map(Message::Manage))
    }

    pub fn rig_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.manage.rig_view(window).map(|view| view.map(Message::Manage))
    }

    pub fn manage_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.manage
            .is_open
            .then(|| self.manage.view(window, self.mounting).map(Message::Manage))
    }

    pub fn audit_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.manage.audit_view(window).map(|view| view.map(Message::Manage))
    }

    pub fn import_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.import
            .is_open
            .then(|| self.import.view(&self.data, window).map(Message::Import))
    }

    pub fn export_popup_view(&self, window: Size) -> Option<Element<'_, Message>> {
        self.export
            .is_open
            .then(|| self.export.view(&self.data, window).map(Message::Export))
    }

    fn view_sidebar(&self) -> Element<'_, Message> {
        const SEARCH_BUTTON_GAP: f32 = 4.0;
        const BUTTON_LIST_GAP: f32 = 8.0;

        let search_input = text_input("Search Mods...", &self.data.search_query)
            .on_input(Message::SearchChanged)
            .padding(4)
            .size(13)
            .width(Length::Fill)
            .style(theme::rounded_input);

        let import_open = self.import_popup_open();
        let import_btn = button(theme::button_label("Add Mod").size(13))
            .on_press(Message::Import(import::Message::Open))
            .padding([4, 8])
            .width(Length::Fill)
            .style(move |t: &Theme, status| theme::toggle_button(t, status, import_open));

        let mod_list = self.list.view(&self.data.loaded_mods, self.data.selected_mod.as_deref()).map(Message::List);

        container(
            column![
                search_input,
                space().height(SEARCH_BUTTON_GAP),
                import_btn,
                space().height(BUTTON_LIST_GAP),
                mod_list
            ]
                .spacing(0)
                .height(Length::Fill)
        )
            .width(Length::Fixed(MOD_LIST_WIDTH + SIDEBAR_PADDING * 2.0))
            .height(Length::Fill)
            .padding(SIDEBAR_PADDING)
            .style(theme::list_panel_container)
            .into()
    }

    fn view_details(&self) -> Element<'_, Message> {
        let Some(mod_idx) = self.get_selected_mod_idx() else {
            return container(theme::centered_text("Please select or import a Mod").size(18))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into();
        };

        let mod_data = &self.data.loaded_mods[mod_idx];
        let is_enabled = mod_data.enabled;
        let mod_folder = mod_data.folder_name.clone();

        let header = text_input("Mod Title", &self.data.rename_buffer)
            .on_input(Message::RenameBufferChanged)
            .on_submit(Message::CommitRename)
            .size(22)
            .padding(8)
            .width(Length::Fixed(CONTENT_WIDTH))
            .style(theme::rounded_input);

        let toggle_style: theme::ButtonStyleFn = if is_enabled { theme::danger_button } else { theme::success_button };
        let delete_label = if self.confirm_delete.is_set() { CONFIRM_SHORT_LABEL } else { "Delete" };

        let edit_button = theme::sized_button("Edit", ACTION_WIDTH, theme::primary_button)
            .padding(ACTION_PADDING)
            .on_press_maybe((is_enabled && !self.mounting).then_some(Message::EditMod));

        let edit_button: Element<'_, Message> = match is_enabled {
            true => edit_button.into(),
            false => hover_hint(edit_button, EDIT_LOCKED_HINT),
        };

        let actions_row = row![
            theme::sized_button(if is_enabled { "Disable" } else { "Enable" }, ACTION_WIDTH, toggle_style)
                .padding(ACTION_PADDING)
                .on_press_maybe((!self.mounting).then(|| Message::ToggleModStatus(mod_folder.clone()))),
            theme::sized_button("Browse", ACTION_WIDTH, theme::primary_button)
                .padding(ACTION_PADDING)
                .on_press(Message::OpenFolder(mod_folder)),
            edit_button,
            theme::sized_button("Manage", ACTION_WIDTH, theme::primary_button)
                .padding(ACTION_PADDING)
                .on_press(Message::Manage(manage::Message::Open)),
            theme::sized_button("Export", ACTION_WIDTH, theme::primary_button)
                .padding(ACTION_PADDING)
                .on_press(Message::Export(export::Message::Open)),
            theme::sized_button(delete_label, ACTION_WIDTH, theme::danger_button)
                .padding(ACTION_PADDING)
                .on_press_maybe((!is_enabled && !self.mounting).then_some(Message::DeleteRequested)),
        ]
            .spacing(ACTION_GAP)
            .align_y(Alignment::Center);

        let actions_row = container(actions_row)
            .width(Length::Fixed(CONTENT_WIDTH))
            .align_x(Horizontal::Center);

        let information = content_card(
            section(
                "Information",
                Length::Fill,
                column![
                    metadata_row("Author", &mod_data.metadata.author, MetadataField::Author),
                    metadata_row("Version", &mod_data.metadata.version, MetadataField::Version),
                    metadata_row("Package", &mod_data.metadata.package, MetadataField::Package),
                ].spacing(FIELD_ROW_SPACING),
            )
        );

        let description = content_card(
            section(
                "Description",
                Length::Fill,
                text_editor(&self.description)
                    .placeholder("Enter mod description here...")
                    .on_action(Message::DescriptionAction)
                    .padding(8)
                    .size(14)
                    .height(Length::Fill)
                    .style(theme::rounded_editor),
            )
        )
            .height(Length::Fill);

        container(
            column![
                header,
                space().height(RULE_PADDING),
                content_rule(),
                space().height(RULE_PADDING),
                actions_row,
                space().height(RULE_PADDING),
                content_rule(),
                space().height(RULE_PADDING),
                information,
                space().height(SECTION_GAP),
                description
            ]
                .spacing(0)
                .width(Length::Fill)
                .height(Length::Fill)
        )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(DETAILS_PADDING)
            .into()
    }
}

fn field_row<'a, M: 'a>(label: &'a str, control: impl Into<Element<'a, M>>) -> Element<'a, M> {
    row![
        text(label).size(14).width(Length::Fixed(FIELD_LABEL_WIDTH)),
        control.into()
    ]
        .align_y(Alignment::Center)
        .spacing(FIELD_GAP)
        .width(Length::Fill)
        .into()
}

fn picked_label(path: &Path) -> String {
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().to_string());
    let chars: Vec<char> = name.chars().collect();

    if chars.len() <= PICKED_LABEL_MAX {
        return name;
    }

    let head: String = chars[..PICKED_LABEL_MAX - PICKED_LABEL_TAIL - 3].iter().collect();
    let tail: String = chars[chars.len() - PICKED_LABEL_TAIL..].iter().collect();

    format!("{}…{}", head, tail)
}

fn content_rule<'a>() -> Element<'a, Message> {
    container(rule::horizontal(RULE_THICKNESS)).width(Length::Fixed(CONTENT_WIDTH)).into()
}

fn content_card<'a>(content: impl Into<Element<'a, Message>>) -> Container<'a, Message> {
    container(content.into())
        .width(Length::Fixed(CONTENT_WIDTH))
        .padding(CARD_PADDING)
        .style(theme::card_container_outlined)
}

fn metadata_row<'a>(label: &'a str, value: &'a str, field: MetadataField) -> Element<'a, Message> {
    field_row(
        label,
        text_input("", value)
            .on_input(move |s| Message::UpdateMetadata(field, s))
            .on_submit(Message::CommitMetadata)
            .padding(6)
            .size(14)
            .width(Length::Fill)
            .style(theme::rounded_input),
    )
}

fn job_finished(result: Result<(), String>) -> JobEvent {
    JobEvent::Finished(result.map_or_else(JobOutcome::Failed, |()| JobOutcome::Completed))
}

