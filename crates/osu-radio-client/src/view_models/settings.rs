//! Settings state stays usable without a server; adapters own storage I/O only.
use super::{Track, TrackNamePreferences, TrackSort, volume::VolumeWork};
use crate::OsuFolder;
use crate::controller::{OperationStatus, SettingsRetry, failure};
use crate::models::{AudioModsProfile, PlaybackAssignment};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::{task::JoinHandle, time::Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SettingsChange<S, T> {
    Settings(S),
    Track(i32, Option<T>),
}

impl<S, T> SettingsChange<S, T> {
    pub(crate) const fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Settings(_), Self::Settings(_)) => true,
            (Self::Track(a, _), Self::Track(b, _)) => *a == *b,
            _ => false,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Save<C> {
    pub(crate) change: C,
    pub(crate) deadline: Instant,
}

/// Debounced, target-coalesced persistence lane shared by volume and audio-mod settings.
pub(crate) struct SaveQueue<C> {
    pub(crate) error: String,
    pub(crate) pending: VecDeque<Save<C>>,
    pub(crate) saving: Option<Save<C>>,
    pub(crate) save_task: Option<JoinHandle<Result<(), String>>>,
}

impl<C> Default for SaveQueue<C> {
    fn default() -> Self {
        Self {
            error: String::new(),
            pending: VecDeque::new(),
            saving: None,
            save_task: None,
        }
    }
}

impl<S, T> SaveQueue<SettingsChange<S, T>> {
    pub(crate) fn is_saving(&self) -> bool {
        self.saving.is_some() || !self.pending.is_empty()
    }

    pub(crate) fn enqueue(&mut self, change: SettingsChange<S, T>) {
        let save = Save {
            change,
            deadline: Instant::now()
                .checked_add(Duration::from_millis(200))
                .unwrap_or_else(Instant::now),
        };
        if let Some(pending) = self
            .pending
            .iter_mut()
            .find(|p| p.change.same_target(&save.change))
        {
            *pending = save;
        } else {
            self.pending.push_back(save);
        }
        self.error.clear();
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        if self.save_task.is_some() || !self.error.is_empty() {
            return None;
        }
        self.pending.front().map(|save| save.deadline)
    }

    pub(crate) fn finish_editing(&mut self) {
        for pending in &mut self.pending {
            pending.deadline = Instant::now();
        }
    }

    pub(crate) fn take_due(&mut self) -> Option<SettingsChange<S, T>>
    where
        S: Clone,
        T: Clone,
    {
        if self
            .deadline()
            .is_none_or(|deadline| deadline > Instant::now())
        {
            return None;
        }
        let save = self.pending.pop_front()?;
        let change = save.change.clone();
        self.saving = Some(save);
        Some(change)
    }

    pub(crate) fn complete(&mut self, result: Result<(), String>, label: &str) -> bool {
        self.save_task = None;
        let Some(save) = self.saving.take() else {
            return false;
        };
        if let Err(error) = result
            && !self
                .pending
                .iter()
                .any(|p| p.change.same_target(&save.change))
        {
            self.pending.push_front(save);
            self.error = format!("Failed to save {label}: {error}");
        }
        true
    }

    pub(crate) fn skip_failed(&mut self) -> Option<String> {
        if self.error.is_empty() {
            return None;
        }
        // Attempt every independent target once at close, even if one final write fails.
        self.pending.pop_front();
        Some(std::mem::take(&mut self.error))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum SettingsGroup {
    Unicode,
    Discord,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsPreferences {
    pub name_preferences: TrackNamePreferences,
    pub discord_enabled: bool,
    pub unicode_error: String,
    pub discord_error: String,
}

#[derive(Default)]
pub struct SettingsViewModel {
    pub(crate) preferences: SettingsPreferences,
    pub(crate) sort: TrackSort,
    pub(crate) volume: VolumeWork,
    pub(crate) mods: super::mods::ModsWork,
    pub(crate) folders: Vec<OsuFolder>,
    pub(crate) selected_folder: Option<i32>,
    pub(crate) status: OperationStatus,
    pub(crate) picking: bool,
}

impl SettingsViewModel {
    #[must_use]
    pub const fn preferences(&self) -> &SettingsPreferences {
        &self.preferences
    }

    #[must_use]
    pub fn folders(&self) -> &[OsuFolder] {
        &self.folders
    }

    #[must_use]
    pub const fn selected_folder_id(&self) -> Option<i32> {
        self.selected_folder
    }

    /// The single admission gate: volume and mods must both be loaded before any launch starts.
    #[must_use]
    pub(crate) const fn playback_ready(&self) -> bool {
        self.volume.settings.is_some() && self.mods.loaded
    }

    /// Individual absence is always 1x. Local writes (including DELETE) win over projections.
    #[must_use]
    pub fn effective_mods(
        &self,
        audio_id: Option<i32>,
        stored: Option<AudioModsProfile>,
    ) -> AudioModsProfile {
        self.mods.editor.effective(audio_id, stored)
    }

    /// Profile whose speed scales the selected track's displayed duration.
    #[must_use]
    pub fn selected_mods(&self, track: Option<&Track>) -> AudioModsProfile {
        self.effective_mods(
            track.map(|track| track.audio_source_id),
            track.and_then(|track| track.mods),
        )
    }

    #[must_use]
    pub const fn mods_loaded(&self) -> bool {
        self.mods.loaded
    }

    #[must_use]
    pub fn assignment_mods(&self, assignment: &PlaybackAssignment) -> AudioModsProfile {
        self.effective_mods(assignment.current_audio_source_id, assignment.mods)
    }

    #[must_use]
    pub(crate) fn effective_percent(&self, id: Option<i32>, stored: Option<u8>) -> u8 {
        let settings = self.volume.settings.unwrap_or_default();
        if settings.individual_volume_enabled {
            id.and_then(|id| self.volume.overrides.get(&id).copied().unwrap_or(stored))
                .unwrap_or(settings.global_volume_percent)
        } else {
            settings.global_volume_percent
        }
    }

    pub(crate) fn set_name_preferences(&mut self, preferences: TrackNamePreferences) -> bool {
        if self.preferences.name_preferences == preferences {
            return false;
        }
        self.preferences.name_preferences = preferences;
        self.preferences.unicode_error.clear();
        true
    }

    pub(crate) fn set_discord_enabled(&mut self, enabled: bool) {
        self.preferences.discord_enabled = enabled;
        self.preferences.discord_error.clear();
    }

    pub(crate) fn report_storage_error(&mut self, group: SettingsGroup, message: String) {
        match group {
            SettingsGroup::Unicode => self.preferences.unicode_error = message,
            SettingsGroup::Discord => self.preferences.discord_error = message,
        }
    }

    pub(crate) fn set_sort(&mut self, sort: TrackSort) -> bool {
        if self.sort == sort {
            return false;
        }
        self.sort = sort;
        true
    }

    pub(crate) fn replace_folder_rows(&mut self, folders: Vec<OsuFolder>) {
        self.selected_folder = self
            .selected_folder
            .filter(|id| folders.iter().any(|folder| folder.id == *id))
            .or_else(|| folders.first().map(|folder| folder.id));
        self.folders = folders;
    }

    pub(crate) fn select_folder(&mut self, id: Option<i32>) -> bool {
        if id.is_some() && !self.folders.iter().any(|folder| Some(folder.id) == id) {
            return false;
        }
        self.selected_folder = id;
        true
    }

    pub(crate) fn upsert_folder(&mut self, folder: OsuFolder) {
        if let Some(existing) = self.folders.iter_mut().find(|row| row.id == folder.id) {
            *existing = folder;
        } else {
            self.folders.push(folder);
        }
    }

    pub(crate) fn defer_assignment(&mut self, assignment: PlaybackAssignment) {
        if self
            .volume
            .deferred_assignment
            .as_ref()
            .is_none_or(|old| assignment.revision > old.revision)
        {
            self.volume.deferred_assignment = Some(assignment);
        }
    }

    pub(crate) fn finish_volume_editing(&mut self) {
        self.volume.saves.finish_editing();
    }

    pub(crate) fn finish_mods_editing(&mut self) {
        self.mods.editor.invalidate();
        self.mods.saves.finish_editing();
    }

    pub(crate) fn volume_deadline(&self) -> Option<Instant> {
        self.volume.saves.deadline()
    }

    pub(crate) fn mods_deadline(&self) -> Option<Instant> {
        self.mods.saves.deadline()
    }

    pub(crate) fn connection_pending(&mut self) {
        self.status = OperationStatus {
            loading: true,
            message: "Connecting…".into(),
            ..Default::default()
        };
    }

    pub(crate) const fn connection_finished(&mut self) {
        self.status.loading = false;
    }

    pub(crate) fn connection_failed(&mut self, error: String) {
        self.status = failure(error, SettingsRetry::Load);
    }
}
