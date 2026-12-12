#![allow(clippy::indexing_slicing)]
use super::*;
use crate::controller::{AppCommand, AppUpdate, Completed};
#[cfg(unix)]
use crate::models::{PlaybackAssignment, PlaybackCommand, PlaybackMode};
use crate::view_models::{TrackSort, queue::PlaylistPlayback};

fn playlist(id: i32) -> Playlist {
    Playlist {
        id,
        name: format!("Playlist {id}"),
        items: ["Easy", "Hard", "Missing"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                let item_id = i32::try_from(index).unwrap().saturating_add(1);
                PlaylistItem {
                    osu_last_played_at_ms: None,
                    id: item_id,
                    last_played_at_ms: None,
                    volume_percent: None,
                    mods: None,
                    playlist_id: id,
                    source_kind: "stable".into(),
                    beatmap_hash: name.into(),
                    title: Some("Song".into()),
                    title_unicode: Some("曲".into()),
                    artist_unicode: Some("作家".into()),
                    artist: Some("Artist".into()),
                    difficulty_name: Some(name.into()),
                    beatmap_id: (index < 2).then_some(item_id),
                    beatmap_set_id: (index < 2).then_some(10),
                    audio_source_id: (index < 2).then_some(20),
                    cover_beatmap_id: None,
                }
            })
            .collect(),
    }
}
fn install(state: &mut Controller, id: i32) {
    state.playlists.view.visible = true;
    state.playlists.view.active_id = Some(id);
    state.install_playlist(playlist(id));
}

#[test]
fn recently_played_uses_each_playlist_difficulty_and_accepts_old_responses() {
    let (mut state, _) = crate::controller::tests::controller();
    let mut incoming = playlist(7);
    incoming.items[0].osu_last_played_at_ms = Some(10);
    incoming.items[0].last_played_at_ms = Some(999);
    incoming.items[1].osu_last_played_at_ms = Some(20);
    state.command(AppCommand::SetTrackSort(TrackSort::RecentlyPlayed));
    state.playlists.view.active_id = Some(7);
    state.install_playlist(incoming.clone());
    assert_eq!(
        state
            .playlists
            .project_tracks(&state.tracks)
            .iter()
            .map(|row| row.item_id)
            .collect::<Vec<_>>(),
        [2, 1, 3]
    );
    // Old servers omit the osu! date; radio history must not become a fallback.
    let mut old = serde_json::to_value(incoming).unwrap();
    for item in old["items"].as_array_mut().unwrap() {
        item.as_object_mut()
            .unwrap()
            .remove("osu_last_played_at_ms");
    }
    let old: Playlist = serde_json::from_value(old).unwrap();
    assert!(
        old.items
            .iter()
            .all(|item| item.osu_last_played_at_ms.is_none())
    );
    state.install_playlist(old);
    assert_eq!(
        state
            .playlists
            .project_tracks(&state.tracks)
            .iter()
            .map(|row| row.item_id)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
}

#[test]
fn separate_difficulties_selection_and_stale_responses_preserve_the_current_view() {
    let (mut state, updates) = crate::controller::tests::controller();
    state.replace_tracks(vec![crate::controller::tests::track(20)], true);
    install(&mut state, 7);
    assert_eq!(state.playlists.view.tracks().len(), 3);
    let projected = state.playlists.project_tracks(&state.tracks);
    assert_ne!(projected[0].subtitle, projected[1].subtitle);
    assert!(projected[2].subtitle.contains("Unavailable"));
    state.playlist_action(PlaylistAction::SelectItem(2));
    assert_eq!(state.playlists.view.selected_item_id, Some(2));
    assert!(
        state.player.assignment.is_none(),
        "selection never starts playback"
    );
    let before = updates.lock().unwrap().len();
    state.playlist_event(PlaylistEvent::Detail {
        epoch: 99,
        id: 7,
        result: Ok(playlist(8)),
    });
    state.playlist_event(PlaylistEvent::Detail {
        epoch: 0,
        id: 8,
        result: Err("old error".into()),
    });
    state.playlists.list_epoch = 2;
    state.playlist_event(PlaylistEvent::List {
        epoch: 1,
        result: Err("old list error".into()),
    });
    assert_eq!(updates.lock().unwrap().len(), before);
    assert_eq!(state.playlists.view.active.as_ref().unwrap().id, 7);
    state.playlist_action(PlaylistAction::Select(None));
    assert!(state.playlists.view.active_id.is_none());
    assert!(
        matches!(updates.lock().unwrap().iter().rev().find(|event| matches!(event, AppUpdate::PlaylistTracksReplaced { .. })), Some(AppUpdate::PlaylistTracksReplaced { tracks, .. }) if tracks.is_empty())
    );
}

#[test]
fn playlist_duration_notifications_work_outside_the_library_search_results() {
    let (mut state, updates) = crate::controller::tests::controller();
    state.replace_tracks(Vec::new(), true);
    install(&mut state, 7);
    let ticket = crate::controller::MediaTicket {
        generation: state.media.generation,
        audio_id: 20,
        serial: 1,
    };
    state.media.jobs.insert(
        1,
        crate::controller::MediaJob {
            ticket,
            cover: None,
            decoding: false,
            artwork_pending: true,
            duration_pending: true,
            tasks: Vec::new(),
        },
    );
    updates.lock().unwrap().clear();
    state.media_completed(ticket, None, Some(42_000), true);
    let projected = state.playlists.project_tracks(&state.tracks);
    assert_eq!(projected[0].duration_label(), "00:42");
    assert_eq!(projected[1].duration_label(), "00:42");
    assert!(projected[0].subtitle.contains("Easy"));
    assert!(projected[1].subtitle.contains("Hard"));
    assert!(updates.lock().unwrap().iter().any(|event| {
        matches!(event, AppUpdate::PlaylistTrackChanged(track) if track.audio_source_id == 20 && track.duration_label() == "00:42")
    }));
}

#[test]
#[allow(clippy::too_many_lines)] // One ordered scenario checks late delivery guards and resulting state.
fn recent_assignment_reorders_shared_audio_rows_and_late_playlist_dates_cannot_regress() {
    let (mut state, updates) = crate::controller::tests::controller();
    state.replace_tracks(vec![crate::controller::tests::track(20)], true);
    state.playlists.view.visible = true;
    state.playlists.view.active_id = Some(7);
    let mut incoming = playlist(7);
    for item in &mut incoming.items {
        item.title = Some(
            if item.audio_source_id.is_some() {
                "Zulu"
            } else {
                "Alpha"
            }
            .into(),
        );
    }
    incoming.items[2].last_played_at_ms = Some(3);
    let mut unavailable = incoming.items[2].clone();
    unavailable.id = 4;
    incoming.items.insert(0, unavailable);
    state.install_playlist(incoming.clone());
    assert_eq!(
        state
            .playlists
            .view
            .active
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        [3, 4, 1, 2]
    );
    state.playlist_action(PlaylistAction::SelectItem(2));
    state
        .tracks
        .set_duration(20, Some(std::time::Duration::from_secs(42)));
    let generation = state.media.generation;
    state.command(AppCommand::SetTrackSort(TrackSort::RecentlyListened));
    assert_eq!(
        state
            .playlists
            .view
            .active
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        [3, 4, 1, 2]
    );
    updates.lock().unwrap().clear();
    state.record_last_played(20, 100);
    let active = state.playlists.view.active.as_ref().unwrap();
    assert_eq!(
        active.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    let projected = state.playlists.project_tracks(&state.tracks);
    assert_eq!(
        projected
            .iter()
            .map(|row| row.last_played_at_ms)
            .collect::<Vec<_>>(),
        [Some(100), Some(100), Some(3), Some(3)]
    );
    assert_eq!(state.track(20).unwrap().last_played_at_ms, Some(100));
    assert_eq!(state.playlists.view.selected_item_id, Some(2));
    assert_eq!(state.media.generation, generation);
    assert!(
        projected
            .iter()
            .take(2)
            .all(|track| track.duration == Some(std::time::Duration::from_secs(42)))
    );
    let events = updates.lock().unwrap();
    let state_position = events
        .iter()
        .position(|event| matches!(event, AppUpdate::Playlists(_)))
        .unwrap();
    let rows_position = events
        .iter()
        .position(|event| matches!(event, AppUpdate::PlaylistTracksReordered(_)))
        .unwrap();
    assert!(state_position < rows_position);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AppUpdate::LibraryTracksReordered(_)))
    );
    drop(events);
    state.install_playlist(incoming);
    assert_eq!(state.playlists.view.selected_item_id, Some(2));
    let projected = state.playlists.project_tracks(&state.tracks);
    assert_eq!(
        projected
            .iter()
            .take(2)
            .map(|track| track.last_played_at_ms)
            .collect::<Vec<_>>(),
        [Some(100), Some(100)]
    );
    assert!(projected[0].subtitle.contains("Easy"));
    assert!(projected[1].subtitle.contains("Hard"));
}

