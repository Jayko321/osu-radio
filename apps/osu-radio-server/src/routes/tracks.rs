use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};

#[cfg(feature = "docs")]
const SEARCH_QUERY_DESCRIPTION: &str = "Case-insensitive text search: words, artist/title/creator/author/mapper/diff/source/tag conditions with =, :, != or !:, quoted phrases and quoted exact values ending in !; bpm/star/stars/sr/length accept numeric comparisons; length accepts seconds, m:ss, h:mm:ss, ms/s/m/h. status accepts =, :, !=, !: and ranked/approved/qualified/loved/pending/wip/graveyard/locallymodified/none (comma means OR; negative excludes any matching difficulty); ranked/submitted/created and lastplayed accept =, !=, <, <=, >, >= and : aliases. Dates use UTC year, year-month or year-month-day with -, / or .; equality covers the period. played accepts true/false, yes/no, 1/0 with =, :, !=, !:. lastplayed compares age in s/m/h/d/w (default days), using latest imported osu! play date; unknown dates never match numeric comparisons. Conditions combine with AND; invalid fragments remain literal. A single positive free number also matches online set ID. Blank returns all.";

#[derive(Default, Deserialize)]
pub(crate) struct LibraryQuery {
    #[serde(default)]
    q: String,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "docs", derive(utoipa::ToSchema))]
pub(crate) struct TrackResponse {
    pub audio_source_id: i32,
    pub last_played_at_ms: Option<i64>,
    pub volume_percent: Option<u8>,
    #[cfg_attr(feature = "docs", schema(required = true))]
    pub mods: Option<super::audio_mods::AudioModsProfile>,
    pub title: Option<String>,
    pub title_unicode: Option<String>,
    pub artist: Option<String>,
    pub artist_unicode: Option<String>,
    pub cover_beatmap_id: Option<i32>,
    pub difficulties: Vec<TrackDifficulty>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "docs", derive(utoipa::ToSchema))]
pub(crate) struct TrackDifficulty {
    pub osu_last_played_at_ms: Option<i64>,
    pub beatmap_id: i32,
    pub beatmap_set_id: i32,
    pub beatmap_set_online_id: Option<i32>,
    pub difficulty_name: Option<String>,
    pub set_has_multiple_audio_sources: bool,
}

impl From<radio_services::LibraryTrack> for TrackResponse {
    fn from(track: radio_services::LibraryTrack) -> Self {
        Self {
            audio_source_id: track.audio_source_id,
            last_played_at_ms: track.last_played_at_ms,
            volume_percent: track.volume_percent,
            mods: track.mods.map(Into::into),
            title: track.title,
            title_unicode: track.title_unicode,
            artist: track.artist,
            artist_unicode: track.artist_unicode,
            cover_beatmap_id: track.cover_beatmap_id,
            difficulties: track
                .difficulties
                .into_iter()
                .map(|map| TrackDifficulty {
                    osu_last_played_at_ms: map.osu_last_played_at_ms,
                    beatmap_id: map.beatmap_id,
                    beatmap_set_id: map.beatmap_set_id,
                    beatmap_set_online_id: map.beatmap_set_online_id,
                    difficulty_name: map.difficulty_name,
                    set_has_multiple_audio_sources: map.set_has_multiple_audio_sources,
                })
                .collect(),
        }
    }
}

#[cfg_attr(feature = "docs", utoipa::path(
    get, path = "/api/tracks", tag = "tracks",
    description = "One row per global audio source, in library order, with every related difficulty. Metadata comes from the lowest beatmap ID; cover from the lowest ID with a stored reference.",
    params(("q" = Option<String>, Query, description = SEARCH_QUERY_DESCRIPTION)),
    responses((status = OK, body = Vec<TrackResponse>), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))
))]
pub(crate) async fn list_tracks(
    State(state): State<AppState>,
    Query(query): Query<LibraryQuery>,
) -> Result<Json<Vec<TrackResponse>>, ApiError> {
    Ok(Json(
        state
            .services()
            .beatmap_sets()
            .search_tracks(&query.q)
            .await?
            .into_iter()
            .map(TrackResponse::from)
            .collect(),
    ))
}

#[cfg(all(test, feature = "sqlite"))]
mod tests {
    use super::*;
    use crate::test_support::{TestServer, beatmap_set, state_with};
    use osu_radio_client::Track;

