use super::*;
use crate::controller::{AppCommand, MediaJob, MediaTicket};
use crate::models::LibraryTrack;
use crate::view_models::{PlaylistAction, TrackNamePreferences};
use std::time::Duration;

fn track(id: i32, title: &str, artist: &str, date: Option<i64>) -> Track {
    let mut track = crate::controller::tests::track(id);
    track.title = title.into();
    track.title_original = Some(title.into());
    track.artist = artist.into();
    track.artist_original = Some(artist.into());
    track.last_played_at_ms = date;
    track.difficulties = vec![crate::models::TrackDifficulty {
        osu_last_played_at_ms: date,
        beatmap_id: id,
        beatmap_set_id: 1,
        beatmap_set_online_id: None,
        difficulty_name: None,
        set_has_multiple_audio_sources: false,
    }];
    track
}

fn ids(tracks: &[Track]) -> Vec<i32> {
    tracks.iter().map(|track| track.audio_source_id).collect()
}

#[test]
fn every_sort_uses_unicode_case_secondary_text_dates_and_stable_ids() {
    let source = vec![
        track(1, "Б", "Я", Some(20)),
        track(2, "а", "Б", Some(20)),
        track(3, "б", "а", Some(10)),
        track(4, "А", "б", Some(20)),
        track(5, "", "", None),
    ];
    for (sort, expected) in [
        (TrackSort::TitleAsc, vec![5, 2, 4, 3, 1]),
        (TrackSort::ArtistAsc, vec![5, 3, 2, 4, 1]),
        (TrackSort::RecentlyPlayed, vec![2, 4, 1, 3, 5]),
        (TrackSort::RecentlyListened, vec![2, 4, 1, 3, 5]),
    ] {
        let mut tracks = source.clone();
        sort.sort_tracks(&mut tracks);
        assert_eq!(ids(&tracks), expected);
        sort.sort_tracks(&mut []);
    }
    let row: crate::models::LibraryTrack = serde_json::from_value(serde_json::json!({
        "audio_source_id": 9, "title":" ", "title_unicode":"曲", "artist":"", "artist_unicode":"А", "cover_beatmap_id":null, "difficulties":[{"beatmap_id": 9, "beatmap_set_id": 1, "difficulty_name": null, "set_has_multiple_audio_sources": false}]
    })).unwrap();
    assert_eq!(
        row.difficulties.first().unwrap().osu_last_played_at_ms,
        None
    );
    let row = Track::from(row);
    assert_eq!(
        (&*row.title, &*row.artist, row.last_played_at_ms),
        ("曲", "А", None)
    );
}

#[test]
fn osu_dates_use_latest_difficulty_and_sort_unplayed_after_played_independently_of_radio_history() {
    let mut first = track(1, "A", "A", Some(10));
    let mut second = track(2, "B", "B", Some(20));
    first.last_played_at_ms = Some(999);
    second.last_played_at_ms = None;
    let mut latest = first.difficulties.first().unwrap().clone();
    latest.beatmap_id = 3;
    latest.osu_last_played_at_ms = Some(30);
    first.difficulties.push(latest);
    let mut unplayed = track(3, "Unplayed", "A", None);
    unplayed.last_played_at_ms = Some(1_000);
    let mut no_difficulties = track(4, "Empty", "A", None);
    no_difficulties.difficulties.clear();
    let mut tracks = vec![unplayed, second, no_difficulties, first];
    TrackSort::RecentlyPlayed.sort_tracks(&mut tracks);
    assert_eq!(ids(&tracks), [1, 2, 4, 3]);
    TrackSort::RecentlyListened.sort_tracks(&mut tracks);
    assert_eq!(ids(&tracks), [3, 1, 2, 4]);
}