#[cfg(unix)]
#[tokio::test]
async fn playback_uses_item_identity_and_mutations_ignore_a_different_open_playlist() {
    let (_directory, session) = crate::controller::tests::test_session().await;
    let (mut state, _) = crate::controller::tests::controller();
    state.session = Some(session);
    install(&mut state, 7);
    state.player.assignment = Some(PlaybackAssignment {
        current_entry_id: None,
        availability: None,
        waiting_for_check: false,
        volume_percent: None,
        mods: None,
        current_audio_source_id: Some(20),
        current_playlist_item_id: Some(1),
        track: None,
        duration_ms: None,
        mode: PlaybackMode::Paused,
        revision: 1,
        playback_token: 9,
        can_next: true,
        can_previous: true,
        shuffle: false,
        repeat: crate::models::RepeatMode::Off,
    });
    state.playlist_action(PlaylistAction::TogglePlayback);
    let resume = state.player.commands.pop_front().unwrap();
    assert_eq!(
        resume.command,
        PlaybackCommand::Play {
            audio_source_id: None
        }
    );
    assert!(resume.playlist.is_none());
    state.playlist_action(PlaylistAction::SelectItem(2));
    state.playlist_action(PlaylistAction::TogglePlayback);
    assert!(matches!(
        state.player.commands.pop_front().unwrap().playlist,
        Some(PlaylistPlayback::Play(7, Some(2)))
    ));
    state.playlist_action(PlaylistAction::SelectItem(3));
    state.playlist_action(PlaylistAction::TogglePlayback);
    assert!(state.player.commands.is_empty());
    install(&mut state, 8);
    state.playlist_event(PlaylistEvent::Mutation(Ok(Mutation::Items(playlist(7)))));
    assert_eq!(state.playlists.view.active.as_ref().unwrap().id, 8);
    state.playlist_event(PlaylistEvent::Mutation(Ok(Mutation::Deleted(7))));
    assert_eq!(state.playlists.view.active_id, Some(8));
    state.tasks.abort_all();
    state.session.take().unwrap().shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn add_dialog_keeps_concrete_difficulties_and_failed_requests_keep_retryable_state() {
    let (_directory, session) = crate::controller::tests::test_session().await;
    let (mut state, _) = crate::controller::tests::controller();
    state.session = Some(session);
    let mut track = crate::controller::tests::track(20);
    track.difficulties = playlist(7)
        .items
        .iter()
        .take(2)
        .map(|item| TrackDifficulty {
            osu_last_played_at_ms: None,
            beatmap_id: item.beatmap_id.unwrap(),
            beatmap_set_id: 10,
            beatmap_set_online_id: None,
            difficulty_name: item.difficulty_name.clone(),
            set_has_multiple_audio_sources: false,
        })
        .collect();
    state.replace_tracks(vec![track.clone()], true);
    state.command(AppCommand::Playlist(PlaylistAction::OpenAdd));
    assert!(state.playlists.view.open && state.playlists.view.adding);
    assert_eq!(state.playlists.view.candidates.len(), 2);
    state.playlist_action(PlaylistAction::ToggleDifficulty(1));
    assert!(!state.playlists.view.candidates[0].checked);
    state.playlists.view.target_id = Some(7);
    state.playlist_action(PlaylistAction::Add);
    assert!(state.playlists.view.busy);
    state.playlist_action(PlaylistAction::Close);
    assert!(state.playlists.view.open);
    state.playlist_event(PlaylistEvent::Mutation(Err("source hash missing".into())));
    assert!(!state.playlists.view.busy && state.playlists.view.open);
    assert_eq!(state.playlists.view.message, "source hash missing");
    assert!(!state.playlists.view.candidates[0].checked);
    install(&mut state, 7);
    state.replace_tracks(vec![crate::controller::tests::track(999)], true);
    state.playlist_action(PlaylistAction::OpenAdd);
    assert!(state.playlists.view.candidates.is_empty());
    let epoch = state.playlists.candidates_epoch;
    state.playlist_event(PlaylistEvent::Candidates {
        epoch,
        result: Ok(track.clone()),
    });
    assert_eq!(state.playlists.view.candidates.len(), 2);
    state.playlist_action(PlaylistAction::OpenAdd);
    state.playlist_event(PlaylistEvent::Candidates {
        epoch,
        result: Err("stale candidates".into()),
    });
    assert_ne!(state.playlists.view.message, "stale candidates");
    state.playlist_action(PlaylistAction::Close);
    state.playlist_event(PlaylistEvent::Candidates {
        epoch: state.playlists.candidates_epoch,
        result: Ok(track),
    });
    assert!(state.playlists.view.candidates.is_empty());
    state.tasks.abort_all();
    state.session.take().unwrap().shutdown().await.unwrap();
}

#[test]
fn volume_is_shared_across_difficulties_playlists_and_stale_detail_refreshes() {
    let (mut state, _) = crate::controller::tests::controller();
    state.replace_tracks(vec![crate::controller::tests::track(20)], true);
    state.command(AppCommand::SetGlobalVolume(20));
    state.command(AppCommand::SetIndividualVolumeEnabled(true));
    install(&mut state, 7);
    state.command(AppCommand::SetVolume(0.1));
    let projected = state.playlists.project_tracks(&state.tracks);
    assert_eq!(projected[0].volume_percent, Some(10));
    assert_eq!(projected[1].volume_percent, Some(10));
    state.playlist_action(PlaylistAction::SelectItem(2));
    state.command(AppCommand::SetVolume(0.3));
    install(&mut state, 8);
    let projected = state.playlists.project_tracks(&state.tracks);
    assert_eq!(projected[0].volume_percent, Some(30));
    assert_eq!(projected[1].volume_percent, Some(30));
    state.playlist_action(PlaylistAction::SelectItem(3));
    state.command(AppCommand::SetVolume(0.9));
    assert_eq!(
        state.playlists.project_tracks(&state.tracks)[2].volume_percent,
        None
    );
    state.playlist_action(PlaylistAction::Select(None));
    assert_eq!(
        state.library.project_tracks(&state.tracks)[0].volume_percent,
        Some(30)
    );
}

fn summary(id: i32, revision: Option<i64>) -> PlaylistSummary {
    PlaylistSummary {
        id,
        name: "Evening".into(),
        item_count: 3,
        cover_beatmap_id: Some(100),
        custom_cover_revision: revision,
    }
}

#[test]
fn offline_editor_keeps_its_draft_rejects_oversized_covers_and_omits_bytes_from_serialized_state() {
    let (mut state, _) = crate::controller::tests::controller();
    state.playlist_action(PlaylistAction::BeginCreate);
    state.playlist_action(PlaylistAction::SetEditorName(" 曲 ".into()));
    state.playlist_action(PlaylistAction::CompleteCoverPick {
        epoch: state.playlists.view.editor_epoch,
        png: Ok(Some(vec![1, 2, 3])),
    });
    let epoch = state.playlists.view.editor_epoch;
    state.playlist_action(PlaylistAction::CompleteCoverPick {
        epoch,
        png: Ok(Some(vec![0; 2 * 1024 * 1024 + 1])),
    });
    assert_eq!(
        state.playlists.view.editor_cover_png,
        Some(vec![1, 2, 3].into())
    );
    assert_eq!(state.playlists.view.editor_epoch, epoch);
    assert_eq!(
        state.playlists.view.message,
        "Playlist cover exceeds 2 MiB."
    );
    state.playlist_action(PlaylistAction::SaveEditor);
    assert_eq!(
        state.playlists.view.message,
        "Connect to the server to edit playlists."
    );
    assert_eq!(state.playlists.view.editor_name, " 曲 ");
    assert!(state.playlists.view.editor_open && !state.playlists.view.busy);
    let json = serde_json::to_value(&state.playlists.view).unwrap();
    assert_eq!(json["editor_name"], " 曲 ");
    assert!(json.get("editor_cover_png").is_none());
    state.playlists.view.busy = true;
    let before = state.playlists.view.clone();
    for action in [
        PlaylistAction::BeginCreate,
        PlaylistAction::SetEditorName("ignored".into()),
        PlaylistAction::CancelEditor,
        PlaylistAction::ResetEditorCover,
        PlaylistAction::Close,
    ] {
        state.playlist_action(action);
        assert_eq!(state.playlists.view, before);
    }
    state.playlists.view.busy = false;
    state.playlist_action(PlaylistAction::Create("Offline".into()));
    assert_eq!(
        state.playlists.view.message,
        "Connect to the server to edit playlists."
    );
    assert!(state.tasks.is_empty() && state.player.commands.is_empty() && state.playback.is_none());
}

#[test]
fn current_list_errors_keep_detail_but_deleted_active_playlist_clears_only_its_selection() {
    let (mut state, _) = crate::controller::tests::controller();
    state.replace_tracks(vec![crate::controller::tests::track(99)], true);
    install(&mut state, 7);
    state.playlists.view.playlists = vec![summary(7, None)];
    state.playlists.view.target_id = Some(7);
    state.playlists.list_epoch = 5;
    assert!(!state.playlists.select_item(99));
    assert!(state.playlists.select_item(2));
    assert_eq!(state.playlists.view.selected_item_id, Some(2));
    state.playlists.view.visible = false;
    assert!(!state.playlists.select_item(1));
    assert_eq!(state.playlists.view.selected_item_id, Some(2));
    state.playlists.view.visible = true;
    let before = state.playlists.view.active.clone();
    let rows = state.playlists.project_tracks(&state.tracks);
    state.playlist_event(PlaylistEvent::List {
        epoch: 5,
        result: Err("list unavailable".into()),
    });
    assert_eq!(state.playlists.view.active, before);
    assert_eq!(state.playlists.project_tracks(&state.tracks), rows);
    assert_eq!(state.playlists.view.message, "list unavailable");
    let mut next = summary(8, None);
    next.name = "Плейлист".into();
    state.playlist_event(PlaylistEvent::List {
        epoch: 5,
        result: Ok(vec![next]),
    });
    assert_eq!(state.playlists.view.target_id, Some(8));
    assert_eq!(state.playlists.view.active_id, None);
    assert_eq!(state.playlists.view.selected_item_id, None);
    assert!(
        state.playlists.project_tracks(&state.tracks).is_empty()
            && state.playlists.view.active.is_none()
    );
    assert_eq!(state.library.selected_id(), Some(99));
    state.playlist_action(PlaylistAction::Search("ПЛЕЙ".into()));
    assert_eq!(
        state
            .playlists
            .state()
            .filtered_playlists()
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [8]
    );
    state.playlist_action(PlaylistAction::Search("absent".into()));
    assert!(state.playlists.state().filtered_playlists().is_empty());
    state.playlist_event(PlaylistEvent::List {
        epoch: 5,
        result: Ok(Vec::new()),
    });
    assert!(state.playlists.view.playlists.is_empty());
    assert_eq!(state.playlists.view.target_id, None);
    assert_eq!(state.library.selected_id(), Some(99));
}

#[cfg(unix)]
#[tokio::test]
async fn add_validation_and_created_renamed_deleted_results_preserve_library_state() {
    let (_directory, session) = crate::controller::tests::test_session().await;
    let (mut state, _) = crate::controller::tests::controller();
    state.session = Some(session);
    state.replace_tracks(vec![crate::controller::tests::track(99)], true);
    install(&mut state, 7);
    state.playlists.view.playlists = vec![summary(7, None)];
    state.playlists.view.candidates = vec![PlaylistCandidate {
        beatmap_id: 1,
        name: "Hard".into(),
        checked: true,
    }];
    state.playlist_action(PlaylistAction::Add);
    assert_eq!(
        state.playlists.view.message,
        "Choose a playlist and at least one difficulty."
    );
    assert!(state.tasks.is_empty() && !state.playlists.view.busy);
    state.playlists.view.target_id = Some(7);
    state.playlists.view.candidates[0].checked = false;
    state.playlist_action(PlaylistAction::Add);
    assert_eq!(
        state.playlists.view.message,
        "Choose a playlist and at least one difficulty."
    );
    assert!(state.tasks.is_empty() && !state.playlists.view.busy);
    state.playlist_event(PlaylistEvent::Mutation(Ok(Mutation::Created(summary(
        8, None,
    )))));
    assert_eq!(state.playlists.view.target_id, Some(8));
    assert_eq!(
        state
            .playlists
            .view
            .playlists
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [7, 8]
    );
    let mut renamed = summary(7, None);
    renamed.name = "Renamed".into();
    state.playlist_event(PlaylistEvent::Mutation(Ok(Mutation::Renamed(renamed))));
    assert_eq!(
        state.playlists.view.active.as_ref().unwrap().name,
        "Renamed"
    );
    state.playlist_action(PlaylistAction::BeginEdit(7));
    assert!(state.playlists.view.editor_open);
    state.playlist_event(PlaylistEvent::Mutation(Ok(Mutation::Deleted(7))));
    assert!(!state.playlists.view.editor_open);
    assert!(
        state.playlists.view.active.is_none()
            && state.playlists.project_tracks(&state.tracks).is_empty()
    );
    assert_eq!(
        state
            .playlists
            .view
            .playlists
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [8]
    );
    assert_eq!(state.library.selected_id(), Some(99));
    assert!(state.player.commands.is_empty());
    state.tasks.abort_all();
    while state.tasks.join_next().await.is_some() {}
    state.session.take().unwrap().shutdown().await.unwrap();
}

#[test]
fn tabs_keep_independent_search_and_restore_the_playlist_item_without_playing() {
    let (mut state, updates) = crate::controller::tests::controller();
    state.replace_tracks(
        vec![
            crate::controller::tests::track(20),
            crate::controller::tests::track(21),
        ],
        true,
    );
    state.command(AppCommand::SelectTrack(Some(21)));
    state.library.query = "library query".into();
    install(&mut state, 7);
    state.playlist_action(PlaylistAction::SelectItem(2));
    state.playlist_action(PlaylistAction::Search("playlist query".into()));
    state.playlist_action(PlaylistAction::ShowLibrary);
    assert!(!state.playlists.view.showing_detail());
    assert_eq!(state.playlists.view.active_id, Some(7));
    assert_eq!(state.playlists.view.selected_item_id, Some(2));
    assert_eq!(state.selected_volume_id(), Some(21));
    assert_eq!(state.track(20).unwrap().subtitle, "Artist");
    state.command(AppCommand::SetTrackSort(
        crate::view_models::TrackSort::ArtistAsc,
    ));
    assert!(
        matches!(updates.lock().unwrap().iter().rev().find(|event| matches!(event, AppUpdate::LibraryTracksReordered(_))), Some(AppUpdate::LibraryTracksReordered(tracks)) if tracks.len() == 2)
    );
    // A late detail refresh must never replace Songs while its tab is visible.
    updates.lock().unwrap().clear();
    state.install_playlist(playlist(7));
    assert!(
        !updates
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, AppUpdate::LibraryTracksReplaced { .. }))
    );
    state.playlist_action(PlaylistAction::ShowPlaylists);
    assert!(state.playlists.view.showing_detail());
    assert_eq!(state.playlists.view.selected_item_id, Some(2));
    assert_eq!(state.library.query, "library query");
    assert_eq!(state.playlists.view.query, "playlist query");
    assert!(state.player.assignment.is_none() && state.player.commands.is_empty());
    state.playlist_action(PlaylistAction::Select(None));
    assert!(state.playlists.view.visible && state.playlists.view.active_id.is_none());
}