    #[test]
    fn response_fields_preserve_unicode_dates_volume_nulls_and_difficulty_identity() {
        let populated = radio_services::LibraryTrack {
            audio_source_id: 17,
            last_played_at_ms: Some(1_700_000_000_123),
            volume_percent: Some(0),
            mods: None,
            title: Some("Title".into()),
            title_unicode: Some("題".into()),
            artist: Some("Artist".into()),
            artist_unicode: Some("演奏者".into()),
            cover_beatmap_id: Some(71),
            difficulties: vec![
                radio_services::TrackDifficulty {
                    osu_last_played_at_ms: Some(100),
                    beatmap_id: 71,
                    beatmap_set_id: 31,
                    beatmap_set_online_id: Some(3100),
                    difficulty_name: Some("Hard".into()),
                    set_has_multiple_audio_sources: true,
                },
                radio_services::TrackDifficulty {
                    osu_last_played_at_ms: None,
                    beatmap_id: 72,
                    beatmap_set_id: 32,
                    beatmap_set_online_id: None,
                    difficulty_name: None,
                    set_has_multiple_audio_sources: false,
                },
            ],
        };
        let actual = serde_json::to_value(TrackResponse::from(populated)).unwrap();
        assert_eq!(
            actual,
            serde_json::json!({
                "audio_source_id": 17, "last_played_at_ms": 1_700_000_000_123_i64, "volume_percent": 0, "mods": null,
                "title": "Title", "title_unicode": "題", "artist": "Artist", "artist_unicode": "演奏者", "cover_beatmap_id": 71,
                "difficulties": [
                    {"osu_last_played_at_ms": 100, "beatmap_id": 71, "beatmap_set_id": 31, "beatmap_set_online_id": 3100, "difficulty_name": "Hard", "set_has_multiple_audio_sources": true},
                    {"osu_last_played_at_ms": null, "beatmap_id": 72, "beatmap_set_id": 32, "beatmap_set_online_id": null, "difficulty_name": null, "set_has_multiple_audio_sources": false},
                ]
            })
        );
        let wire: osu_radio_client::models::LibraryTrack = serde_json::from_value(actual).unwrap();
        assert_eq!(wire.volume_percent, Some(0));
        assert_eq!(wire.difficulties[0].osu_last_played_at_ms, Some(100));
        assert_eq!(wire.difficulties[1].osu_last_played_at_ms, None);
        let empty = radio_services::LibraryTrack {
            audio_source_id: 18,
            last_played_at_ms: None,
            volume_percent: None,
            mods: None,
            title: None,
            title_unicode: None,
            artist: None,
            artist_unicode: None,
            cover_beatmap_id: None,
            difficulties: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(TrackResponse::from(empty)).unwrap(),
            serde_json::json!({
                "audio_source_id": 18, "last_played_at_ms": null, "volume_percent": null, "mods": null, "title": null, "title_unicode": null,
                "artist": null, "artist_unicode": null, "cover_beatmap_id": null, "difficulties": []
            })
        );
    }

