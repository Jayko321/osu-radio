//! Mod editing rules and its independent, serialized persistence lane.
use super::settings::{SaveQueue, SettingsChange};
use crate::models::{AudioModsMode, AudioModsProfile, AudioModsSettings};
use std::collections::HashMap;

/// Capture from the latest state when opening an editor; never rebuild it from an audio ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModsEditTarget {
    pub audio_id: Option<i32>,
    epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModsEdit {
    CycleDt,
    ToggleHt,
    SetSpeed(u16),
    SetAdjustPitch(bool),
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModsAction {
    SetIndividual(bool),
    Edit {
        target: ModsEditTarget,
        edit: ModsEdit,
    },
    /// Finish keeps local edits and makes their writes due; it also invalidates late UI events.
    Finish(ModsEditTarget),
    Retry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent load/save/override flags for adapters.
pub struct AudioModsState {
    pub settings: AudioModsSettings,
    pub loaded: bool,
    pub loading: bool,
    pub saving: bool,
    pub error: String,
    pub target: Option<ModsEditTarget>,
    pub selected_profile: AudioModsProfile,
    pub selected_has_override: bool,
}

pub(crate) type Change = SettingsChange<AudioModsSettings, AudioModsProfile>;

/// Pure audio-mods editing state and target-epoch validation rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Editor {
    pub settings: AudioModsSettings,
    pub overrides: HashMap<i32, Option<AudioModsProfile>>,
    selected: Option<i32>,
    epoch: u64,
}

impl Editor {
    pub fn select(&mut self, id: Option<i32>) {
        if self.selected != id {
            self.invalidate();
            self.selected = id;
        }
    }

    pub const fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub const fn target(&self) -> Option<ModsEditTarget> {
        let individual = self.settings.individual_mods_enabled;
        if individual && self.selected.is_none() {
            return None;
        }
        Some(ModsEditTarget {
            audio_id: if individual { self.selected } else { None },
            epoch: self.epoch,
        })
    }

    pub fn stored(&self, id: i32, stored: Option<AudioModsProfile>) -> Option<AudioModsProfile> {
        self.overrides.get(&id).copied().unwrap_or(stored)
    }

    pub fn effective(&self, id: Option<i32>, stored: Option<AudioModsProfile>) -> AudioModsProfile {
        if self.settings.individual_mods_enabled {
            id.and_then(|id| self.stored(id, stored))
                .unwrap_or_default()
        } else {
            self.settings.global_profile
        }
    }

    pub const fn set_individual(&mut self, enabled: bool) -> Option<Change> {
        if self.settings.individual_mods_enabled == enabled {
            return None;
        }
        self.settings.individual_mods_enabled = enabled;
        self.invalidate();
        Some(Change::Settings(self.settings))
    }

    pub fn edit(
        &mut self,
        target: ModsEditTarget,
        edit: ModsEdit,
        stored: Option<AudioModsProfile>,
    ) -> Option<Change> {
        if self.target() != Some(target) {
            return None;
        }
        let old = self.effective(self.selected, stored);
        let profile = edited_profile(old, edit)?;
        if let Some(id) = target.audio_id {
            let profile = (profile.mode != AudioModsMode::None).then_some(profile);
            if self.stored(id, stored) == profile {
                return None;
            }
            self.overrides.insert(id, profile);
            Some(Change::Track(id, profile))
        } else {
            if old == profile {
                return None;
            }
            self.settings.global_profile = profile;
            Some(Change::Settings(self.settings))
        }
    }
}

fn edited_profile(mut profile: AudioModsProfile, edit: ModsEdit) -> Option<AudioModsProfile> {
    use AudioModsMode::{Dt, Ht, None as NoMod};
    match edit {
        ModsEdit::CycleDt => {
            profile = match (profile.mode, profile.adjust_pitch) {
                (Dt, false) => AudioModsProfile {
                    adjust_pitch: true,
                    ..profile
                },
                (Dt, true) => AudioModsProfile::default(),
                _ => AudioModsProfile {
                    mode: Dt,
                    speed_percent: 150,
                    adjust_pitch: false,
                },
            };
        }
        ModsEdit::ToggleHt => {
            profile = if profile.mode == Ht {
                AudioModsProfile::default()
            } else {
                AudioModsProfile {
                    mode: Ht,
                    speed_percent: 75,
                    adjust_pitch: false,
                }
            };
        }
        ModsEdit::SetSpeed(speed) => {
            let valid = match profile.mode {
                Dt => (101..=200).contains(&speed),
                Ht => (50..=99).contains(&speed),
                NoMod => false,
            };
            if !valid {
                return None;
            }
            profile.speed_percent = speed;
        }
        ModsEdit::SetAdjustPitch(pitch) => {
            if profile.mode == NoMod {
                return None;
            }
            profile.adjust_pitch = pitch;
        }
        ModsEdit::Clear => profile = AudioModsProfile::default(),
    }
    Some(profile)
}

#[derive(Default)]
pub(crate) struct ModsWork {
    pub editor: Editor,
    pub loaded: bool,
    pub loading: bool,
    pub saves: SaveQueue<Change>,
    pub load_request: u64,
    pub revision: u64,
}

#[cfg(test)]
mod tests;
