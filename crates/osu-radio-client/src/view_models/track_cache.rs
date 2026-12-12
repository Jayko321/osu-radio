//! Single canonical store for track metadata and mutable per-audio-source fields.
use super::track::{Track, TrackMetadata, TrackNamePreferences};
use crate::models::{AudioModsProfile, LibraryTrack, PlaylistItem, QueueEntry, TrackDifficulty};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

/// Local override or known probe value applied when ingesting server track payloads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FieldOverride<T> {
    #[default]
    Keep,
    Set(Option<T>),
}

impl<T: Copy> FieldOverride<T> {
    pub(crate) fn from_map(map: &HashMap<i32, Option<T>>, id: i32) -> Self {
        map.get(&id).copied().map_or(Self::Keep, Self::Set)
    }

    pub(crate) const fn unwrap_or(self, fallback: Option<T>) -> Option<T> {
        match self {
            Self::Keep => fallback,
            Self::Set(value) => value,
        }
    }

    pub(crate) const fn flatten(self) -> Option<T> {
        match self {
            Self::Keep => None,
            Self::Set(value) => value,
        }
    }
}

/// Canonical local overrides and known probe duration applied during track ingestion.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TrackOverrides {
    pub(crate) duration: FieldOverride<Duration>,
    pub(crate) volume: FieldOverride<u8>,
    pub(crate) mods: FieldOverride<AudioModsProfile>,
}

/// Canonical client-side track state keyed by non-negative `audio_source_id`.
///
/// Library, Playlists, Queue, and Player store IDs plus row-specific context and project snapshots
/// from this cache on demand. Mutations (`duration`, `volume_percent`, `mods`, `last_played_at_ms`,
/// `TrackNamePreferences`) update one place instead of cascading across every list.
#[derive(Debug, Default)]
pub(crate) struct TrackCache {
    tracks: HashMap<i32, Track>,
    last_played: HashMap<i32, i64>,
    preferences: TrackNamePreferences,
}

impl TrackCache {
    #[must_use]
    pub(crate) fn get(&self, id: i32) -> Option<&Track> {
        self.tracks.get(&id)
    }

    #[must_use]
    pub(crate) fn contains(&self, id: i32) -> bool {
        self.tracks.contains_key(&id)
    }

    #[must_use]
    pub(crate) const fn preferences(&self) -> TrackNamePreferences {
        self.preferences
    }

    #[must_use]
    pub(crate) fn last_played(&self, id: i32) -> Option<i64> {
        self.last_played.get(&id).copied()
    }

    #[cfg(test)]
    pub(crate) fn has_last_played(&self, id: i32) -> bool {
        self.last_played.contains_key(&id)
    }

    /// Monotonically advances the remembered listening timestamp for `id`.
    /// Returns `true` when the canonical timestamp changed.
    pub(crate) fn record_last_played(&mut self, id: i32, timestamp_ms: i64) -> bool {
        if id < 0 {
            return false;
        }
        let changed = if let Some(known) = self.last_played.get_mut(&id) {
            if timestamp_ms > *known {
                *known = timestamp_ms;
                true
            } else {
                false
            }
        } else {
            self.last_played.insert(id, timestamp_ms);
            true
        };
        let canonical = self.last_played.get(&id).copied();
        if let Some(track) = self.tracks.get_mut(&id) {
            let track_changed = track.last_played_at_ms != canonical;
            track.last_played_at_ms = canonical;
            return changed || track_changed;
        }
        changed
    }

    /// Records a batch of `(audio_source_id, timestamp_ms)` pairs monotonically.
    #[cfg(test)]
    pub(crate) fn remember_dates(&mut self, dates: impl IntoIterator<Item = (i32, i64)>) -> bool {
        let mut changed = false;
        for (id, date) in dates {
            changed |= self.record_last_played(id, date);
        }
        changed
    }

    pub(crate) fn set_duration(&mut self, id: i32, duration: Option<Duration>) {
        if let Some(track) = self.tracks.get_mut(&id) {
            track.duration = duration;
        }
    }

    pub(crate) fn set_volume(&mut self, id: i32, percent: Option<u8>) {
        if let Some(track) = self.tracks.get_mut(&id) {
            track.volume_percent = percent;
        }
    }

    pub(crate) fn set_mods(&mut self, id: i32, mods: Option<AudioModsProfile>) {
        if let Some(track) = self.tracks.get_mut(&id) {
            track.mods = mods;
        }
    }

    pub(crate) fn set_name_preferences(&mut self, preferences: TrackNamePreferences) {
        self.preferences = preferences;
        for track in self.tracks.values_mut() {
            track.apply_name_preferences(preferences);
        }
    }

