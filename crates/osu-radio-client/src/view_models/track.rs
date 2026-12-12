use std::{sync::Arc, time::Duration};

/// Independent local display choices; source metadata stays unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackNamePreferences {
    pub use_unicode_titles: bool,
    pub use_unicode_artists: bool,
}

/// A library row is one stored audio source, even when several sets reference it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub audio_source_id: i32,
    pub last_played_at_ms: Option<i64>,
    pub volume_percent: Option<u8>,
    pub mods: Option<crate::models::AudioModsProfile>,
    pub cover_beatmap_id: Option<i32>,
    pub duration: Option<Duration>,
    pub metadata: Arc<TrackMetadata>,
}

/// Immutable snapshots shared with adapters; edits detach only this track's metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackMetadata {
    pub title: String,
    pub artist: String,
    pub subtitle: String,
    pub title_original: Option<String>,
    pub title_unicode: Option<String>,
    pub artist_original: Option<String>,
    pub artist_unicode: Option<String>,
    pub subtitle_suffix: String,
    pub difficulties: Vec<crate::models::TrackDifficulty>,
}

impl std::ops::Deref for Track {
    type Target = TrackMetadata;
    fn deref(&self) -> &Self::Target {
        &self.metadata
    }
}
impl std::ops::DerefMut for Track {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.metadata)
    }
}

impl Track {
    pub fn new(title: impl Into<String>, artist: impl Into<String>, duration: Duration) -> Self {
        let artist = artist.into();
        let title = title.into();
        Self {
            audio_source_id: 0,
            last_played_at_ms: None,
            volume_percent: None,
            mods: None,
            cover_beatmap_id: None,
            duration: Some(duration),
            metadata: Arc::new(TrackMetadata {
                title_original: Some(title.clone()),
                title_unicode: None,
                artist_original: Some(artist.clone()),
                artist_unicode: None,
                subtitle_suffix: String::new(),
                title,
                subtitle: artist.clone(),
                artist,
                difficulties: Vec::new(),
            }),
        }
    }

    pub fn apply_name_preferences(&mut self, preferences: TrackNamePreferences) {
        self.title = preferred_text(
            self.title_original.as_deref(),
            self.title_unicode.as_deref(),
            preferences.use_unicode_titles,
            "Unknown title",
        );
        self.artist = preferred_text(
            self.artist_original.as_deref(),
            self.artist_unicode.as_deref(),
            preferences.use_unicode_artists,
            "Unknown artist",
        );
        self.subtitle = format!("{}{}", self.artist, self.subtitle_suffix);
    }

    #[must_use]
    pub fn duration_label(&self) -> String {
        self.duration.map_or_else(
            || "--:--".to_owned(),
            |duration| {
                let seconds = duration.as_secs();
                format!("{:02}:{:02}", seconds / 60, seconds % 60)
            },
        )
    }

    #[must_use]
    pub fn meta(&self) -> String {
        format!("{} // {}", self.subtitle, self.duration_label())
    }
}

fn text(ordinary: Option<&str>, unicode: Option<&str>, unknown: &str) -> String {
    preferred_text(ordinary, unicode, false, unknown)
}

pub(crate) fn preferred_text(
    ordinary: Option<&str>,
    unicode: Option<&str>,
    prefer_unicode: bool,
    unknown: &str,
) -> String {
    preferred_optional_text(ordinary, unicode, prefer_unicode)
        .unwrap_or(unknown)
        .to_owned()
}

fn preferred_optional_text<'a>(
    ordinary: Option<&'a str>,
    unicode: Option<&'a str>,
    prefer_unicode: bool,
) -> Option<&'a str> {
    let (first, second) = if prefer_unicode {
        (unicode, ordinary)
    } else {
        (ordinary, unicode)
    };
    first
        .filter(|s| !s.trim().is_empty())
        .or_else(|| second.filter(|s| !s.trim().is_empty()))
}

impl Track {
    pub(crate) fn system_metadata(
        &self,
        preferences: TrackNamePreferences,
    ) -> osu_radio_media_controls::Metadata {
        osu_radio_media_controls::Metadata {
            title: preferred_optional_text(
                self.title_original.as_deref(),
                self.title_unicode.as_deref(),
                preferences.use_unicode_titles,
            )
            .map(str::to_owned),
            artist: preferred_optional_text(
                self.artist_original.as_deref(),
                self.artist_unicode.as_deref(),
                preferences.use_unicode_artists,
            )
            .map(str::to_owned),
        }
    }
}

#[must_use]
pub fn selection_after_refresh(tracks: &[Track], selected: Option<i32>) -> Option<i32> {
    selected
        .filter(|id| tracks.iter().any(|track| track.audio_source_id == *id))
        .or_else(|| tracks.first().map(|track| track.audio_source_id))
}

#[must_use]
pub(crate) fn selection_id_after_refresh(ids: &[i32], selected: Option<i32>) -> Option<i32> {
    selected
        .filter(|id| ids.contains(id))
        .or_else(|| ids.first().copied())
}

