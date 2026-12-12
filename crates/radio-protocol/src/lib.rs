#![cfg_attr(test, allow(clippy::expect_used, clippy::panic, clippy::unwrap_used))]

pub mod audio;
pub mod folders;
pub mod playback;
pub mod playlists;
pub mod serde_helpers;
pub mod tracks;

pub use audio::{
    AudioModsMode, AudioModsPatch, AudioModsProfile, AudioModsSettings, AudioSettings,
    AudioSettingsPatch, VolumeRequest,
};
pub use folders::{
    DiscoverFolders, DiscoveryDepth, FolderDiscoveryEvent, FolderMarker, FolderMetadata, OsuFolder,
    OsuFolderChanges, RegisterOsuFolder, UserData,
};
pub use playback::{
    PlaybackAssignment, PlaybackCommand, PlaybackMode, QueueAppendRequest, QueueAvailability,
    QueueEntry, QueueEntryId, QueueItemRef, QueueMoveRequest, QueuePlacement, QueueState,
    RepeatMode,
};
pub use playlists::{
    Playlist, PlaylistItem, PlaylistItemsRequest, PlaylistNameRequest, PlaylistPlayRequest,
    PlaylistSummary,
};
pub use tracks::{AudioDuration, LibraryTrack, TrackDifficulty};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn playback_command_roundtrips_pause_variants_and_rejects_unknown_fields() {
        for (command, wire) in [
            (
                PlaybackCommand::Play {
                    audio_source_id: None,
                },
                json!({"command": "play"}),
            ),
            (
                PlaybackCommand::Play {
                    audio_source_id: Some(7),
                },
                json!({"command": "play", "audio_source_id": 7}),
            ),
            (PlaybackCommand::Pause, json!({"command": "pause"})),
            (
                PlaybackCommand::PauseIfCurrent {
                    playback_token: u64::MAX,
                },
                json!({"command": "pause", "playback_token": u64::MAX}),
            ),
            (PlaybackCommand::Stop, json!({"command": "stop"})),
            (PlaybackCommand::Next, json!({"command": "next"})),
            (PlaybackCommand::Previous, json!({"command": "previous"})),
            (
                PlaybackCommand::Started { playback_token: 4 },
                json!({"command": "started", "playback_token": 4}),
            ),
            (
                PlaybackCommand::Finished { playback_token: 4 },
                json!({"command": "finished", "playback_token": 4}),
            ),
            (
                PlaybackCommand::Failed { playback_token: 4 },
                json!({"command": "failed", "playback_token": 4}),
            ),
            (
                PlaybackCommand::SetShuffle { enabled: true },
                json!({"command": "set_shuffle", "enabled": true}),
            ),
            (
                PlaybackCommand::SetRepeat {
                    mode: RepeatMode::One,
                },
                json!({"command": "set_repeat", "mode": "one"}),
            ),
        ] {
            assert_eq!(serde_json::to_value(&command).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<PlaybackCommand>(wire).unwrap(),
                command
            );
        }

        assert_eq!(
            serde_json::from_value::<PlaybackCommand>(json!({
                "command": "pause",
                "playback_token": null
            }))
            .unwrap(),
            PlaybackCommand::Pause
        );
        assert!(
            serde_json::from_value::<PlaybackCommand>(json!({
                "command": "pause",
                "unknown": true
            }))
            .is_err()
        );
    }

    #[test]
    fn queue_entry_id_and_move_request_enforce_wire_contract() {
        for id in [1, 9_007_199_254_740_993, i64::MAX] {
            let entry = QueueEntryId::new(id).unwrap();
            let encoded = serde_json::to_string(&entry).unwrap();
            assert_eq!(encoded, format!("\"{id}\""));
            assert_eq!(
                serde_json::from_str::<QueueEntryId>(&encoded).unwrap(),
                entry
            );
        }
        for invalid in [
            r#""0""#,
            r#""-1""#,
            r#""+1""#,
            r#"" 1""#,
            r#""9223372036854775808""#,
            "1",
            "null",
            r#""""#,
        ] {
            assert!(serde_json::from_str::<QueueEntryId>(invalid).is_err());
        }

        assert!(serde_json::from_value::<QueueMoveRequest>(json!({})).is_err());
        assert_eq!(
            serde_json::from_value::<QueueMoveRequest>(json!({"before_entry_id": null})).unwrap(),
            QueueMoveRequest {
                before_entry_id: None
            }
        );
        let id = QueueEntryId::new(42).unwrap();
        assert_eq!(
            serde_json::to_value(QueueMoveRequest {
                before_entry_id: Some(id)
            })
            .unwrap(),
            json!({"before_entry_id": "42"})
        );
        assert_eq!(
            serde_json::to_value(QueueMoveRequest {
                before_entry_id: None
            })
            .unwrap(),
            json!({"before_entry_id": null})
        );
    }

    #[test]
    fn patches_distinguish_omitted_and_null_fields() {
        assert_eq!(
            serde_json::from_value::<OsuFolderChanges>(json!({"enabled": true})).unwrap(),
            OsuFolderChanges {
                label: None,
                enabled: Some(true),
            }
        );
        assert_eq!(
            serde_json::from_value::<OsuFolderChanges>(json!({"label": null})).unwrap(),
            OsuFolderChanges {
                label: Some(None),
                enabled: None,
            }
        );
        assert_eq!(
            serde_json::to_value(OsuFolderChanges::label(None)).unwrap(),
            json!({"label": null})
        );
        assert_eq!(
            serde_json::to_value(OsuFolderChanges::enabled(false)).unwrap(),
            json!({"enabled": false})
        );

        assert_eq!(
            serde_json::from_value::<AudioModsPatch>(json!({})).unwrap(),
            AudioModsPatch::default()
        );
        assert!(
            serde_json::from_value::<AudioModsPatch>(json!({"individual_mods_enabled": null}))
                .is_err()
        );
        assert!(
            serde_json::from_value::<AudioSettingsPatch>(json!({"global_volume_percent": null}))
                .is_err()
        );
    }
}