    /// Inserts or replaces a canonical track from an authoritative library response.
    pub(crate) fn upsert_library_track(&mut self, mut track: Track, overrides: TrackOverrides) {
        let id = track.audio_source_id;
        if id < 0 {
            return;
        }
        if let Some(date) = track.last_played_at_ms {
            self.record_last_played(id, date);
        }
        track.last_played_at_ms = self.last_played.get(&id).copied();
        if let FieldOverride::Set(duration) = overrides.duration {
            track.duration = duration;
        }
        if let FieldOverride::Set(volume) = overrides.volume {
            track.volume_percent = volume;
        }
        if let FieldOverride::Set(mods) = overrides.mods {
            track.mods = mods;
        }
        track.apply_name_preferences(self.preferences);
        self.tracks.insert(id, track);
    }

    /// Inserts or merges a canonical track from a playback assignment payload.
    /// Returns `(audio_source_id, last_played_changed)`.
    pub(crate) fn upsert_assignment_track(
        &mut self,
        wire: LibraryTrack,
        assignment_duration: Option<Duration>,
        assignment_volume: Option<u8>,
        assignment_mods: Option<AudioModsProfile>,
        overrides: TrackOverrides,
    ) -> (i32, bool) {
        let id = wire.audio_source_id;
        let has_wire_names = wire.title.is_some()
            || wire.title_unicode.is_some()
            || wire.artist.is_some()
            || wire.artist_unicode.is_some();
        let mut incoming = Track::from(wire);
        let last_played_changed = if id >= 0
            && let Some(date) = incoming.last_played_at_ms
        {
            self.record_last_played(id, date)
        } else {
            false
        };
        if id < 0 {
            return (id, false);
        }
        let canonical_last_played = self.last_played.get(&id).copied();
        let volume = overrides
            .volume
            .unwrap_or(assignment_volume.or(incoming.volume_percent));
        let mods = overrides.mods.unwrap_or(assignment_mods.or(incoming.mods));
        if let Some(existing) = self.tracks.get_mut(&id) {
            let track_date_changed = existing.last_played_at_ms != canonical_last_played;
            existing.last_played_at_ms = canonical_last_played;
            existing.volume_percent = volume;
            existing.mods = mods;
            existing.duration = assignment_duration
                .or_else(|| overrides.duration.flatten())
                .or(existing.duration);
            if incoming.cover_beatmap_id.is_some() {
                existing.cover_beatmap_id = incoming.cover_beatmap_id;
            }
            if has_wire_names {
                if incoming.difficulties.is_empty() && !existing.difficulties.is_empty() {
                    let meta = Arc::make_mut(&mut incoming.metadata);
                    meta.difficulties.clone_from(&existing.difficulties);
                    meta.subtitle_suffix.clone_from(&existing.subtitle_suffix);
                }
                incoming.apply_name_preferences(self.preferences);
                existing.metadata = incoming.metadata;
            }
            return (id, last_played_changed || track_date_changed);
        }
        incoming.last_played_at_ms = canonical_last_played;
        incoming.volume_percent = volume;
        incoming.mods = mods;
        incoming.duration = assignment_duration.or_else(|| overrides.duration.flatten());
        incoming.apply_name_preferences(self.preferences);
        self.tracks.insert(id, incoming);
        (id, last_played_changed)
    }

    /// Updates an already-cached track when an assignment arrives without an embedded track object.
    pub(crate) fn update_assignment_without_track(
        &mut self,
        audio_id: i32,
        assignment_duration: Option<Duration>,
        assignment_volume: Option<u8>,
        assignment_mods: Option<AudioModsProfile>,
        overrides: TrackOverrides,
    ) {
        if let Some(track) = self.tracks.get_mut(&audio_id) {
            if let Some(duration) = assignment_duration {
                track.duration = Some(duration);
            }
            match overrides.volume {
                FieldOverride::Set(volume) => track.volume_percent = volume,
                FieldOverride::Keep if assignment_volume.is_some() => {
                    track.volume_percent = assignment_volume;
                }
                FieldOverride::Keep => {}
            }
            match overrides.mods {
                FieldOverride::Set(mods) => track.mods = mods,
                FieldOverride::Keep if assignment_mods.is_some() => {
                    track.mods = assignment_mods;
                }
                FieldOverride::Keep => {}
            }
        }
    }

