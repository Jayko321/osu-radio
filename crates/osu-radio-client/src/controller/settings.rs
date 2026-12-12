//! Linear registered-folder, audio-volume, and audio-mods settings orchestration.
use super::{AppUpdate, Completed, Controller, OperationStatus, SettingsRetry, failure};
use crate::{
    OsuFolder, RegisterOsuFolder, describe,
    models::{AudioModsPatch, AudioModsSettings, AudioSettings},
    view_models::{AudioModsState, AudioSettingsState, ModsAction, mods, volume},
};
use std::path::PathBuf;
use tokio::time::Instant;

impl Controller {
    pub(crate) fn refresh_folders(&mut self) {
        let Some(api) = self.api() else {
            self.connect();
            return;
        };
        if self.settings.status.loading || self.settings.status.busy {
            return;
        }
        self.settings.status = OperationStatus {
            loading: true,
            message: "Loading folders…".into(),
            ..Default::default()
        };
        (self.emit)(AppUpdate::FolderStatus(self.settings.status.clone()));
        self.task(async move {
            Completed::Folders(api.osu_folders().await.map_err(|error| describe(&error)))
        });
    }

    pub(crate) fn folders_loaded(&mut self, result: Result<Vec<OsuFolder>, String>) {
        self.settings.status = OperationStatus::default();
        match result {
            Ok(folders) => self.replace_folders(folders),
            Err(error) => self.settings.status = failure(error, SettingsRetry::Load),
        }
        (self.emit)(AppUpdate::FolderStatus(self.settings.status.clone()));
    }

    pub(crate) fn replace_folders(&mut self, folders: Vec<OsuFolder>) {
        self.settings.replace_folder_rows(folders);
        self.reconcile_selection();
        (self.emit)(AppUpdate::FoldersReplaced(self.settings.folders.clone()));
        (self.emit)(AppUpdate::FolderSelected(self.settings.selected_folder));
    }

    pub(crate) fn begin_pick(&mut self) {
        if self.session.is_none() || self.settings.status.loading || self.settings.status.busy {
            return;
        }
        self.settings.picking = true;
        self.settings.status.busy = true;
        (self.emit)(AppUpdate::FolderStatus(self.settings.status.clone()));
        (self.emit)(AppUpdate::FolderPickerRequested);
    }

    pub(crate) fn complete_pick(&mut self, path: Option<PathBuf>) {
        if !self.settings.picking {
            return;
        }
        self.settings.picking = false;
        self.settings.status.busy = false;
        let Some(path) = path else {
            (self.emit)(AppUpdate::FolderStatus(self.settings.status.clone()));
            return;
        };
        let Some(api) = self.api() else {
            return;
        };
        self.settings.status = OperationStatus {
            busy: true,
            message: "Adding osu! folder…".into(),
            ..Default::default()
        };
        (self.emit)(AppUpdate::FolderStatus(self.settings.status.clone()));
        self.task(async move {
            Completed::Registered(
                api.register_osu_folder(&RegisterOsuFolder::new(path))
                    .await
                    .map(crate::RegisteredFolder::into_folder)
                    .map_err(|error| describe(&error)),
            )
        });
    }

    pub(crate) fn folder_registered(&mut self, result: Result<OsuFolder, String>) {
        self.settings.status = OperationStatus::default();
        match result {
            Ok(folder) => {
                self.settings.selected_folder = Some(folder.id);
                self.settings.upsert_folder(folder);
                (self.emit)(AppUpdate::FoldersReplaced(self.settings.folders.clone()));
                (self.emit)(AppUpdate::FolderSelected(self.settings.selected_folder));
            }
            Err(error) => self.settings.status = failure(error, SettingsRetry::Browse),
        }
        (self.emit)(AppUpdate::FolderStatus(self.settings.status.clone()));
    }

    pub(crate) fn release_playback_gate(&mut self) {
        if !self.settings.playback_ready() {
            return;
        }
        if let Some(assignment) = self.settings.volume.deferred_assignment.take() {
            self.apply_assignment(assignment);
        }
        if !self.settings.volume.stream_started {
            self.settings.volume.stream_started = true;
            self.start_playback_stream();
        }
    }

    pub(crate) fn selected_volume_id(&self) -> Option<i32> {
        if self.playlists.view.showing_detail() {
            self.playlists
                .view
                .selected_item()
                .and_then(|item| item.audio_source_id)
        } else {
            self.library
                .selected
                .filter(|id| *id >= 0 && self.tracks.contains(*id))
        }
    }

