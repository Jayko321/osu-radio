use super::settings::{SaveQueue, SettingsChange};
use crate::models::{AudioSettings, PlaybackAssignment};
use std::collections::HashMap;
#[cfg(test)]
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent load/save and selected-track flags for adapters.
pub struct AudioSettingsState {
    pub settings: AudioSettings,
    pub loaded: bool,
    pub loading: bool,
    pub saving: bool,
    pub error: String,
    pub selected_audio_id: Option<i32>,
    pub selected_volume_percent: u8,
    pub selected_has_override: bool,
}

pub(crate) type Change = SettingsChange<AudioSettings, u8>;

pub(crate) fn volume_to_percent(volume: f64) -> Option<u8> {
    if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
        return None;
    }
    #[allow(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )] // Validated finite 0..=1, rounded to 0..=100.
    Some((volume * 100.0).round() as u8)
}

#[derive(Default)]
pub(crate) struct VolumeWork {
    pub settings: Option<AudioSettings>,
    pub(crate) loading: bool,
    // Local values win over reads started before the edit, including a pending DELETE (None).
    pub(crate) overrides: HashMap<i32, Option<u8>>,
    pub(crate) saves: SaveQueue<Change>,
    pub(crate) stream_started: bool,
    pub deferred_assignment: Option<PlaybackAssignment>,
}

#[cfg(test)]
mod tests;
