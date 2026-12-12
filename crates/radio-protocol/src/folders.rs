use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::serde_helpers::deserialize_present;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = DiscoverRequest))]
pub struct DiscoverFolders {
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<String>))]
    pub roots: Vec<PathBuf>,
    #[serde(default)]
    pub depth: DiscoveryDepth,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = Depth))]
pub enum DiscoveryDepth {
    Known,
    Shallow,
    #[default]
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = DiscoveryEvent))]
pub enum FolderDiscoveryEvent {
    Candidate {
        kind: String,
        root_path: String,
        marker_path: String,
        registered_id: Option<i32>,
    },
    Complete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = MarkerRequest))]
pub struct FolderMarker {
    pub marker_path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = MetadataResponse))]
pub struct FolderMetadata {
    pub beatmap_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = UserDataResponse))]
pub struct UserData {
    pub id: i32,
    pub osu_folders: Vec<OsuFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = OsuFolderResponse))]
pub struct OsuFolder {
    pub id: i32,
    #[cfg_attr(feature = "openapi", schema(example = "lazer"))]
    pub kind: String,
    pub root_path: String,
    pub marker_path: String,
    pub label: Option<String>,
    pub enabled: bool,
    #[cfg_attr(feature = "openapi", schema(example = "2026-01-01T00:00:00Z"))]
    pub last_scanned_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = RegisterOsuFolderRequest))]
pub struct RegisterOsuFolder {
    #[cfg_attr(feature = "openapi", schema(value_type = String, example = "D:/osu"))]
    pub path: PathBuf,
    #[serde(default)]
    pub label: Option<String>,
}

impl RegisterOsuFolder {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            label: None,
        }
    }

    pub fn labelled(path: impl Into<PathBuf>, label: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            label: Some(label.into()),
        }
    }
}

/// An absent field is left alone by the server; `label: Some(None)` clears the label.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = UpdateOsuFolderRequest))]
pub struct OsuFolderChanges {
    /// Absent leaves the label alone; an explicit `null` clears it.
    #[allow(clippy::option_option)]
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present"
    )]
    #[cfg_attr(
        feature = "openapi",
        schema(value_type = Option<String>, nullable = true)
    )]
    pub label: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl OsuFolderChanges {
    #[must_use]
    pub const fn label(label: Option<String>) -> Self {
        Self {
            label: Some(label),
            enabled: None,
        }
    }

    #[must_use]
    pub const fn enabled(enabled: bool) -> Self {
        Self {
            label: None,
            enabled: Some(enabled),
        }
    }
}
