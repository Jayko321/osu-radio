//! Queue view state: stores lightweight row refs/fallbacks and projects `QueueView` from `TrackCache`.
use super::track_cache::queue_entry_metadata;
use super::{Track, TrackCache, TrackMetadata};
#[cfg(test)]
use crate::models::{PlaybackAssignment, PlaybackMode};
use crate::models::{
    PlaybackCommand, QueueAvailability, QueueEntry, QueueEntryId, QueueItemRef, QueuePlacement,
};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueRow {
    pub id: QueueEntryId,
    pub position: usize,
    pub audio_source_id: Option<i32>,
    pub playlist_item_id: Option<i32>,
    pub availability: QueueAvailability,
    pub track: Track,
}

impl From<QueueEntry> for QueueRow {
    fn from(entry: QueueEntry) -> Self {
        let metadata = queue_entry_metadata(&entry);
        let track = Track {
            audio_source_id: entry.audio_source_id.unwrap_or(-1),
            last_played_at_ms: entry.last_played_at_ms,
            volume_percent: entry.volume_percent,
            mods: entry.mods,
            cover_beatmap_id: entry.cover_beatmap_id,
            duration: None,
            metadata,
        };
        Self {
            id: entry.id,
            position: entry.position,
            audio_source_id: entry.audio_source_id,
            playlist_item_id: entry.playlist_item_id,
            availability: entry.availability,
            track,
        }
    }
}

/// Lightweight per-row identity and fallback context stored inside `QueueViewModel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QueueItem {
    pub(crate) id: QueueEntryId,
    pub(crate) position: usize,
    pub(crate) audio_source_id: Option<i32>,
    pub(crate) playlist_item_id: Option<i32>,
    pub(crate) availability: QueueAvailability,
    pub(crate) difficulty_name: Option<String>,
    pub(crate) cover_beatmap_id: Option<i32>,
    /// Preserved metadata for unavailable entries (or rows whose audio ID is absent from `TrackCache`).
    pub(crate) fallback: Option<Arc<TrackMetadata>>,
}

impl QueueItem {
    pub(crate) fn from_entry(entry: &QueueEntry) -> Self {
        let fallback = entry
            .audio_source_id
            .is_none()
            .then(|| queue_entry_metadata(entry));
        Self {
            id: entry.id,
            position: entry.position,
            audio_source_id: entry.audio_source_id,
            playlist_item_id: entry.playlist_item_id,
            availability: entry.availability,
            difficulty_name: entry.difficulty_name.clone(),
            cover_beatmap_id: entry.cover_beatmap_id,
            fallback,
        }
    }

