use serde::{Deserialize, Serialize};

use crate::{
    audio::AudioModsProfile,
    serde_helpers::{optional_volume_percent, required_nullable},
    tracks::LibraryTrack,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum PlaybackMode {
    #[default]
    Stopped,
    Paused,
    Playing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    /// The button cycle: Off -> All -> One -> Off.
    #[must_use]
    pub const fn cycled(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// Independent queue entry identity: a positive BIGINT carried as a decimal string, never a JSON number.
/// Serialize to a string before crossing any Qt/QML boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(
    feature = "openapi",
    schema(
        as = EntryId,
        value_type = String,
        pattern = "^0*[1-9][0-9]*$",
        example = "9223372036854775807"
    )
)]
pub struct QueueEntryId(i64);

impl QueueEntryId {
    pub const fn new(value: i64) -> Result<Self, &'static str> {
        if value > 0 {
            Ok(Self(value))
        } else {
            Err("Queue entry ID must be positive")
        }
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

impl TryFrom<String> for QueueEntryId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Expected a positive decimal i64 string");
        }
        value
            .parse::<i64>()
            .map_err(|_| "Expected a positive decimal i64 string")
            .and_then(Self::new)
    }
}

impl From<QueueEntryId> for String {
    fn from(id: QueueEntryId) -> Self {
        id.to_string()
    }
}

impl std::fmt::Display for QueueEntryId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = Availability))]
pub enum QueueAvailability {
    Checking,
    Available,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = QueueEntryResponse))]
pub struct QueueEntry {
    pub id: QueueEntryId,
    pub position: usize,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub audio_source_id: Option<i32>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub playlist_item_id: Option<i32>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub title: Option<String>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub title_unicode: Option<String>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub artist: Option<String>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub artist_unicode: Option<String>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub difficulty_name: Option<String>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub beatmap_id: Option<i32>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub beatmap_set_id: Option<i32>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub cover_beatmap_id: Option<i32>,
    pub availability: QueueAvailability,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub last_played_at_ms: Option<i64>,
    #[serde(deserialize_with = "optional_volume_percent")]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub volume_percent: Option<u8>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub mods: Option<AudioModsProfile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = QueueItem))]
pub enum QueueItemRef {
    Audio { audio_source_id: i32 },
    PlaylistItem { playlist_id: i32, item_id: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = Placement))]
pub enum QueuePlacement {
    End,
    Next,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = AppendRequest))]
pub struct QueueAppendRequest {
    pub items: Vec<QueueItemRef>,
    pub placement: QueuePlacement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = MoveRequest))]
pub struct QueueMoveRequest {
    #[serde(deserialize_with = "required_nullable")]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub before_entry_id: Option<QueueEntryId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = QueueResponse))]
pub struct QueueState {
    pub entries: Vec<QueueEntry>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub current_entry_id: Option<QueueEntryId>,
    pub history_len: usize,
    pub mode: PlaybackMode,
    pub waiting_for_check: bool,
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub shuffle: bool,
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub repeat: RepeatMode,
    pub revision: u64,
    pub playback_token: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlaybackResponse))]
#[allow(clippy::struct_excessive_bools)] // Mirrors independent JSON flags of the wire contract.
pub struct PlaybackAssignment {
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub current_entry_id: Option<QueueEntryId>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub availability: Option<QueueAvailability>,
    pub waiting_for_check: bool,
    #[serde(default, deserialize_with = "optional_volume_percent")]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub volume_percent: Option<u8>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub mods: Option<AudioModsProfile>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub current_audio_source_id: Option<i32>,
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub current_playlist_item_id: Option<i32>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub track: Option<LibraryTrack>,
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub duration_ms: Option<u64>,
    pub mode: PlaybackMode,
    /// Absent from servers that predate queue modes.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub shuffle: bool,
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub repeat: RepeatMode,
    pub revision: u64,
    pub playback_token: u64,
    pub can_next: bool,
    pub can_previous: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "PlaybackCommandWire", into = "PlaybackCommandWire")]