    /// Ingests canonical audio-source data from a playlist item without clobbering richer library metadata.
    pub(crate) fn ingest_playlist_item(&mut self, item: &PlaylistItem, overrides: TrackOverrides) {
        let Some(id) = item.audio_source_id.filter(|id| *id >= 0) else {
            return;
        };
        if let Some(date) = item.last_played_at_ms {
            self.record_last_played(id, date);
        }
        let canonical_last_played = self.last_played.get(&id).copied();
        if let Some(existing) = self.tracks.get_mut(&id) {
            existing.last_played_at_ms = canonical_last_played;
            if let FieldOverride::Set(duration) = overrides.duration {
                existing.duration = duration;
            }
            match overrides.volume {
                FieldOverride::Set(volume) => existing.volume_percent = volume,
                FieldOverride::Keep if item.volume_percent.is_some() => {
                    existing.volume_percent = item.volume_percent;
                }
                FieldOverride::Keep => {}
            }
            match overrides.mods {
                FieldOverride::Set(mods) => existing.mods = mods,
                FieldOverride::Keep if item.mods.is_some() => {
                    existing.mods = item.mods;
                }
                FieldOverride::Keep => {}
            }
            if existing.cover_beatmap_id.is_none() {
                existing.cover_beatmap_id = item.cover_beatmap_id;
            }
            return;
        }
        let mut track = Track::from_playlist_item(item);
        track.last_played_at_ms = canonical_last_played;
        if let FieldOverride::Set(duration) = overrides.duration {
            track.duration = duration;
        }
        if let FieldOverride::Set(volume) = overrides.volume {
            track.volume_percent = volume;
        }
        if let FieldOverride::Set(mods) = overrides.mods {
            track.mods = mods;
        }
        track.apply_name_preferences(self.preferences);
        self.tracks.insert(id, track);
    }

    /// Ingests canonical audio-source data from a queue entry without mutating `last_played` history
    /// and without overwriting richer library metadata.
    pub(crate) fn ingest_queue_entry(&mut self, entry: &QueueEntry, overrides: TrackOverrides) {
        let Some(id) = entry.audio_source_id.filter(|id| *id >= 0) else {
            return;
        };
        if let Some(existing) = self.tracks.get_mut(&id) {
            if existing.duration.is_none()
                && let Some(duration) = overrides.duration.flatten()
            {
                existing.duration = Some(duration);
            }
            if existing.cover_beatmap_id.is_none() {
                existing.cover_beatmap_id = entry.cover_beatmap_id;
            }
            if let FieldOverride::Set(volume) = overrides.volume {
                existing.volume_percent = volume;
            }
            if let FieldOverride::Set(mods) = overrides.mods {
                existing.mods = mods;
            }
            return;
        }
        let mut track = Track::from(LibraryTrack {
            audio_source_id: id,
            title: entry.title.clone(),
            title_unicode: entry.title_unicode.clone(),
            artist: entry.artist.clone(),
            artist_unicode: entry.artist_unicode.clone(),
            cover_beatmap_id: entry.cover_beatmap_id,
            last_played_at_ms: self
                .last_played
                .get(&id)
                .copied()
                .or(entry.last_played_at_ms),
            volume_percent: overrides.volume.unwrap_or(entry.volume_percent),
            mods: overrides.mods.unwrap_or(entry.mods),
            difficulties: entry
                .beatmap_id
                .zip(entry.beatmap_set_id)
                .map(|(beatmap_id, beatmap_set_id)| TrackDifficulty {
                    osu_last_played_at_ms: None,
                    beatmap_id,
                    beatmap_set_id,
                    beatmap_set_online_id: None,
                    difficulty_name: entry.difficulty_name.clone(),
                    set_has_multiple_audio_sources: false,
                })
                .into_iter()
                .collect(),
        });
        track.duration = overrides.duration.flatten();
        track.apply_name_preferences(self.preferences);
        self.tracks.insert(id, track);
    }

    /// Prunes cached tracks that are no longer referenced by any active view or playback state.
    /// Remembered `last_played` history is preserved across reloads.
    pub(crate) fn retain_referenced(&mut self, referenced: &HashSet<i32>) {
        self.tracks.retain(|id, _| referenced.contains(id));
    }

    #[cfg(test)]
    pub(crate) fn insert_for_test(&mut self, mut track: Track) {
        let id = track.audio_source_id;
        if id < 0 {
            return;
        }
        if let Some(date) = track.last_played_at_ms {
            self.record_last_played(id, date);
            track.last_played_at_ms = self.last_played.get(&id).copied();
        }
        track.apply_name_preferences(self.preferences);
        self.tracks.insert(id, track);
    }

    #[cfg(test)]
    pub(crate) fn get_mut_for_test(&mut self, id: i32) -> Option<&mut Track> {
        self.tracks.get_mut(&id)
    }
}

