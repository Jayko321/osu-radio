#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used
    )
)]

mod audio_mods;
mod audio_settings;
mod audio_source;
mod beatmap;
mod beatmap_metadata;
mod beatmap_set;
mod duration;
mod folder_selection;
mod listening_history;
mod osu_installation;
mod playlist;
mod queue;
mod search;
mod tag;
mod user_data;

pub use audio_mods::{
    AudioModsError, AudioModsMode, AudioModsPatch, AudioModsProfile, AudioModsService,
    AudioModsSettings,
};
pub use audio_settings::{AudioSettings, AudioSettingsError, AudioSettingsService};
pub use audio_source::AudioSourceService;
pub use beatmap::BeatmapService;
pub use beatmap_metadata::BeatmapMetadataService;
pub use beatmap_set::{BeatmapSetService, BeatmapSetWithAudio, LibraryTrack, TrackDifficulty};
pub use duration::probe_source_duration;
pub use folder_selection::{DiscoveryDepth, DiscoveryOptions, FolderCandidate, FolderDiscovery};
pub use listening_history::ListeningHistoryService;
pub use osu_installation::{FolderChanges, OsuInstallationService, RegisterFolderError};
pub use playlist::{
    MAX_PLAYLIST_COVER_BYTES, Playlist, PlaylistError, PlaylistItem, PlaylistService,
    PlaylistSummary,
};
pub use queue::{
    PlaybackAssignment, PlaybackCommand, PlaybackMode, QueueAvailability, QueueCheck, QueueEntry,
    QueueEntryId, QueueError, QueueItemRef, QueueLaunchSource, QueuePlacement, QueuePlaylistSource,
    QueueService, QueueSnapshot, QueueSnapshotEntry, QueueState, RepeatMode,
};
pub use radio_db::{RegisteredInstallation, metadata_hash, model};
pub use tag::TagService;
pub use user_data::{UserDataOverview, UserDataService};

use anyhow::Result;
use radio_db::{Database, Transaction, model::SourceType};
use std::collections::HashMap;

pub(crate) struct SourceMeta {
    pub dates: HashMap<(String, String), i64>,
    pub volumes: HashMap<(String, String), u8>,
    pub mods: HashMap<(String, String), AudioModsProfile>,
}

impl SourceMeta {
    pub(crate) fn key(source: &SourceType) -> (String, String) {
        (source.kind().to_owned(), source.location().to_owned())
    }

    pub(crate) async fn load(transaction: &Transaction, sources: &[SourceType]) -> Result<Self> {
        Ok(Self {
            dates: transaction.listening_history().for_sources(sources).await?,
            volumes: transaction.audio_volume().for_sources(sources).await?,
            mods: transaction.audio_mods().for_sources(sources).await?,
        })
    }
}

pub(crate) async fn fill_tracks_meta(
    transaction: &Transaction,
    tracks: &mut [LibraryTrack],
) -> Result<()> {
    let ids: Vec<_> = tracks.iter().map(|t| t.audio_source_id).collect();
    let dates = transaction
        .listening_history()
        .for_audio_sources(&ids)
        .await?;
    let volumes = transaction.audio_volume().for_audio_sources(&ids).await?;
    let mods = transaction.audio_mods().for_audio_sources(&ids).await?;
    for track in tracks {
        track.last_played_at_ms = dates.get(&track.audio_source_id).copied();
        track.volume_percent = volumes.get(&track.audio_source_id).copied();
        track.mods = mods.get(&track.audio_source_id).copied();
    }
    Ok(())
}

pub(crate) async fn fill_playlist_meta(
    transaction: &Transaction,
    playlist: &mut Playlist,
) -> Result<()> {
    let ids: Vec<_> = playlist
        .items
        .iter()
        .filter_map(|i| i.audio_source_id)
        .collect();
    let dates = transaction
        .listening_history()
        .for_audio_sources(&ids)
        .await?;
    let volumes = transaction.audio_volume().for_audio_sources(&ids).await?;
    let mods = transaction.audio_mods().for_audio_sources(&ids).await?;
    for item in &mut playlist.items {
        item.last_played_at_ms = item.audio_source_id.and_then(|id| dates.get(&id).copied());
        item.volume_percent = item
            .audio_source_id
            .and_then(|id| volumes.get(&id).copied());
        item.mods = item.audio_source_id.and_then(|id| mods.get(&id).copied());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub beatmap_sets: usize,
    pub beatmaps: usize,
    pub audio_sources: usize,
}

/// Shared application boundary for all persisted-model access.
#[derive(Clone)]
pub struct Services {
    database: Database,
}

impl Services {
    #[must_use]
    pub const fn audio_mods(&self) -> AudioModsService<'_> {
        AudioModsService {
            database: &self.database,
        }
    }
    #[must_use]
    pub const fn audio_settings(&self) -> AudioSettingsService<'_> {
        AudioSettingsService {
            database: &self.database,
        }
    }
    #[must_use]
    pub const fn listening_history(&self) -> ListeningHistoryService<'_> {
        ListeningHistoryService {
            repository: self.database.listening_history(),
        }
    }
    pub async fn connect(database_url: &str) -> Result<Self> {
        Ok(Self {
            database: Database::connect(database_url).await?,
        })
    }
    pub async fn check_connection(&self) -> Result<()> {
        self.database.check_connection().await
    }
    pub async fn migrate(&self) -> Result<()> {
        self.database.migrate().await
    }
    /// Explicitly discards application data; ordinary startup only migrates.
    pub async fn reset(&self) -> Result<()> {
        self.database.reset().await
    }
    #[must_use]
    pub const fn queue(&self) -> QueueService<'_> {
        QueueService {
            database: &self.database,
        }
    }
    #[must_use]
    pub const fn playlists(&self) -> PlaylistService<'_> {
        PlaylistService {
            database: &self.database,
        }
    }
    #[must_use]
    pub const fn user_data(&self) -> UserDataService<'_> {
        UserDataService { services: self }
    }
    #[must_use]
    pub const fn osu_installations(&self) -> OsuInstallationService<'_> {
        OsuInstallationService {
            database: &self.database,
        }
    }
    #[must_use]
    pub const fn beatmap_sets(&self) -> BeatmapSetService<'_> {
        BeatmapSetService {
            database: &self.database,
        }
    }
    #[must_use]
    pub const fn beatmaps(&self) -> BeatmapService<'_> {
        BeatmapService {
            repository: self.database.beatmaps(),
        }
    }
    #[must_use]
    pub const fn beatmap_metadata(&self) -> BeatmapMetadataService<'_> {
        BeatmapMetadataService {
            repository: self.database.beatmap_metadata(),
        }
    }
    #[must_use]
    pub const fn tags(&self) -> TagService<'_> {
        TagService {
            repository: self.database.tags(),
        }
    }
    #[must_use]
    pub const fn audio_sources(&self) -> AudioSourceService<'_> {
        AudioSourceService {
            repository: self.database.audio_sources(),
        }
    }
}

#[cfg(test)]
mod tests;