    pub(crate) fn track_override(&self, id: i32) -> Option<u8> {
        self.settings
            .volume
            .overrides
            .get(&id)
            .copied()
            .unwrap_or_else(|| self.tracks.get(id).and_then(|track| track.volume_percent))
    }

    pub(crate) fn assignment_volume(&self) -> f32 {
        let id = self
            .player
            .assignment
            .as_ref()
            .and_then(|a| a.current_audio_source_id);
        let stored = self
            .player
            .current_track(&self.tracks)
            .and_then(|track| track.volume_percent);
        f32::from(self.settings.effective_percent(id, stored)) / 100.0
    }

    pub(crate) fn assignment_parameters(&self) -> crate::playback::PlaybackParameters {
        self.player
            .assignment
            .as_ref()
            .map_or_else(Default::default, |a| {
                crate::playback::playback_parameters(self.settings.assignment_mods(a))
            })
    }

    pub(crate) fn load_audio_settings(&mut self) {
        if self.settings.volume.loading || self.settings.volume.settings.is_some() {
            return;
        }
        let Some(api) = self.api() else {
            return;
        };
        self.settings.volume.loading = true;
        self.settings.volume.saves.error.clear();
        self.emit_volume();
        self.task(async move {
            Completed::AudioSettings(api.audio_settings().await.map_err(|error| describe(&error)))
        });
    }

    pub(crate) fn audio_settings_loaded(&mut self, result: Result<AudioSettings, String>) {
        self.settings.volume.loading = false;
        match result {
            Ok(settings) => {
                self.settings.volume.settings = Some(settings);
                self.settings.volume.saves.error.clear();
                self.release_playback_gate();
            }
            Err(error) => {
                self.settings.volume.saves.error =
                    format!("Failed to load volume settings: {error}");
            }
        }
        self.emit_volume();
    }

    pub(crate) fn emit_volume(&self) {
        let id = self.selected_volume_id();
        let stored = id.and_then(|id| self.track_override(id));
        (self.emit)(AppUpdate::AudioSettings(AudioSettingsState {
            settings: self.settings.volume.settings.unwrap_or_default(),
            loaded: self.settings.volume.settings.is_some(),
            loading: self.settings.volume.loading,
            saving: self.settings.volume.saves.is_saving(),
            error: self.settings.volume.saves.error.clone(),
            selected_audio_id: id,
            selected_volume_percent: self.settings.effective_percent(id, stored),
            selected_has_override: stored.is_some(),
        }));
    }

    fn enqueue_volume_save(&mut self, change: volume::Change) {
        self.settings.volume.saves.enqueue(change);
        if let Some(worker) = &self.playback {
            worker.send(crate::playback::Command::SetVolume(
                self.assignment_volume(),
            ));
        }
        self.emit_volume();
    }

    pub(crate) fn set_individual_volume(&mut self, enabled: bool) {
        let Some(mut settings) = self.settings.volume.settings else {
            return;
        };
        if settings.individual_volume_enabled == enabled {
            return;
        }
        settings.individual_volume_enabled = enabled;
        self.settings.volume.settings = Some(settings);
        self.enqueue_volume_save(volume::Change::Settings(settings));
    }

    pub(crate) fn set_global_volume(&mut self, percent: u8) {
        let Some(mut settings) = self.settings.volume.settings else {
            return;
        };
        if percent > 100 || settings.global_volume_percent == percent {
            return;
        }
        settings.global_volume_percent = percent;
        self.settings.volume.settings = Some(settings);
        self.enqueue_volume_save(volume::Change::Settings(settings));
    }

    pub(crate) fn set_selected_volume(&mut self, volume: f32) {
        let Some(percent) = volume::volume_to_percent(f64::from(volume)) else {
            return;
        };
        if self
            .settings
            .volume
            .settings
            .is_some_and(|s| s.individual_volume_enabled)
        {
            if let Some(id) = self.selected_volume_id() {
                self.set_track_volume(id, Some(percent));
            }
        } else {
            self.set_global_volume(percent);
        }
    }

    pub(crate) fn set_track_volume(&mut self, id: i32, percent: Option<u8>) {
        if !self
            .settings
            .volume
            .settings
            .is_some_and(|s| s.individual_volume_enabled)
            || percent.is_some_and(|p| p > 100)
            || self.selected_volume_id() != Some(id)
        {
            return;
        }
        self.save_track_volume(id, percent);
    }