/// Builds fallback `TrackMetadata` for a queue entry (preserving difficulty suffix and raw names).
pub(crate) fn queue_entry_metadata(entry: &QueueEntry) -> Arc<TrackMetadata> {
    let mut track = Track::from(LibraryTrack {
        audio_source_id: entry.audio_source_id.unwrap_or(-1),
        title: entry.title.clone(),
        title_unicode: entry.title_unicode.clone(),
        artist: entry.artist.clone(),
        artist_unicode: entry.artist_unicode.clone(),
        cover_beatmap_id: entry.cover_beatmap_id,
        last_played_at_ms: entry.last_played_at_ms,
        volume_percent: entry.volume_percent,
        mods: entry.mods,
        difficulties: entry
            .beatmap_id
            .zip(entry.beatmap_set_id)
            .map(|(beatmap_id, beatmap_set_id)| TrackDifficulty {
                osu_last_played_at_ms: None,
                beatmap_id,
                beatmap_set_id,
                beatmap_set_online_id: None,
                difficulty_name: entry.difficulty_name.clone(),
                set_has_multiple_audio_sources: false,
            })
            .into_iter()
            .collect(),
    });
    if let Some(name) = entry
        .difficulty_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
    {
        track.subtitle_suffix = format!(" | {name}");
        track.apply_name_preferences(TrackNamePreferences::default());
    }
    track.metadata
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AudioModsMode, QueueAvailability, QueueEntryId};

    fn sample_track(id: i32, title: &str, unicode: &str) -> Track {
        Track::from(LibraryTrack {
            audio_source_id: id,
            last_played_at_ms: None,
            volume_percent: None,
            mods: None,
            title: Some(title.into()),
            title_unicode: Some(unicode.into()),
            artist: Some("Artist".into()),
            artist_unicode: Some("演奏者".into()),
            cover_beatmap_id: Some(id.saturating_add(100)),
            difficulties: Vec::new(),
        })
    }

    #[test]
    fn canonical_mutations_update_single_entry_and_prune_keeps_referenced_ids() {
        let mut cache = TrackCache::default();
        cache.upsert_library_track(sample_track(1, "Song", "曲"), TrackOverrides::default());
        cache.upsert_library_track(sample_track(2, "Other", "他"), TrackOverrides::default());
        cache.set_duration(1, Some(Duration::from_secs(42)));
        cache.set_volume(1, Some(75));
        let dt = AudioModsProfile {
            mode: AudioModsMode::Dt,
            speed_percent: 150,
            adjust_pitch: false,
        };
        cache.set_mods(1, Some(dt));
        assert!(cache.record_last_played(1, 100));
        assert!(!cache.record_last_played(1, 50));
        assert!(cache.record_last_played(1, 200));
        assert!(!cache.record_last_played(-1, 999));

        cache.set_name_preferences(TrackNamePreferences {
            use_unicode_titles: true,
            use_unicode_artists: true,
        });
        let cached = cache.get(1).unwrap();
        assert_eq!(cached.title, "曲");
        assert_eq!(cached.artist, "演奏者");
        assert_eq!(cached.duration, Some(Duration::from_secs(42)));
        assert_eq!(cached.volume_percent, Some(75));
        assert_eq!(cached.mods, Some(dt));
        assert_eq!(cached.last_played_at_ms, Some(200));

        let referenced = HashSet::from([1]);
        cache.retain_referenced(&referenced);
        assert!(cache.contains(1));
        assert!(!cache.contains(2));
        assert_eq!(cache.last_played(1), Some(200));
    }

    #[test]
    fn queue_ingestion_preserves_library_metadata_and_does_not_seed_last_played_history() {
        let mut cache = TrackCache::default();
        cache.upsert_library_track(
            sample_track(1, "Library", "図書館"),
            TrackOverrides::default(),
        );
        let entry = QueueEntry {
            id: QueueEntryId::new(1).unwrap(),
            position: 0,
            audio_source_id: Some(99),
            playlist_item_id: None,
            beatmap_id: Some(5),
            beatmap_set_id: Some(10),
            availability: QueueAvailability::Available,
            title: Some("Queued".into()),
            title_unicode: Some("待機".into()),
            artist: Some("Artist".into()),
            artist_unicode: None,
            difficulty_name: Some("Hard".into()),
            cover_beatmap_id: Some(500),
            last_played_at_ms: None,
            volume_percent: Some(33),
            mods: None,
        };
        cache.ingest_queue_entry(
            &entry,
            TrackOverrides {
                duration: FieldOverride::Set(Some(Duration::from_secs(30))),
                ..Default::default()
            },
        );
        assert!(!cache.has_last_played(99));
        let queued = cache.get(99).unwrap();
        assert_eq!(queued.title, "Queued");
        assert_eq!(queued.duration, Some(Duration::from_secs(30)));
        assert_eq!(queued.volume_percent, Some(33));
        assert_eq!(queued.subtitle_suffix, "");
    }
}
