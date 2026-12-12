use serde::{Deserialize, Serialize};

use crate::serde_helpers::{deserialize_present, volume_percent};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum AudioModsMode {
    #[default]
    None,
    Dt,
    Ht,
}

/// none requires 100/false, DT 101–200, HT 50–99. NC is DT with `adjust_pitch=true`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AudioModsProfile {
    pub mode: AudioModsMode,
    #[cfg_attr(feature = "openapi", schema(minimum = 50, maximum = 200))]
    pub speed_percent: u16,
    pub adjust_pitch: bool,
}

impl Default for AudioModsProfile {
    fn default() -> Self {
        Self {
            mode: AudioModsMode::None,
            speed_percent: 100,
            adjust_pitch: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = AudioModsResponse))]
pub struct AudioModsSettings {
    pub individual_mods_enabled: bool,
    pub global_profile: AudioModsProfile,
}

/// Only present fields are sent. Omitted fields are retained and the merged profile is validated before writing. Null is invalid.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AudioModsPatch {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub individual_mods_enabled: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub global_mode: Option<AudioModsMode>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present"
    )]
    #[cfg_attr(
        feature = "openapi",
        schema(nullable = false, minimum = 50, maximum = 200)
    )]
    pub global_speed_percent: Option<u16>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present"
    )]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub global_adjust_pitch: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = AudioSettingsResponse))]
pub struct AudioSettings {
    pub individual_volume_enabled: bool,
    #[serde(deserialize_with = "volume_percent")]
    pub global_volume_percent: u8,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            individual_volume_enabled: false,
            global_volume_percent: 100,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = SettingsPatch))]
pub struct AudioSettingsPatch {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present"
    )]
    pub individual_volume_enabled: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present"
    )]
    #[cfg_attr(feature = "openapi", schema(minimum = 0, maximum = 100))]
    pub global_volume_percent: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct VolumeRequest {
    #[cfg_attr(feature = "openapi", schema(minimum = 0, maximum = 100))]
    pub volume_percent: i32,
}
