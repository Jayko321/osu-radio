//! Selected/current presentation and the common Play/Pause/Resume rules.
use super::{
    Track, TrackCache,
    playlists::project_playlist_item,
    queue::{PendingPlayback, PlaylistPlayback},
};
use crate::{
    models::{PlaybackAssignment, PlaybackCommand, PlaybackMode, PlaylistItem, RepeatMode},
    playback::{Playback, PlaybackParameters, PlayerState},
};
use std::{collections::VecDeque, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent presentation and transport availability flags.
pub struct PlayerPresentation {
    pub current_entry_id: Option<crate::models::QueueEntryId>,
    pub waiting_for_check: bool,
    pub selected_track: Option<Track>,
    pub selected_playlist_item_id: Option<i32>,
    pub selected_is_playing: bool,
    pub can_play: bool,
    pub can_seek: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    /// A connected session has delivered an assignment, so mode commands are accepted.
    pub can_change_modes: bool,
    /// Presentation time: source position/duration divided by `speed_percent`.
    /// `AppCommand::Seek` takes this same coordinate and converts back exactly once.
    pub position: Duration,
    pub duration: Option<Duration>,
    /// Speed of the sounding launch when the selection is current, else of the selected track's own profile.
    /// A change invalidates an in-progress drag together with the launch.
    pub speed_percent: u16,
    /// Presentation duration of the selection even when it is not the current launch.
    pub selected_duration: Option<Duration>,
    /// Session-only player state; independent of every saved volume.
    pub muted: bool,
    pub message: String,
}

impl Default for PlayerPresentation {
    fn default() -> Self {
        Self {
            current_entry_id: None,
            waiting_for_check: false,
            selected_track: None,
            selected_playlist_item_id: None,
            selected_is_playing: false,
            can_play: false,
            can_seek: false,
            can_next: false,
            can_previous: false,
            shuffle: false,
            repeat: RepeatMode::Off,
            can_change_modes: false,
            position: Duration::ZERO,
            duration: None,
            speed_percent: 100,
            selected_duration: None,
            muted: false,
            message: String::new(),
        }
    }
}

/// `duration * numerator / denominator` in integer nanoseconds, so 4:00 at 150% is exactly 2:40.
pub(crate) fn scaled(duration: Duration, numerator: u16, denominator: u16) -> Duration {
    let nanos = duration
        .as_nanos()
        .saturating_mul(u128::from(numerator))
        .checked_div(u128::from(denominator))
        .unwrap_or(0);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)] // Clamped to 50..=200.
pub(crate) fn speed_percent(parameters: PlaybackParameters) -> u16 {
    (parameters.speed * 100.0).round().clamp(50.0, 200.0) as u16
}

/// Reference to the currently displayed selection without duplicating canonical `Track` state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SelectedTrack {
    Cached(i32),
    PlaylistItem(Box<PlaylistItem>),
}

impl SelectedTrack {
    #[must_use]
    pub(crate) const fn audio_source_id(&self) -> Option<i32> {
        match self {
            Self::Cached(id) => Some(*id),
            Self::PlaylistItem(item) => item.audio_source_id,
        }
    }

    #[must_use]
    pub(crate) fn project(&self, cache: &TrackCache) -> Option<Track> {
        match self {
            Self::Cached(id) => cache.get(*id).cloned(),
            Self::PlaylistItem(item) => Some(project_playlist_item(item, cache).track),
        }
    }
}

#[derive(Default)]
pub struct PlayerViewModel {
    pub(crate) current_audio_id: Option<i32>,
    pub(crate) selected: Option<SelectedTrack>,
    pub(crate) assignment: Option<PlaybackAssignment>,
    pub(crate) commands: VecDeque<PendingPlayback>,
    pub(crate) command_busy: bool,
    pub(crate) pending_start: Option<u64>,
    pub(crate) playback: Playback,
    pub(crate) transport_error: Option<String>,
    pub(crate) muted: bool,
}

pub(crate) enum PrimaryAction {
    Playback(PlaybackCommand),
    Playlist(PlaylistPlayback),
}