pub enum PlaybackCommand {
    Play { audio_source_id: Option<i32> },
    Pause,
    PauseIfCurrent { playback_token: u64 },
    Stop,
    Next,
    Previous,
    Started { playback_token: u64 },
    Finished { playback_token: u64 },
    Failed { playback_token: u64 },
    SetShuffle { enabled: bool },
    SetRepeat { mode: RepeatMode },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = CommandRequest))]
enum PlaybackCommandWire {
    Play {
        #[serde(skip_serializing_if = "Option::is_none")]
        audio_source_id: Option<i32>,
    },
    Pause {
        #[serde(skip_serializing_if = "Option::is_none")]
        playback_token: Option<u64>,
    },
    Stop,
    Next,
    Previous,
    Started {
        playback_token: u64,
    },
    Finished {
        playback_token: u64,
    },
    Failed {
        playback_token: u64,
    },
    SetShuffle {
        enabled: bool,
    },
    SetRepeat {
        mode: RepeatMode,
    },
}

impl From<PlaybackCommandWire> for PlaybackCommand {
    fn from(wire: PlaybackCommandWire) -> Self {
        match wire {
            PlaybackCommandWire::Play { audio_source_id } => Self::Play { audio_source_id },
            PlaybackCommandWire::Pause {
                playback_token: None,
            } => Self::Pause,
            PlaybackCommandWire::Pause {
                playback_token: Some(playback_token),
            } => Self::PauseIfCurrent { playback_token },
            PlaybackCommandWire::Stop => Self::Stop,
            PlaybackCommandWire::Next => Self::Next,
            PlaybackCommandWire::Previous => Self::Previous,
            PlaybackCommandWire::Started { playback_token } => Self::Started { playback_token },
            PlaybackCommandWire::Finished { playback_token } => Self::Finished { playback_token },
            PlaybackCommandWire::Failed { playback_token } => Self::Failed { playback_token },
            PlaybackCommandWire::SetShuffle { enabled } => Self::SetShuffle { enabled },
            PlaybackCommandWire::SetRepeat { mode } => Self::SetRepeat { mode },
        }
    }
}

impl From<PlaybackCommand> for PlaybackCommandWire {
    fn from(command: PlaybackCommand) -> Self {
        match command {
            PlaybackCommand::Play { audio_source_id } => Self::Play { audio_source_id },
            PlaybackCommand::Pause => Self::Pause {
                playback_token: None,
            },
            PlaybackCommand::PauseIfCurrent { playback_token } => Self::Pause {
                playback_token: Some(playback_token),
            },
            PlaybackCommand::Stop => Self::Stop,
            PlaybackCommand::Next => Self::Next,
            PlaybackCommand::Previous => Self::Previous,
            PlaybackCommand::Started { playback_token } => Self::Started { playback_token },
            PlaybackCommand::Finished { playback_token } => Self::Finished { playback_token },
            PlaybackCommand::Failed { playback_token } => Self::Failed { playback_token },
            PlaybackCommand::SetShuffle { enabled } => Self::SetShuffle { enabled },
            PlaybackCommand::SetRepeat { mode } => Self::SetRepeat { mode },
        }
    }
}

#[cfg(feature = "openapi")]
impl utoipa::PartialSchema for PlaybackCommand {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        <PlaybackCommandWire as utoipa::PartialSchema>::schema()
    }
}

#[cfg(feature = "openapi")]
impl utoipa::ToSchema for PlaybackCommand {
    fn name() -> std::borrow::Cow<'static, str> {
        <PlaybackCommandWire as utoipa::ToSchema>::name()
    }

    fn schemas(
        schemas: &mut Vec<(
            String,
            utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>,
        )>,
    ) {
        <PlaybackCommandWire as utoipa::ToSchema>::schemas(schemas);
    }
}
