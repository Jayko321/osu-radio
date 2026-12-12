use serde::{Deserialize, Serialize};

use crate::{audio::AudioModsProfile, serde_helpers::optional_volume_percent};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlaylistSummaryResponse))]
pub struct PlaylistSummary {
    pub id: i32,
    pub name: String,
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub item_count: u64,
    #[serde(default)]
    pub cover_beatmap_id: Option<i32>,
    #[serde(default)]
    pub custom_cover_revision: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlaylistItemResponse))]
pub struct PlaylistItem {
    #[serde(default)]
    pub osu_last_played_at_ms: Option<i64>,
    pub id: i32,
    #[serde(default)]
    pub last_played_at_ms: Option<i64>,
    #[serde(default, deserialize_with = "optional_volume_percent")]
    pub volume_percent: Option<u8>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub mods: Option<AudioModsProfile>,
    pub playlist_id: i32,
    pub source_kind: String,
    pub beatmap_hash: String,
    pub title: Option<String>,
    #[serde(default)]
    pub title_unicode: Option<String>,
    pub artist: Option<String>,
    #[serde(default)]
    pub artist_unicode: Option<String>,
    pub difficulty_name: Option<String>,
    pub beatmap_id: Option<i32>,
    pub beatmap_set_id: Option<i32>,
    pub audio_source_id: Option<i32>,
    pub cover_beatmap_id: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlaylistResponse))]
pub struct Playlist {
    pub id: i32,
    pub name: String,
    pub items: Vec<PlaylistItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = NameRequest))]
pub struct PlaylistNameRequest {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = ItemsRequest))]
pub struct PlaylistItemsRequest {
    pub beatmap_ids: Vec<i32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlayRequest))]
pub struct PlaylistPlayRequest {
    pub start_item_id: Option<i32>,
}