#[test]
fn reordering_preserves_selection_durations_artwork_jobs_and_media_generation() {
    let (mut state, updates) = crate::controller::tests::controller();
    let mut first = track(1, "Zulu", "a", None);
    first.duration = Some(std::time::Duration::from_secs(42));
    state.replace_tracks(vec![first, track(2, "Alpha", "z", Some(20))], true);
    state.command(AppCommand::SelectTrack(Some(1)));
    let ticket = MediaTicket {
        generation: state.media.generation,
        audio_id: 1,
        serial: 7,
    };
    state.media.jobs.insert(
        7,
        MediaJob {
            ticket,
            cover: Some(101),
            decoding: true,
            artwork_pending: true,
            duration_pending: true,
            tasks: Vec::new(),
        },
    );
    state.media.queue.push_back((2, true));
    state.media.durations.insert(1, None);
    state.media.unavailable.insert(102);
    let generation = state.media.generation;
    updates.lock().unwrap().clear();
    for sort in [
        TrackSort::ArtistAsc,
        TrackSort::RecentlyPlayed,
        TrackSort::RecentlyListened,
        TrackSort::TitleAsc,
    ] {
        state.command(AppCommand::SetTrackSort(sort));
        assert_eq!(state.library.selected, Some(1));
        assert_eq!(
            state.track(1).unwrap().duration,
            Some(std::time::Duration::from_secs(42))
        );
        assert_eq!(state.media.generation, generation);
        assert_eq!(state.media.jobs.get(&7).unwrap().ticket, ticket);
        assert_eq!(state.media.queue.front(), Some(&(2, true)));
        assert!(state.media.durations.contains_key(&1) && state.media.unavailable.contains(&102));
        assert_eq!(state.library.indices.len(), 2);
    }
    assert!(
        updates
            .lock()
            .unwrap()
            .iter()
            .all(|update| !matches!(update, AppUpdate::LibraryTracksReplaced { .. }))
    );
    assert!(
        updates
            .lock()
            .unwrap()
            .iter()
            .any(|update| matches!(update, AppUpdate::LibraryTracksReordered(_)))
    );
    let count = updates.lock().unwrap().len();
    state.command(AppCommand::SetTrackSort(TrackSort::TitleAsc));
    assert_eq!(updates.lock().unwrap().len(), count);
}

#[test]
fn incoming_search_results_keep_sort_and_newer_known_dates() {
    let (mut state, _) = crate::controller::tests::controller();
    state.command(AppCommand::SetTrackSort(TrackSort::RecentlyPlayed));
    state.replace_tracks(
        vec![track(1, "A", "A", Some(30)), track(2, "B", "B", Some(40))],
        true,
    );
    state.library.request = 2;
    state.complete(crate::controller::Completed::Library {
        request: 1,
        invalidate_artwork: true,
        result: Ok(vec![track(3, "Z", "Z", Some(100))]),
    });
    assert_eq!(state.library.track_ids, [2, 1]);
    state.library.query = "search".into();
    state.complete(crate::controller::Completed::Library {
        request: 2,
        invalidate_artwork: true,
        result: Ok(vec![track(2, "B", "B", None), track(1, "A", "A", Some(1))]),
    });
    assert_eq!(state.library.track_ids, [1, 2]);
    assert_eq!(state.track(2).unwrap().last_played_at_ms, Some(40));
    state.replace_tracks(Vec::new(), true);
    state.replace_tracks(
        vec![track(1, "A", "A", None), track(2, "B", "B", None)],
        true,
    );
    assert_eq!(state.library.track_ids, [1, 2]);
    state.command(AppCommand::Playlist(PlaylistAction::Select(None)));
    assert_eq!(state.settings.sort, TrackSort::RecentlyPlayed);
}

fn unicode_track(id: i32, ordinary: &str, unicode: &str) -> Track {
    Track::from(LibraryTrack {
        audio_source_id: id,
        last_played_at_ms: None,
        volume_percent: None,
        mods: None,
        title: Some(ordinary.into()),
        title_unicode: Some(unicode.into()),
        artist: Some("Artist".into()),
        artist_unicode: Some("演奏者".into()),
        cover_beatmap_id: Some(id.saturating_add(100)),
        difficulties: Vec::new(),
    })
}

#[test]
fn four_combinations_and_blank_fallbacks_preserve_suffix_and_media() {
    let mut row = unicode_track(1, "Song", "曲");
    row.subtitle_suffix = " | Hard · Unavailable".into();
    row.duration = Some(Duration::from_secs(42));
    for use_unicode_titles in [false, true] {
        for use_unicode_artists in [false, true] {
            row.apply_name_preferences(TrackNamePreferences {
                use_unicode_titles,
                use_unicode_artists,
            });
            assert_eq!(row.title, if use_unicode_titles { "曲" } else { "Song" });
            assert_eq!(
                row.artist,
                if use_unicode_artists {
                    "演奏者"
                } else {
                    "Artist"
                }
            );
            assert_eq!(row.subtitle, format!("{} | Hard · Unavailable", row.artist));
            assert_eq!(row.duration, Some(Duration::from_secs(42)));
            assert_eq!(row.cover_beatmap_id, Some(101));
        }
    }
    row.title_original = Some(" \t".into());
    row.artist_unicode = Some("\n".into());
    for enabled in [false, true] {
        row.apply_name_preferences(TrackNamePreferences {
            use_unicode_titles: enabled,
            use_unicode_artists: enabled,
        });
        assert_eq!((&*row.title, &*row.artist), ("曲", "Artist"));
    }
    row.title_unicode = None;
    row.artist_original = None;
    row.apply_name_preferences(TrackNamePreferences::default());
    assert_eq!(
        (&*row.title, &*row.artist),
        ("Unknown title", "Unknown artist")
    );
}