    #[tokio::test]
    async fn http_search_returns_tracks_and_every_difficulty() {
        let mut first = beatmap_set(1, "/shared.mp3");
        let metadata = first.beatmaps[0].metadata.as_mut().unwrap();
        metadata.title = Some(" ".into());
        metadata.title_unicode = Some("曲".into());
        metadata.artist = None;
        metadata.tags = Some("rock a+b%_&?#".into());
        first.beatmaps[0].difficulty_name = None;
        first.beatmaps[1].metadata.as_mut().unwrap().background_file = Some("cover.jpg".into());
        let mut file = first.files[0].clone();
        file.filename = Some("cover.jpg".into());
        file.file.as_mut().unwrap().resolved_path = Some("/missing/cover.jpg".into());
        first.files.push(file);
        let mut separate = beatmap_set(2, "/other.mp3");
        separate.files[0].filename = Some("other.mp3".into());
        for map in &mut separate.beatmaps {
            map.metadata.as_mut().unwrap().audio_file = Some("other.mp3".into());
        }
        first.files.extend(separate.files);
        first.beatmaps.extend(separate.beatmaps);
        let state = state_with(&[first, beatmap_set(3, "/shared.mp3")]).await;
        let server = TestServer::start(state).await;
        for (query, expected_count, first_difficulties) in [
            ("", 2, Some(4)),
            ("rock", 2, Some(4)),
            ("曲", 1, Some(4)),
            ("a+b%_&?# hard", 2, Some(4)),
            ("missing", 0, None),
            (
                r#"title="曲" artist!=no tag:a+b%_&?# bpm>=180 bpm<181"#,
                1,
                Some(4),
            ),
        ] {
            let new = server.api.search_tracks(query).await.unwrap();
            let tracks: Vec<_> = new.into_iter().map(Track::from).collect();
            assert_eq!(tracks.len(), expected_count, "{query}");
            if let Some(expected_difficulties) = first_difficulties {
                assert_eq!(
                    tracks[0].difficulties.len(),
                    expected_difficulties,
                    "{query}"
                );
                assert_eq!(tracks[0].title, "曲", "{query}");
                assert_eq!(tracks[0].artist, "Unknown artist", "{query}");
                assert!(tracks[0].cover_beatmap_id.is_some(), "{query}");
                assert_eq!(
                    tracks[0].subtitle, "Unknown artist | Unknown difficulty, Hard",
                    "{query}"
                );
            }
        }
        server.shutdown().await;
    }

    #[tokio::test]
    async fn cloned_state_reads_replacements_and_installation_deletion() {
        let state = state_with(&[beatmap_set(1, "/osu/old.mp3")]).await;
        let cloned = state.clone();
        let installation = state
            .services()
            .osu_installations()
            .all()
            .await
            .expect("installations should load")
            .remove(0);
        state
            .services()
            .osu_installations()
            .replace_snapshot(installation.id, &[beatmap_set(2, "/osu/new.mp3")])
            .await
            .expect("replacement should store");
        let Json(listed) = list_tracks(State(cloned.clone()), Query(LibraryQuery::default()))
            .await
            .expect("replacement should be listed");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].difficulties[0].beatmap_set_online_id, Some(2));

        state
            .services()
            .osu_installations()
            .delete(installation.id)
            .await
            .expect("installation should delete");
        let Json(listed) = list_tracks(State(cloned), Query(LibraryQuery::default()))
            .await
            .expect("empty library should be listed");
        assert!(listed.is_empty());
    }

    #[tokio::test]
    async fn responds_with_an_empty_list_when_nothing_is_stored() {
        let state = state_with(&[]).await;

        let Json(listed) = list_tracks(State(state), Query(LibraryQuery::default()))
            .await
            .expect("tracks should be listed");

        assert!(listed.is_empty());
    }

    #[tokio::test]
    #[ignore = "requires RADIO_SEARCH_BENCH_DB pointing to a consistent backup"]
    async fn snapshot_serialization_timings() {
        use std::time::Instant;
        let state = AppState::connect(&std::env::var("RADIO_SEARCH_BENCH_DB").unwrap())
            .await
            .unwrap();
        for query in ["rock", "rock hard", "星", "does-not-exist-zzzz", ""] {
            let mut results = Vec::new();
            for sample in 0..6 {
                let start = Instant::now();
                let Json(tracks) = list_tracks(
                    State(state.clone()),
                    Query(LibraryQuery { q: query.into() }),
                )
                .await
                .unwrap();
                let service_and_dto = start.elapsed();
                let start = Instant::now();
                let json = serde_json::to_vec(&tracks).unwrap();
                let serialize_time = start.elapsed();
                let decoded: Vec<osu_radio_client::models::LibraryTrack> =
                    serde_json::from_slice(&json).unwrap();
                assert_eq!(decoded.len(), tracks.len());
                if sample != 0 {
                    results.push((
                        serialize_time.as_secs_f64() * 1000.,
                        service_and_dto.as_secs_f64() * 1000.,
                    ));
                }
            }
            let mut serialize: Vec<_> = results.iter().map(|r| r.0).collect();
            let mut service: Vec<_> = results.iter().map(|r| r.1).collect();
            serialize.sort_by(f64::total_cmp);
            service.sort_by(f64::total_cmp);
            eprintln!(
                "q={query:?} serialize_ms={:.3} tracks_service_dto_ms={:.3}",
                serialize[2], service[2]
            );
        }
    }
}