    pub(crate) fn set_current_volume(&mut self, volume: f64) {
        let Some(percent) = volume::volume_to_percent(volume) else {
            return;
        };
        let Some(settings) = self.settings.volume.settings else {
            return;
        };
        if settings.individual_volume_enabled {
            if let Some(id) = self
                .player
                .assignment
                .as_ref()
                .and_then(|assignment| assignment.current_audio_source_id)
                .filter(|id| *id >= 0)
            {
                self.save_track_volume(id, Some(percent));
            }
        } else {
            self.set_global_volume(percent);
        }
    }

    fn save_track_volume(&mut self, id: i32, percent: Option<u8>) {
        self.settings.volume.overrides.insert(id, percent);
        self.tracks.set_volume(id, percent);
        self.enqueue_volume_save(volume::Change::Track(id, percent));
    }

    pub(crate) fn retry_audio_settings(&mut self) {
        if self.settings.volume.settings.is_none() {
            self.load_audio_settings();
        } else {
            self.settings.volume.saves.error.clear();
            self.settings.finish_volume_editing();
            self.emit_volume();
        }
    }

    pub(crate) fn start_volume_save(&mut self) {
        let Some(api) = self.api() else {
            return;
        };
        let Some(change) = self.settings.volume.saves.take_due() else {
            return;
        };
        // This write has its own handle: shutdown awaits it before stopping the backend.
        self.settings.volume.saves.save_task = Some(tokio::spawn(async move {
            match change {
                volume::Change::Settings(settings) => {
                    api.update_audio_settings(&settings).await.map(|_| ())
                }
                volume::Change::Track(id, percent) => api.set_audio_volume(id, percent).await,
            }
            .map_err(|error| describe(&error))
        }));
        self.emit_volume();
    }

    pub(crate) fn volume_saved(&mut self, result: Result<(), String>) {
        // Responses acknowledge writes only; they never overwrite a newer local edit.
        if self.settings.volume.saves.complete(result, "volume") {
            self.emit_volume();
        }
    }

    pub(crate) async fn flush_volume_saves(&mut self) {
        self.settings.volume.saves.error.clear();
        self.settings.finish_volume_editing();
        loop {
            self.start_volume_save();
            let Some(task) = self.settings.volume.saves.save_task.take() else {
                break;
            };
            self.volume_saved(task.await.unwrap_or_else(|error| Err(error.to_string())));
            if let Some(error) = self.settings.volume.saves.skip_failed() {
                eprintln!("{error}");
            }
        }
    }

    pub(crate) fn finish_volume_editing(&mut self) {
        self.settings.finish_volume_editing();
        self.settings.finish_mods_editing();
        self.emit_mods();
    }

    pub(crate) fn volume_deadline(&self) -> Option<Instant> {
        self.settings.volume_deadline()
    }

    pub(crate) fn emit_mods(&mut self) {
        let id = self.selected_volume_id();
        self.settings.mods.editor.select(id);
        let stored = id.and_then(|id| self.tracks.get(id).and_then(|track| track.mods));
        (self.emit)(AppUpdate::AudioMods(AudioModsState {
            settings: self.settings.mods.editor.settings,
            loaded: self.settings.mods.loaded,
            loading: self.settings.mods.loading,
            saving: self.settings.mods.saves.is_saving(),
            error: self.settings.mods.saves.error.clone(),
            target: self
                .settings
                .mods
                .loaded
                .then(|| self.settings.mods.editor.target())
                .flatten(),
            selected_profile: self.settings.effective_mods(id, stored),
            selected_has_override: id
                .and_then(|id| self.settings.mods.editor.stored(id, stored))
                .is_some(),
        }));
    }

    pub(crate) fn load_mods(&mut self) {
        if self.settings.mods.loading || self.settings.mods.loaded {
            return;
        }
        let Some(api) = self.api() else {
            return;
        };
        self.settings.mods.loading = true;
        self.settings.mods.saves.error.clear();
        self.settings.mods.load_request = self.settings.mods.load_request.wrapping_add(1);
        let request = self.settings.mods.load_request;
        let revision = self.settings.mods.revision;
        self.emit_mods();
        self.task(async move {
            Completed::AudioMods {
                request,
                revision,
                result: api.audio_mods().await.map_err(|error| describe(&error)),
            }
        });
    }