#[test]
fn editor_retains_created_id_after_cover_failure_and_rejects_stale_picker_results() {
    let (mut state, _) = crate::controller::tests::controller();
    state.playlist_action(PlaylistAction::BeginCreate);
    state.playlist_action(PlaylistAction::SetEditorName(" Evening ".into()));
    let epoch = state.playlists.view.editor_epoch;
    state.playlist_action(PlaylistAction::CompleteCoverPick {
        epoch,
        png: Ok(Some(vec![1, 2])),
    });
    let epoch = state.playlists.view.editor_epoch;
    state.playlist_event(PlaylistEvent::EditorSaved {
        epoch,
        saved: Some(summary(7, None)),
        result: Err("Upload failed".into()),
    });
    assert_eq!(state.playlists.view.editor_id, Some(7));
    assert_eq!(state.playlists.view.editor_name, " Evening ");
    assert_eq!(
        state.playlists.view.editor_cover_png,
        Some(vec![1, 2].into())
    );
    assert_eq!(state.playlists.view.playlists.len(), 1);
    assert!(state.playlists.view.editor_open && !state.playlists.view.busy);
    state.playlist_action(PlaylistAction::ResetEditorCover);
    state.playlist_action(PlaylistAction::CompleteCoverPick {
        epoch,
        png: Ok(Some(vec![3])),
    });
    assert!(state.playlists.view.editor_cover_png.is_none());
    let epoch = state.playlists.view.editor_epoch;
    state.playlist_action(PlaylistAction::CompleteCoverPick {
        epoch,
        png: Ok(Some(vec![4])),
    });
    let epoch = state.playlists.view.editor_epoch;
    state.playlist_action(PlaylistAction::CompleteCoverPick {
        epoch,
        png: Ok(None),
    });
    state.playlist_action(PlaylistAction::CompleteCoverPick {
        epoch,
        png: Err("Invalid PNG".into()),
    });
    assert_eq!(state.playlists.view.editor_cover_png, Some(vec![4].into()));
    assert_eq!(state.playlists.view.message, "Invalid PNG");
    state.playlist_action(PlaylistAction::CancelEditor);
    state.playlist_action(PlaylistAction::BeginCreate);
    state.playlist_action(PlaylistAction::CompleteCoverPick {
        epoch,
        png: Ok(Some(vec![5])),
    });
    assert!(state.playlists.view.editor_cover_png.is_none());
    state.playlist_action(PlaylistAction::SaveEditor);
    assert_eq!(
        state.playlists.view.message,
        "Playlist name cannot be empty."
    );
}

