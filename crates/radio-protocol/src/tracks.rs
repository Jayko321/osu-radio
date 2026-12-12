use serde::{Deserialize, Serialize};

use crate::{audio::AudioModsProfile, serde_helpers::optional_volume_percent};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = DurationResponse))]
pub struct AudioDuration {
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = TrackResponse))]
pub struct LibraryTrack {
    pub audio_source_id: i32,
    #[serde(default)]
    pub last_played_at_ms: Option<i64>,
    #[serde(default, deserialize_with = "optional_volume_percent")]
    pub volume_percent: Option<u8>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub mods: Option<AudioModsProfile>,
    pub title: Option<String>,
    pub title_unicode: Option<String>,
    pub artist: Option<String>,
    pub artist_unicode: Option<String>,
    pub cover_beatmap_id: Option<i32>,
    pub difficulties: Vec<TrackDifficulty>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TrackDifficulty {
    #[serde(default)]
    pub osu_last_played_at_ms: Option<i64>,
    pub beatmap_id: i32,
    pub beatmap_set_id: i32,
    #[serde(default)]
    pub beatmap_set_online_id: Option<i32>,
    pub difficulty_name: Option<String>,
    pub set_has_multiple_audio_sources: bool,
}