impl PlayerViewModel {
    /// Beyond this shown position, Previous restarts the sounding track instead of leaving it.
    const PREVIOUS_RESTART_AFTER: Duration = Duration::from_secs(3);

    #[must_use]
    pub const fn playback(&self) -> &Playback {
        &self.playback
    }

    #[must_use]
    pub(crate) fn selected_audio_id(&self) -> Option<i32> {
        self.selected
            .as_ref()
            .and_then(SelectedTrack::audio_source_id)
    }

    #[must_use]
    pub(crate) fn current_track<'a>(&self, cache: &'a TrackCache) -> Option<&'a Track> {
        self.current_audio_id.and_then(|id| cache.get(id))
    }

    #[must_use]
    pub(crate) fn selected_track(&self, cache: &TrackCache) -> Option<Track> {
        self.selected
            .as_ref()
            .and_then(|selected| selected.project(cache))
    }

    pub(crate) fn select(&mut self, selected: Option<SelectedTrack>) {
        self.selected = selected;
    }

    pub(crate) fn system_launch(&self) -> Option<osu_radio_media_controls::LaunchKey> {
        let assignment = self.assignment.as_ref()?;
        Some(osu_radio_media_controls::LaunchKey {
            entry_id: assignment.current_entry_id?.get(),
            playback_token: assignment.playback_token,
        })
    }

    pub(crate) fn system_worker_current(&self) -> bool {
        self.assignment.as_ref().is_some_and(|assignment| {
            assignment.playback_token == self.playback.playback_token
                && assignment.current_entry_id == self.playback.current_entry_id
                && assignment.current_audio_source_id == self.playback.current_audio_id
                && !assignment.waiting_for_check
        })
    }

    /// Whether Previous would restart the sounding track locally. It then stays available
    /// even where the server has no previous entry (the first one).
    pub(crate) fn previous_restarts(&self) -> bool {
        let sounding = self.system_worker_current()
            && self.playback.has_source
            && self.playback.loading_audio_id.is_none()
            && self.playback.error.is_none()
            && matches!(
                self.playback.snapshot.state,
                PlayerState::Playing | PlayerState::Paused
            );
        let shown = scaled(
            self.playback.snapshot.position,
            100,
            speed_percent(self.playback.snapshot.parameters),
        );
        self.assignment.is_some() && sounding && shown > Self::PREVIOUS_RESTART_AFTER
    }

    pub(crate) fn system_snapshot(
        &self,
        current_track: Option<&Track>,
        connected: bool,
        settings_loaded: bool,
        volume: f64,
        preferences: crate::TrackNamePreferences,
        individual_volume: bool,
    ) -> osu_radio_media_controls::Snapshot {
        use osu_radio_media_controls::{Capabilities, PlaybackStatus, Repeat, Snapshot};
        let assignment = self.assignment.as_ref();
        let launch = self.system_launch();
        let track = current_track.filter(|track| {
            launch.is_some()
                && assignment
                    .is_some_and(|a| a.current_audio_source_id == Some(track.audio_source_id))
        });
        let worker_current = launch.is_some() && self.system_worker_current();
        let observed = worker_current
            && self.playback.loading_audio_id.is_none()
            && self.playback.error.is_none();
        let duration = worker_current
            .then_some(self.playback.snapshot.duration)
            .flatten()
            .or_else(|| track.and_then(|track| track.duration));
        let status = if observed {
            match self.playback.snapshot.state {
                PlayerState::Playing if self.playback.has_source => PlaybackStatus::Playing,
                PlayerState::Paused => PlaybackStatus::Paused,
                _ => PlaybackStatus::Stopped,
            }
        } else {
            PlaybackStatus::Stopped
        };
        let ready = connected && settings_loaded;
        let has_queue = assignment
            .is_some_and(|a| a.current_entry_id.is_some() || a.can_next || a.can_previous);
        Snapshot {
            launch,
            metadata: track.map(|track| track.system_metadata(preferences)),
            duration,
            status,
            // Source coordinates plus the sounding launch's applied speed; never the selected profile.
            rate: if observed {
                f64::from(self.playback.snapshot.parameters.speed)
            } else {
                1.0
            },
            position: if observed {
                self.playback.snapshot.position
            } else {
                Duration::ZERO
            },
            seek_serial: if worker_current {
                self.playback.seek_serial
            } else {
                0
            },
            volume,
            shuffle: assignment.is_some_and(|a| a.shuffle),
            repeat: assignment.map_or(Repeat::Off, |a| repeat_to_media(a.repeat)),
            capabilities: Capabilities {
                play: ready && has_queue,
                pause: ready
                    && launch.is_some()
                    && assignment.is_some_and(|a| a.mode == PlaybackMode::Playing),
                stop: ready
                    && launch.is_some()
                    && assignment.is_some_and(|a| a.mode != PlaybackMode::Stopped),
                next: ready && assignment.is_some_and(|a| a.can_next),
                previous: ready
                    && (assignment.is_some_and(|a| a.can_previous) || self.previous_restarts()),
                seek: ready
                    && observed
                    && self.playback.has_source
                    && duration.is_some_and(|duration| !duration.is_zero()),
                set_volume: ready
                    && (!individual_volume
                        || assignment
                            .and_then(|a| a.current_audio_source_id)
                            .is_some_and(|id| id >= 0)),
                set_modes: ready && assignment.is_some(),
            },
            artwork: None,
        }
    }

    pub(crate) fn primary_action(
        &self,
        selected: Option<&Track>,
        playlist: Option<(i32, i32)>,
    ) -> Option<PrimaryAction> {
        let selected = selected.filter(|track| track.audio_source_id >= 0)?;
        let current = if let Some((_, item)) = playlist {
            self.assignment
                .as_ref()
                .is_some_and(|assignment| assignment.current_playlist_item_id == Some(item))
        } else {
            self.assignment.as_ref().map_or_else(
                || self.playback.current_audio_id == Some(selected.audio_source_id),
                |assignment| assignment.current_audio_source_id == Some(selected.audio_source_id),
            )
        };
        if current {
            let playing = if playlist.is_some()
                || self
                    .assignment
                    .as_ref()
                    .is_some_and(|state| state.waiting_for_check)
            {
                self.assignment
                    .as_ref()
                    .is_some_and(|assignment| assignment.mode == PlaybackMode::Playing)
            } else {
                self.playback.snapshot.state == PlayerState::Playing
            };
            Some(PrimaryAction::Playback(if playing {
                PlaybackCommand::Pause
            } else {
                PlaybackCommand::Play {
                    audio_source_id: None,
                }
            }))
        } else if let Some((id, item)) = playlist {
            Some(PrimaryAction::Playlist(PlaylistPlayback::Play(
                id,
                Some(item),
            )))
        } else {
            Some(PrimaryAction::Playback(PlaybackCommand::Play {
                audio_source_id: Some(selected.audio_source_id),
            }))
        }
    }

    #[must_use]
    pub fn presentation(
        &self,
        selected: Option<&Track>,
        selected_item_id: Option<i32>,
        selection_available: bool,
        connected: bool,
        audio_settings_loaded: bool,
        selected_mods: crate::models::AudioModsProfile,
    ) -> PlayerPresentation {
        let selected_current = selection_available
            && self.assignment.as_ref().is_none_or(|assignment| {
                !assignment.waiting_for_check
                    && assignment.playback_token == self.playback.playback_token
                    && assignment.current_entry_id == self.playback.current_entry_id
            })
            && selected.is_some_and(|track| {
                self.playback.current_audio_id == Some(track.audio_source_id)
                    && selected_item_id
                        .is_none_or(|item| self.playback.current_playlist_item_id == Some(item))
            });
        let percent = if selected_current {
            speed_percent(self.playback.snapshot.parameters)
        } else {
            selected_mods.speed_percent
        };
        let to_ui = |source: Duration| scaled(source, 100, percent);
        let duration = selected_current
            .then(|| {
                self.playback
                    .snapshot
                    .duration
                    .or_else(|| selected.and_then(|track| track.duration))
            })
            .flatten()
            .map(to_ui);
        PlayerPresentation {
            current_entry_id: self
                .assignment
                .as_ref()
                .and_then(|state| state.current_entry_id),
            waiting_for_check: self
                .assignment
                .as_ref()
                .is_some_and(|state| state.waiting_for_check),
            selected_track: selected.cloned(),
            selected_playlist_item_id: selected_item_id,
            selected_is_playing: selected_current
                && self.playback.snapshot.state == PlayerState::Playing,
            can_play: connected
                && audio_settings_loaded
                && selection_available
                && selected.is_some_and(|track| track.audio_source_id >= 0),
            can_seek: selected_current
                && self.playback.has_source
                && duration.is_some_and(|duration| !duration.is_zero()),
            can_next: self.playback.can_next,
            can_previous: self.playback.can_previous || self.previous_restarts(),
            shuffle: self.assignment.as_ref().is_some_and(|state| state.shuffle),
            repeat: self
                .assignment
                .as_ref()
                .map_or(RepeatMode::Off, |state| state.repeat),
            can_change_modes: connected && self.assignment.is_some(),
            position: if selected_current {
                to_ui(self.playback.snapshot.position)
            } else {
                Duration::ZERO
            },
            duration,
            speed_percent: percent,
            selected_duration: if selected_current {
                duration
            } else {
                selected.and_then(|track| track.duration).map(to_ui)
            },
            muted: self.muted,
            message: self.playback.error.clone().unwrap_or_else(|| {
                if self
                    .assignment
                    .as_ref()
                    .is_some_and(|state| state.waiting_for_check)
                {
                    "Checking audio…".into()
                } else if self.playback.loading_audio_id.is_some() {
                    "Loading audio…".into()
                } else {
                    String::new()
                }
            }),
        }
    }

    pub(crate) fn build_presentation(
        &self,
        selected: Option<&Track>,
        playlists: &super::PlaylistsViewModel,
        settings: &super::SettingsViewModel,
        connected: bool,
    ) -> PlayerPresentation {
        let detail = playlists.view.showing_detail();
        let mut presentation = self.presentation(
            selected,
            detail.then_some(playlists.view.selected_item_id).flatten(),
            !detail || playlists.view.selected_item().is_some(),
            connected,
            settings.playback_ready(),
            settings.selected_mods(selected),
        );
        if let Some(error) = &self.transport_error {
            presentation.message.clone_from(error);
        }
        presentation
    }

    pub(crate) fn accept_worker(&mut self, mut playback: Playback) -> Option<Playback> {
        if let Some(assignment) = &self.assignment {
            if playback.playback_token != assignment.playback_token {
                return None;
            }
            playback.can_next = assignment.can_next;
            playback.can_previous = assignment.can_previous;
            if playback.current_entry_id != assignment.current_entry_id {
                return None;
            }
            playback.current_playlist_item_id = assignment.current_playlist_item_id;
            playback.waiting_for_check = assignment.waiting_for_check;
        }
        self.playback = playback.clone();
        Some(playback)
    }

    pub(crate) fn device_failed(&mut self, token: u64) {
        self.commands.push_back(PendingPlayback::token_bound(
            PlaybackCommand::PauseIfCurrent {
                playback_token: token,
            },
            token,
        ));
    }
}

pub(crate) const fn repeat_to_media(mode: RepeatMode) -> osu_radio_media_controls::Repeat {
    match mode {
        RepeatMode::Off => osu_radio_media_controls::Repeat::Off,
        RepeatMode::All => osu_radio_media_controls::Repeat::All,
        RepeatMode::One => osu_radio_media_controls::Repeat::One,
    }
}

pub(crate) const fn repeat_from_media(repeat: osu_radio_media_controls::Repeat) -> RepeatMode {
    match repeat {
        osu_radio_media_controls::Repeat::Off => RepeatMode::Off,
        osu_radio_media_controls::Repeat::All => RepeatMode::All,
        osu_radio_media_controls::Repeat::One => RepeatMode::One,
    }
}