#[test]
#[allow(clippy::too_many_lines)] // One ordered scenario checks late delivery guards and resulting state.
fn cover_deliveries_require_current_revision_or_fallback_and_can_retry_after_eviction() {
    let (mut state, updates) = crate::controller::tests::controller();
    state.playlists.view.playlists.push(summary(7, Some(2)));
    let current = PlaylistImage::Custom { id: 7, revision: 2 };
    state.playlist_action(PlaylistAction::RequestCover { id: 7, revision: 2 });
    state.playlist_action(PlaylistAction::RequestCover { id: 7, revision: 2 });
    state
        .playlists
        .request_playlist_image(PlaylistImage::Custom { id: 7, revision: 1 });
    assert_eq!(state.playlists.pending_images.len(), 1);
    assert!(
        updates.lock().unwrap().is_empty(),
        "Image requests never re-emit editor state"
    );
    state.playlist_event(PlaylistEvent::Image {
        request: PlaylistImage::Custom { id: 7, revision: 1 },
        result: Ok(Some(vec![1])),
    });
    assert!(updates.lock().unwrap().is_empty());
    state.playlists.pending_images.clear();
    state.playlists.images.insert(current);
    state.playlist_event(PlaylistEvent::Image {
        request: current,
        result: Ok(Some(vec![2])),
    });
    assert!(matches!(
        updates.lock().unwrap().last(),
        Some(AppUpdate::PlaylistCover {
            id: 7,
            revision: 2,
            ..
        })
    ));
    state.playlists.request_playlist_image(current);
    assert_eq!(
        state.playlists.pending_images.len(),
        1,
        "Evicted artwork may be fetched again"
    );
    updates.lock().unwrap().clear();
    let automatic = PlaylistImage::Automatic {
        id: 7,
        beatmap_id: 100,
    };
    state.playlist_action(PlaylistAction::RequestArtwork {
        id: 7,
        beatmap_id: 100,
    });
    assert!(state.playlists.pending_images.contains(&automatic));
    assert!(updates.lock().unwrap().is_empty());
    state.playlist_event(PlaylistEvent::Image {
        request: automatic,
        result: Ok(Some(vec![4])),
    });
    assert!(
        matches!(
            updates.lock().unwrap().last(),
            Some(AppUpdate::PlaylistArtwork {
                id: 7,
                beatmap_id: 100,
                ..
            })
        ),
        "Automatic artwork is available for preview before resetting a saved custom cover"
    );
    assert_eq!(
        state.playlists.view.playlists[0].custom_cover_revision,
        Some(2)
    );
    updates.lock().unwrap().clear();
    state.playlists.view.playlists[0].custom_cover_revision = None;
    state.playlist_event(PlaylistEvent::Image {
        request: current,
        result: Ok(Some(vec![3])),
    });
    state.playlist_event(PlaylistEvent::Image {
        request: PlaylistImage::Automatic {
            id: 7,
            beatmap_id: 99,
        },
        result: Ok(Some(vec![3])),
    });
    assert!(updates.lock().unwrap().is_empty());
    state.playlist_event(PlaylistEvent::Image {
        request: automatic,
        result: Ok(Some(vec![4])),
    });
    assert!(matches!(
        updates.lock().unwrap().last(),
        Some(AppUpdate::PlaylistArtwork {
            id: 7,
            beatmap_id: 100,
            ..
        })
    ));
    updates.lock().unwrap().clear();
    state.playlists.view.playlists.clear();
    state.playlist_event(PlaylistEvent::Image {
        request: current,
        result: Ok(Some(vec![5])),
    });
    assert!(updates.lock().unwrap().is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn playlist_images_share_four_slots_and_deduplicate_pending_requests() {
    let (_directory, session) = crate::controller::tests::test_session().await;
    let (mut state, _) = crate::controller::tests::controller();
    state.session = Some(session);
    for id in 1..=8 {
        state
            .playlists
            .view
            .playlists
            .push(summary(id, (id % 2 == 0).then_some(1)));
        let request = if id % 2 == 0 {
            PlaylistImage::Custom { id, revision: 1 }
        } else {
            PlaylistImage::Automatic {
                id,
                beatmap_id: 100,
            }
        };
        state.playlists.request_playlist_image(request);
        state.playlists.request_playlist_image(request);
    }
    state.start_playlist_images();
    assert_eq!(state.playlists.images.len(), 4);
    assert_eq!(state.playlists.pending_images.len(), 4);
    assert_eq!(state.tasks.len(), 4);
    state.start_playlist_images();
    assert_eq!(state.tasks.len(), 4);
    state.tasks.abort_all();
    state.session.take().unwrap().shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
#[allow(clippy::too_many_lines)] // Exercise the complete create/upload/retry sequence against HTTP.
async fn a_failed_cover_upload_retries_the_created_playlist_instead_of_creating_a_duplicate() {
    use std::os::unix::fs::PermissionsExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let binary = directory.path().join("server");
    std::fs::write(
        &binary,
        format!("#!/bin/sh\necho 'listening on http://{address}'\nexec sleep 30\n"),
    )
    .unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    let session = crate::Session::start(crate::ServerOptions {
        binary: Some(binary),
        ..Default::default()
    })
    .await
    .unwrap();
    let server = tokio::spawn(async move {
        for (method, path, status, body) in [
            (
                "POST",
                "/api/playlists",
                "200 OK",
                serde_json::to_string(&summary(7, None)).unwrap(),
            ),
            (
                "PUT",
                "/api/playlists/7/cover",
                "500 Internal Server Error",
                r#"{"error":"Upload failed"}"#.into(),
            ),
            (
                "PATCH",
                "/api/playlists/7",
                "200 OK",
                serde_json::to_string(&summary(7, None)).unwrap(),
            ),
            (
                "PUT",
                "/api/playlists/7/cover",
                "200 OK",
                serde_json::to_string(&summary(7, Some(1))).unwrap(),
            ),
        ] {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                headers.push(stream.read_u8().await.unwrap());
            }
            let headers = String::from_utf8(headers).unwrap();
            assert!(headers.starts_with(&format!("{method} {path} HTTP/1.1\r\n")));
            let length = headers
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .and_then(|value| value.parse::<usize>().ok())
                })
                .unwrap_or(0);
            let mut request = vec![0; length];
            stream.read_exact(&mut request).await.unwrap();
            if method == "PUT" {
                assert_eq!(request, vec![1, 2]);
            }
            stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });
    let (mut state, _) = crate::controller::tests::controller();
    state.session = Some(session);
    state.playlist_action(PlaylistAction::BeginCreate);
    state.playlist_action(PlaylistAction::SetEditorName("Evening".into()));
    state.playlist_action(PlaylistAction::CompleteCoverPick {
        epoch: state.playlists.view.editor_epoch,
        png: Ok(Some(vec![1, 2])),
    });
    state.playlist_action(PlaylistAction::SaveEditor);
    let completed =
        tokio::time::timeout(std::time::Duration::from_secs(3), state.tasks.join_next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    state.complete(completed);
    assert_eq!(state.playlists.view.editor_id, Some(7));
    assert!(state.playlists.view.editor_open);
    assert!(state.playlists.view.message.contains("Upload failed"));
    assert_eq!(state.playlists.view.playlists.len(), 1);
    state.playlist_action(PlaylistAction::SaveEditor);
    let completed =
        tokio::time::timeout(std::time::Duration::from_secs(3), state.tasks.join_next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    state.complete(completed);
    assert!(!state.playlists.view.editor_open);
    assert_eq!(state.playlists.view.playlists.len(), 1);
    assert_eq!(
        state.playlists.view.playlists[0].custom_cover_revision,
        Some(1)
    );
    server.await.unwrap();
    state.tasks.abort_all();
    state.session.take().unwrap().shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn saving_before_detail_load_finishes_reloads_it_and_preserves_cover_errors() {
    let (_directory, session) = crate::controller::tests::test_session().await;
    let (mut state, _) = crate::controller::tests::controller();
    state.session = Some(session);
    state.playlists.view.playlists.push(summary(7, None));
    for failure in [false, true] {
        state.playlist_action(PlaylistAction::Select(Some(7)));
        let opening_epoch = state.playlists.detail_epoch;
        state.playlist_action(PlaylistAction::BeginEdit(7));
        state.playlist_action(PlaylistAction::SetEditorName("Updated title".into()));
        state.playlist_action(PlaylistAction::SaveEditor);
        let editor_epoch = state.playlists.view.editor_epoch;
        let saving_epoch = state.playlists.detail_epoch;
        assert_ne!(saving_epoch, opening_epoch);
        state.playlist_event(PlaylistEvent::Detail {
            epoch: opening_epoch,
            id: 7,
            result: Ok(playlist(7)),
        });
        assert!(state.playlists.view.active.is_none());
        let mut renamed = summary(7, None);
        renamed.name = "Updated title".into();
        let before = state.tasks.len();
        state.playlist_event(PlaylistEvent::EditorSaved {
            epoch: editor_epoch,
            saved: Some(renamed.clone()),
            result: if failure {
                Err("Cover upload failed".into())
            } else {
                Ok(renamed)
            },
        });
        assert_ne!(
            state.playlists.detail_epoch, saving_epoch,
            "Saving must start a fresh detail request"
        );
        assert!(state.tasks.len() > before);
        assert_eq!(state.playlists.view.editor_open, failure);
        if failure {
            assert_eq!(state.playlists.view.message, "Cover upload failed");
        }
        let mut fresh = playlist(7);
        fresh.name = "Updated title".into();
        state.playlist_event(PlaylistEvent::Detail {
            epoch: state.playlists.detail_epoch,
            id: 7,
            result: Ok(fresh),
        });
        assert_eq!(
            state.playlists.view.active.as_ref().unwrap().name,
            "Updated title"
        );
        assert_eq!(state.playlists.view.selected_item_id, Some(1));
        if failure {
            assert_eq!(state.playlists.view.message, "Cover upload failed");
        } else {
            assert_ne!(state.playlists.view.message, "Loading playlist…");
        }
    }
    state.tasks.abort_all();
    state.session.take().unwrap().shutdown().await.unwrap();
}

#[test]
fn selected_playlist_media_and_pending_detail_keep_independent_demand_and_durations() {
    let (mut state, updates) = crate::controller::tests::controller();
    state.replace_tracks(
        vec![
            crate::controller::tests::track(1),
            crate::controller::tests::track(20),
        ],
        true,
    );
    state
        .media
        .durations
        .insert(20, Some(std::time::Duration::from_secs(42)));
    let mut loaded = playlist(7);
    for item in &mut loaded.items {
        item.cover_beatmap_id = item.audio_source_id.map(|id| id + 100);
    }
    state.playlists.view.visible = true;
    state.playlists.view.active_id = Some(7);
    state.install_playlist(loaded);
    state.emit_selection();
    assert_eq!(
        state.library.selected,
        Some(1),
        "library selection remains distinct"
    );
    assert_eq!(
        state
            .player
            .selected_track(&state.tracks)
            .unwrap()
            .audio_source_id,
        20
    );
    let projected = state.playlists.project_tracks(&state.tracks);
    assert_eq!(
        projected[0].duration,
        Some(std::time::Duration::from_secs(42))
    );
    assert_eq!(projected[0].duration, projected[1].duration);
    assert_ne!(
        state.playlists.view.active.as_ref().unwrap().items[0].id,
        state.playlists.view.active.as_ref().unwrap().items[1].id
    );
    state.request_media(20, true);
    state.set_visible_media(Vec::new());
    assert_eq!(state.media.queue.front().map(|(id, _)| *id), Some(20));
    let previous = state.player.selected_track(&state.tracks);
    updates.lock().unwrap().clear();
    state.playlist_action(PlaylistAction::Select(Some(8)));
    assert_eq!(
        state.player.selected_track(&state.tracks),
        previous,
        "pending detail retains displayed selection"
    );
    assert!(
        !updates
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, AppUpdate::TrackSelected(None)))
    );
    assert_eq!(
        state.media.queue.front().map(|(id, _)| *id),
        Some(20),
        "retained selected demand restarts after view-generation change"
    );
    let mut empty = playlist(8);
    empty.items.clear();
    state.playlist_event(PlaylistEvent::Detail {
        epoch: state.playlists.detail_epoch,
        id: 8,
        result: Ok(empty),
    });
    assert!(
        state.player.selected_track(&state.tracks).is_none(),
        "resolved empty detail clears selection"
    );
    assert!(
        updates
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, AppUpdate::TrackSelected(None)))
    );
}