    pub(crate) fn mods_loaded_result(
        &mut self,
        request: u64,
        revision: u64,
        result: Result<AudioModsSettings, String>,
    ) {
        if request != self.settings.mods.load_request || !self.settings.mods.loading {
            return;
        }
        self.settings.mods.loading = false;
        match result {
            Ok(settings) => {
                if revision == self.settings.mods.revision {
                    self.settings.mods.editor.settings = settings;
                }
                self.settings.mods.loaded = true;
                self.settings.mods.saves.error.clear();
                self.release_playback_gate();
            }
            Err(error) => {
                self.settings.mods.saves.error = format!("Failed to load mods: {error}");
            }
        }
        self.emit_mods();
    }

    pub(crate) fn mods_action(&mut self, action: ModsAction) {
        self.apply_mods_action(action);
        // A recomputes from its own launch profile (same entry/token: no restart); B's scale follows its profile.
        if self.playback.is_some() {
            self.assign_worker();
        }
        self.emit_player();
    }

    fn apply_mods_action(&mut self, action: ModsAction) {
        let selected_id = self.selected_volume_id();
        self.settings.mods.editor.select(selected_id);
        if action == ModsAction::Retry {
            if self.settings.mods.loaded {
                self.settings.mods.saves.error.clear();
                self.settings.finish_mods_editing();
                self.emit_mods();
            } else {
                self.load_mods();
            }
            return;
        }
        if !self.settings.mods.loaded {
            return;
        }
        let change = match action {
            ModsAction::SetIndividual(enabled) => {
                if self.settings.mods.editor.settings.individual_mods_enabled != enabled {
                    self.settings.finish_mods_editing();
                }
                self.settings.mods.editor.set_individual(enabled)
            }
            ModsAction::Edit { target, edit } => {
                let stored = target
                    .audio_id
                    .and_then(|id| self.tracks.get(id).and_then(|track| track.mods));
                self.settings.mods.editor.edit(target, edit, stored)
            }
            ModsAction::Finish(target) => {
                if self.settings.mods.editor.target() == Some(target) {
                    self.settings.finish_mods_editing();
                    self.emit_mods();
                }
                return;
            }
            ModsAction::Retry => return,
        };
        if let Some(change) = change {
            if let mods::Change::Track(id, profile) = change {
                self.tracks.set_mods(id, profile);
            }
            self.settings.mods.revision = self.settings.mods.revision.wrapping_add(1);
            self.settings.mods.saves.enqueue(change);
            self.emit_mods();
        }
    }

    pub(crate) fn start_mods_save(&mut self) {
        let Some(api) = self.api() else {
            return;
        };
        let Some(change) = self.settings.mods.saves.take_due() else {
            return;
        };
        self.settings.mods.saves.save_task = Some(tokio::spawn(async move {
            match change {
                mods::Change::Settings(settings) => api
                    .update_audio_mods(&AudioModsPatch {
                        individual_mods_enabled: Some(settings.individual_mods_enabled),
                        global_mode: Some(settings.global_profile.mode),
                        global_speed_percent: Some(settings.global_profile.speed_percent),
                        global_adjust_pitch: Some(settings.global_profile.adjust_pitch),
                    })
                    .await
                    .map(|_| ()),
                mods::Change::Track(id, profile) => api.set_audio_mods(id, profile).await,
            }
            .map_err(|error| describe(&error))
        }));
        self.emit_mods();
    }

    pub(crate) fn mods_saved(&mut self, result: Result<(), String>) {
        // ACKs never install profiles: a newer edit or DELETE may already be visible.
        if self.settings.mods.saves.complete(result, "mods") {
            self.emit_mods();
        }
    }

    pub(crate) async fn flush_mods_saves(&mut self) {
        self.settings.mods.saves.error.clear();
        let mut errors = Vec::new();
        self.settings.finish_mods_editing();
        loop {
            self.start_mods_save();
            let Some(task) = self.settings.mods.saves.save_task.take() else {
                break;
            };
            self.mods_saved(task.await.unwrap_or_else(|error| Err(error.to_string())));
            if let Some(error) = self.settings.mods.saves.skip_failed() {
                eprintln!("{error}");
                errors.push(error);
            }
        }
        self.settings.mods.saves.error = errors.join("\n");
        self.emit_mods();
    }
}