    pub(crate) fn project(&self, cache: &TrackCache) -> QueueRow {
        let track = if let Some(audio_id) = self.audio_source_id
            && let Some(cached) = cache.get(audio_id)
        {
            let mut track = cached.clone();
            if track.cover_beatmap_id.is_none() {
                track.cover_beatmap_id = self.cover_beatmap_id;
            }
            if let Some(name) = self
                .difficulty_name
                .as_deref()
                .filter(|name| !name.trim().is_empty())
            {
                let suffix = format!(" | {name}");
                if track.subtitle_suffix != suffix {
                    track.subtitle_suffix = suffix;
                    track.subtitle = format!("{}{}", track.artist, track.subtitle_suffix);
                }
            }
            track
        } else {
            let mut track = Track {
                audio_source_id: self.audio_source_id.unwrap_or(-1),
                last_played_at_ms: None,
                volume_percent: None,
                mods: None,
                cover_beatmap_id: self.cover_beatmap_id,
                duration: None,
                metadata: self.fallback.clone().unwrap_or_else(|| {
                    Arc::new(TrackMetadata {
                        title: "Unknown title".into(),
                        artist: "Unknown artist".into(),
                        subtitle: "Unknown artist".into(),
                        title_original: None,
                        title_unicode: None,
                        artist_original: None,
                        artist_unicode: None,
                        subtitle_suffix: String::new(),
                        difficulties: Vec::new(),
                    })
                }),
            };
            track.apply_name_preferences(cache.preferences());
            track
        };
        QueueRow {
            id: self.id,
            position: self.position,
            audio_source_id: self.audio_source_id,
            playlist_item_id: self.playlist_item_id,
            availability: self.availability,
            track,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueAction {
    Refresh,
    Play(QueueEntryId),
    Remove(QueueEntryId),
    Move {
        id: QueueEntryId,
        before_entry_id: Option<QueueEntryId>,
    },
    ClearUpcoming,
    ClearAll,
    Insert {
        items: Vec<QueueItemRef>,
        placement: QueuePlacement,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueView {
    pub entries: Arc<Vec<QueueRow>>,
    pub current_entry_id: Option<QueueEntryId>,
    pub history_len: usize,
    pub mode: crate::models::PlaybackMode,
    pub waiting_for_check: bool,
    pub revision: u64,
    pub playback_token: u64,
    pub loading: bool,
    pub busy: bool,
    pub message: String,
    pub operation_error: Option<String>,
}

impl Default for QueueView {
    fn default() -> Self {
        Self {
            entries: Arc::default(),
            current_entry_id: None,
            history_len: 0,
            mode: crate::models::PlaybackMode::Stopped,
            waiting_for_check: false,
            revision: 0,
            playback_token: 0,
            loading: false,
            busy: false,
            message: String::new(),
            operation_error: None,
        }
    }
}

impl QueueView {
    /// Compatibility projection for the pre-T08 panel. Never feed history to its Repeater.
    pub fn upcoming(&self) -> impl Iterator<Item = &QueueRow> {
        self.entries.iter().skip(
            self.history_len
                .saturating_add(usize::from(self.current_entry_id.is_some())),
        )
    }
}

#[allow(clippy::struct_excessive_bools)] // Independent panel visibility, check, load, and mutation flags.
pub struct QueueViewModel {
    pub(crate) entries: Vec<QueueItem>,
    pub(crate) current_entry_id: Option<QueueEntryId>,
    pub(crate) history_len: usize,
    pub(crate) mode: crate::models::PlaybackMode,
    pub(crate) waiting_for_check: bool,
    pub(crate) revision: u64,
    pub(crate) playback_token: u64,
    pub(crate) loading: bool,
    pub(crate) busy: bool,
    pub(crate) message: String,
    pub(crate) operation_error: Option<String>,
    pub(crate) open: bool,
    pub(crate) request: u64,
    pub(crate) task: Option<tokio::task::AbortHandle>,
}

impl Default for QueueViewModel {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            current_entry_id: None,
            history_len: 0,
            mode: crate::models::PlaybackMode::Stopped,
            waiting_for_check: false,
            revision: 0,
            playback_token: 0,
            loading: false,
            busy: false,
            message: String::new(),
            operation_error: None,
            open: false,
            request: 0,
            task: None,
        }
    }
}

impl QueueViewModel {
    #[must_use]
    pub(crate) fn project_view(&self, cache: &TrackCache) -> QueueView {
        QueueView {
            entries: Arc::new(
                self.entries
                    .iter()
                    .map(|item| item.project(cache))
                    .collect(),
            ),
            current_entry_id: self.current_entry_id,
            history_len: self.history_len,
            mode: self.mode,
            waiting_for_check: self.waiting_for_check,
            revision: self.revision,
            playback_token: self.playback_token,
            loading: self.loading,
            busy: self.busy,
            message: self.message.clone(),
            operation_error: self.operation_error.clone(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PlaylistPlayback {
    Play(i32, Option<i32>),
    Append(i32),
}

#[derive(Clone)]
pub(crate) struct PendingPlayback {
    pub(crate) command: PlaybackCommand,
    pub(crate) playlist: Option<PlaylistPlayback>,
    pub(crate) queue: Option<QueueAction>,
    pub(crate) expected_token: Option<u64>,
}

impl PendingPlayback {
    pub(crate) const fn command(command: PlaybackCommand) -> Self {
        Self {
            command,
            playlist: None,
            queue: None,
            expected_token: None,
        }
    }

    pub(crate) const fn token_bound(command: PlaybackCommand, token: u64) -> Self {
        Self {
            command,
            playlist: None,
            queue: None,
            expected_token: Some(token),
        }
    }

    pub(crate) const fn playlist(playlist: PlaylistPlayback) -> Self {
        Self {
            command: PlaybackCommand::Play {
                audio_source_id: None,
            },
            playlist: Some(playlist),
            queue: None,
            expected_token: None,
        }
    }

    pub(crate) const fn queue(action: QueueAction) -> Self {
        Self {
            command: PlaybackCommand::Play {
                audio_source_id: None,
            },
            playlist: None,
            queue: Some(action),
            expected_token: None,
        }
    }
}

#[cfg(test)]
mod t07_tests;
#[cfg(test)]
mod t09_tests;
#[cfg(test)]
mod tests;