#[test]
fn rapid_changes_reorder_library_keep_queue_order_and_use_current_values_for_late_rows() {
    let (mut state, updates) = crate::controller::tests::controller();
    let mut selected = unicode_track(1, "Zulu", "Alpha");
    selected.duration = Some(Duration::from_secs(42));
    state.replace_tracks(
        vec![selected.clone(), unicode_track(2, "Alpha", "Zulu")],
        false,
    );
    state.command(AppCommand::SelectTrack(Some(1)));
    crate::controller::tests::set_current_track(&mut state, selected);
    let first_q =
        crate::controller::tests::queue_item(&mut state, unicode_track(2, "Alpha", "Zulu"), 1);
    let second_q =
        crate::controller::tests::queue_item(&mut state, unicode_track(1, "Zulu", "Alpha"), 2);
    state.upcoming.entries = vec![first_q, second_q];
    let generation = state.media.generation;
    for preferences in [
        TrackNamePreferences {
            use_unicode_titles: true,
            use_unicode_artists: false,
        },
        TrackNamePreferences {
            use_unicode_titles: true,
            use_unicode_artists: true,
        },
        TrackNamePreferences {
            use_unicode_titles: false,
            use_unicode_artists: true,
        },
        TrackNamePreferences {
            use_unicode_titles: true,
            use_unicode_artists: true,
        },
    ] {
        state.command(AppCommand::SetTrackNamePreferences(preferences));
        assert_eq!(state.library.selected, Some(1));
        assert_eq!(state.media.generation, generation);
        assert_eq!(
            state.player.current_track(&state.tracks).unwrap().duration,
            Some(Duration::from_secs(42))
        );
        assert_eq!(
            state
                .upcoming
                .project_view(&state.tracks)
                .entries
                .iter()
                .map(|row| row.audio_source_id)
                .collect::<Vec<_>>(),
            [Some(2), Some(1)]
        );
    }
    assert_eq!(state.library.track_ids.first().copied(), Some(1));
    assert_eq!(
        state.player.selected_track(&state.tracks).unwrap().title,
        "Alpha"
    );
    updates.lock().unwrap().clear();
    state.replace_tracks(
        vec![
            unicode_track(1, "Zulu", "Alpha"),
            unicode_track(2, "Alpha", "Zulu"),
        ],
        false,
    );
    let first_library = state.library.project_tracks(&state.tracks);
    assert_eq!(first_library.first().unwrap().title, "Alpha");
    assert_eq!(first_library.first().unwrap().artist, "演奏者");
}

#[test]
fn loading_playlist_publishes_retained_caption_and_old_wire_fields_default_to_none() {
    let (mut state, updates) = crate::controller::tests::controller();
    state.replace_tracks(vec![unicode_track(1, "Song", "曲")], false);
    state.playlists.view.visible = true;
    state.playlists.view.active_id = Some(10);
    state.playlists.view.loading = true;
    updates.lock().unwrap().clear();
    state.command(AppCommand::SetTrackNamePreferences(TrackNamePreferences {
        use_unicode_titles: true,
        use_unicode_artists: true,
    }));
    assert!(state.playlists.view.active.is_none());
    assert_eq!(state.library.selected, Some(1));
    assert!(updates.lock().unwrap().iter().any(|update| matches!(update,
        AppUpdate::TrackSelected(Some(row)) if row.title == "曲" && row.artist == "演奏者")));
    let item: crate::models::PlaylistItem = serde_json::from_value(serde_json::json!({
        "id": 1, "playlist_id": 10, "source_kind": "stable", "beatmap_hash": "hash",
        "title": "Song", "artist": "Artist", "difficulty_name": " ",
        "beatmap_id": null, "beatmap_set_id": null, "audio_source_id": null, "cover_beatmap_id": null
    }))
    .unwrap();
    assert_eq!(
        (item.title_unicode.as_ref(), item.artist_unicode.as_ref()),
        (None, None)
    );
    assert_eq!(
        crate::Track::from_playlist_item(&item).subtitle,
        "Artist | Unknown difficulty · Unavailable"
    );
}