impl From<crate::models::LibraryTrack> for Track {
    fn from(track: crate::models::LibraryTrack) -> Self {
        let title = text(
            track.title.as_deref(),
            track.title_unicode.as_deref(),
            "Unknown title",
        );
        let artist = text(
            track.artist.as_deref(),
            track.artist_unicode.as_deref(),
            "Unknown artist",
        );
        let mut names = Vec::new();
        for map in &track.difficulties {
            if map.set_has_multiple_audio_sources {
                let name = text(map.difficulty_name.as_deref(), None, "Unknown difficulty");
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        let subtitle_suffix = if names.is_empty() {
            String::new()
        } else {
            format!(" | {}", names.join(", "))
        };
        let subtitle = format!("{artist}{subtitle_suffix}");
        Self {
            audio_source_id: track.audio_source_id,
            last_played_at_ms: track.last_played_at_ms,
            volume_percent: track.volume_percent,
            mods: track.mods,
            cover_beatmap_id: track.cover_beatmap_id,
            duration: None,
            metadata: Arc::new(TrackMetadata {
                title,
                artist,
                subtitle,
                title_original: track.title,
                title_unicode: track.title_unicode,
                artist_original: track.artist,
                artist_unicode: track.artist_unicode,
                subtitle_suffix,
                difficulties: track.difficulties,
            }),
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::models::{LibraryTrack, TrackDifficulty};

    fn difficulty(id: i32, name: Option<&str>, split: bool) -> TrackDifficulty {
        TrackDifficulty {
            osu_last_played_at_ms: None,
            beatmap_id: id,
            beatmap_set_id: 1,
            beatmap_set_online_id: None,
            difficulty_name: name.map(str::to_owned),
            set_has_multiple_audio_sources: split,
        }
    }

    fn library_track(
        id: i32,
        title: Option<&str>,
        title_unicode: Option<&str>,
        artist: Option<&str>,
        cover_beatmap_id: Option<i32>,
        difficulties: Vec<TrackDifficulty>,
    ) -> Track {
        Track::from(LibraryTrack {
            audio_source_id: id,
            last_played_at_ms: None,
            volume_percent: None,
            mods: None,
            title: title.map(str::to_owned),
            title_unicode: title_unicode.map(str::to_owned),
            artist: artist.map(str::to_owned),
            artist_unicode: None,
            cover_beatmap_id,
            difficulties,
        })
    }

    #[test]
    fn snapshots_share_metadata_and_isolate_presentation_edits() {
        let original = Track::new("Title", "Artist", Duration::from_secs(90));
        let mut snapshot = original.clone();
        assert!(Arc::ptr_eq(&original.metadata, &snapshot.metadata));
        snapshot.duration = Some(Duration::from_secs(91));
        snapshot.volume_percent = Some(42);
        assert!(Arc::ptr_eq(&original.metadata, &snapshot.metadata));
        snapshot.title_unicode = Some("曲".into());
        snapshot.apply_name_preferences(TrackNamePreferences {
            use_unicode_titles: true,
            use_unicode_artists: false,
        });
        assert_eq!(snapshot.title, "曲");
        assert_eq!(original.title, "Title");
        assert_eq!(original.duration, Some(Duration::from_secs(90)));
    }

    #[test]
    fn only_annotates_split_audio_and_deduplicates_difficulty_labels() {
        let tracks = vec![
            library_track(
                10,
                Some("Title"),
                None,
                Some("Artist"),
                Some(2),
                vec![
                    difficulty(1, Some("Easy"), true),
                    difficulty(2, Some("Hard"), true),
                    difficulty(4, Some("Another"), false),
                    difficulty(6, Some("Hard"), true),
                ],
            ),
            library_track(
                20,
                Some("Title"),
                None,
                Some("Artist"),
                None,
                vec![difficulty(3, Some("Insane"), true)],
            ),
            library_track(
                30,
                Some("Title"),
                None,
                Some("Artist"),
                None,
                vec![difficulty(5, Some("Normal"), false)],
            ),
        ];
        assert_eq!(tracks[0].subtitle, "Artist | Easy, Hard");
        assert_eq!(tracks[0].cover_beatmap_id, Some(2));
        assert_eq!(tracks[2].subtitle, "Artist");
        assert_eq!(selection_after_refresh(&tracks, Some(20)), Some(20));
        assert_eq!(selection_after_refresh(&tracks, Some(99)), Some(10));
        assert_eq!(selection_after_refresh(&[], Some(10)), None);
    }

    #[test]
    fn missing_metadata_and_duration_are_explicit() {
        let tracks = vec![
            library_track(
                7,
                Some(" "),
                Some("曲"),
                None,
                None,
                vec![difficulty(1, None, true)],
            ),
            library_track(8, None, None, None, None, Vec::new()),
        ];
        assert_eq!(tracks[0].title, "曲");
        assert_eq!(tracks[0].artist, "Unknown artist");
        assert_eq!(tracks[1].title, "Unknown title");
        assert_eq!(tracks[0].duration_label(), "--:--");
        assert_eq!(
            tracks[0].meta(),
            "Unknown artist | Unknown difficulty // --:--"
        );
        let track = Track::new("Title", "Artist", Duration::from_secs(3607));
        assert_eq!(track.duration_label(), "60:07");
        assert_eq!(track.meta(), "Artist // 60:07");
        assert_eq!(selection_after_refresh(&tracks, None), Some(7));
        assert_eq!(selection_after_refresh(&[], None), None);
    }
}