#[test]
fn unicode_preferences_reorder_visible_items_keep_selection_and_unavailable_suffix() {
    use crate::TrackNamePreferences;
    let (mut state, updates) = crate::controller::tests::controller();
    let mut detail = playlist(10);
    for item in &mut detail.items {
        item.title = Some(format!("Song {}", 4_i32.saturating_sub(item.id)));
        item.title_unicode = Some(format!("曲 {}", item.id));
    }
    let saved_order: Vec<_> = detail.items.iter().map(|item| item.id).collect();
    state.playlists.view.visible = true;
    state.playlists.view.active_id = Some(10);
    state.install_playlist(detail.clone());
    state.playlists.view.selected_item_id = Some(3);
    state.emit_selection();
    let generation = state.media.generation;
    updates.lock().unwrap().clear();
    state.command(AppCommand::SetTrackNamePreferences(TrackNamePreferences {
        use_unicode_titles: true,
        use_unicode_artists: true,
    }));
    assert_eq!(state.playlists.view.selected_item_id, Some(3));
    assert_eq!(state.media.generation, generation);
    assert_eq!(
        detail.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        saved_order
    );
    assert_eq!(
        state
            .playlists
            .view
            .active
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(
        state.player.selected_track(&state.tracks).unwrap().subtitle,
        "作家 | Missing · Unavailable"
    );
    assert!(
        updates
            .lock()
            .unwrap()
            .iter()
            .all(|update| !matches!(update, AppUpdate::PlaylistTracksReplaced { .. }))
    );
    // A response prepared before the local edit still uses the current display choices.
    state.install_playlist(detail);
    let projected = state.playlists.project_tracks(&state.tracks);
    assert_eq!(projected.first().unwrap().title, "曲 1");
    assert_eq!(projected.first().unwrap().subtitle, "作家 | Easy");
}

#[cfg(unix)]
#[tokio::test]
async fn import_refresh_rejects_old_playlist_results_and_survives_library_and_edit_failures() {
    let (_directory, session) = crate::controller::tests::test_session().await;
    let (mut state, _) = crate::controller::tests::controller();
    state.session = Some(session);
    install(&mut state, 7);
    state.playlists.view.playlists = vec![summary(7, None)];
    for editor in [false, true] {
        state.playlists.view.busy = true;
        state.playlists.view.editor_open = editor;
        let old_list = state.playlists.list_epoch;
        let old_detail = state.playlists.detail_epoch;
        state.refresh_playlist_views();
        assert!(state.playlists.refresh_pending);
        state.complete(Completed::Library {
            request: state.library.request,
            invalidate_artwork: true,
            result: Err("library failed".into()),
        });
        state.playlist_event(PlaylistEvent::List {
            epoch: old_list,
            result: Ok(vec![]),
        });
        state.playlist_event(PlaylistEvent::Detail {
            epoch: old_detail,
            id: 7,
            result: Ok(playlist(99)),
        });
        assert_eq!(state.playlists.view.active.as_ref().unwrap().id, 7);
        assert_eq!(state.playlists.view.playlists.len(), 1);
        let task_count = state.tasks.len();
        state.playlist_event(if editor {
            PlaylistEvent::EditorSaved {
                epoch: state.playlists.view.editor_epoch,
                saved: None,
                result: Err("edit failed".into()),
            }
        } else {
            PlaylistEvent::Mutation(Err("edit failed".into()))
        });
        assert!(!state.playlists.refresh_pending);
        assert_eq!(state.playlists.view.message, "edit failed");
        assert!(!state.playlists.view.busy);
        assert!(state.playlists.view.loading);
        assert!(
            state.tasks.len() >= task_count + 2,
            "list and detail reload even after edit failure"
        );
        let list_epoch = state.playlists.list_epoch;
        let detail_epoch = state.playlists.detail_epoch;
        state.playlist_event(PlaylistEvent::List {
            epoch: list_epoch,
            result: Ok(vec![summary(7, None), summary(8, None)]),
        });
        let mut imported = playlist(7);
        imported.name = "Imported collection".into();
        state.playlist_event(PlaylistEvent::Detail {
            epoch: detail_epoch,
            id: 7,
            result: Ok(imported),
        });
        assert_eq!(
            state.playlists.view.active.as_ref().unwrap().name,
            "Imported collection"
        );
        assert_eq!(state.playlists.view.playlists.len(), 2);
        state.playlists.view.playlists.truncate(1);
    }
    state.tasks.abort_all();
    while state.tasks.join_next().await.is_some() {}
    state.session.take().unwrap().shutdown().await.unwrap();
}
