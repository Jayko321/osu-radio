use super::*;
use crate::test_support::{TestServer, beatmap_set, request, state_with};
use axum::{
    body::Body,
    http::{Request, header},
};
use serde_json::{Value, json};
use tower::ServiceExt;

#[tokio::test]
async fn client_playlist_http_roundtrip_matches_the_server_contract() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.mp3");
    let mut imported = beatmap_set(1, fixture.to_str().unwrap());
    for map in &mut imported.beatmaps {
        let metadata = map.metadata.as_mut().unwrap();
        metadata.title_unicode = Some("曲名".into());
        metadata.artist_unicode = Some("歌手".into());
    }
    let state = state_with(&[imported]).await;
    let maps = state
        .services()
        .beatmap_sets()
        .search_tracks("")
        .await
        .unwrap()[0]
        .difficulties
        .clone();
    let server = TestServer::start(state).await;
    let api = &server.api;
    assert!(api.playlists().await.unwrap().is_empty());
    let created = api.create_playlist(" Test ").await.unwrap();
    assert_eq!(created.name, "Test");
    assert_eq!(created.item_count, 0);
    assert_eq!(api.playlist_cover(created.id).await.unwrap(), None);
    let png = playlist_cover_png();
    let covered = api
        .set_playlist_cover(created.id, png.clone())
        .await
        .unwrap();
    assert_eq!(covered.custom_cover_revision, Some(1));
    assert_eq!(api.playlist_cover(created.id).await.unwrap(), Some(png));
    api.reset_playlist_cover(created.id).await.unwrap();
    assert_eq!(api.playlist_cover(created.id).await.unwrap(), None);
    assert!(api.rename_playlist(created.id, " ").await.is_err());
    assert_eq!(
        api.rename_playlist(created.id, " Renamed ")
            .await
            .unwrap()
            .name,
        "Renamed"
    );
    let ids: Vec<_> = maps.iter().map(|map| map.beatmap_id).collect();
    let added = api.add_playlist_items(created.id, &ids).await.unwrap();
    assert_eq!(added.items.len(), 2);
    assert_eq!(added.items[0].title_unicode.as_deref(), Some("曲名"));
    assert_eq!(added.items[0].artist_unicode.as_deref(), Some("歌手"));
    assert_eq!(
        api.add_playlist_items(created.id, &ids).await.unwrap(),
        added
    );
    api.play_playlist(created.id, Some(added.items[0].id))
        .await
        .unwrap();
    let pending = api.queue().await.unwrap().entries;
    assert_eq!(pending[0].title_unicode.as_deref(), Some("曲名"));
    assert_eq!(pending[0].artist_unicode.as_deref(), Some("歌手"));
    let item = added.items[1].id;
    let assignment = api.play_playlist(created.id, Some(item)).await.unwrap();
    assert_eq!(assignment.current_playlist_item_id, Some(item));
    let track = assignment.track.as_ref().unwrap();
    assert_eq!(track.title_unicode.as_deref(), Some("曲名"));
    assert_eq!(track.artist_unicode.as_deref(), Some("歌手"));
    assert_eq!(
        api.queue()
            .await
            .unwrap()
            .entries
            .into_iter()
            .map(|e| e.playlist_item_id)
            .collect::<Vec<_>>(),
        std::iter::once(&added.items[0])
            .chain(added.items.iter())
            .map(|item| Some(item.id))
            .collect::<Vec<_>>()
    );
    api.remove_playlist_item(created.id, item).await.unwrap();
    assert_eq!(api.playlist(created.id).await.unwrap().items.len(), 1);
    api.delete_playlist(created.id).await.unwrap();
    assert!(api.playlist(created.id).await.is_err());
    assert_eq!(api.playlists().await.unwrap().len(), 0);
    server.shutdown().await;
}

#[cfg(feature = "docs")]
#[tokio::test]
async fn every_playlist_route_and_item_assignment_is_documented() {
    let document =
        crate::test_support::openapi_document(crate::test_support::empty_state().await).await;
    for (path, method) in [
        ("/api/playlists", "get"),
        ("/api/playlists", "post"),
        ("/api/playlists/{id}", "get"),
        ("/api/playlists/{id}", "patch"),
        ("/api/playlists/{id}", "delete"),
        ("/api/playlists/{id}/items", "post"),
        ("/api/playlists/{id}/items/{item_id}", "delete"),
        ("/api/playlists/{id}/play", "post"),
        ("/api/playlists/{id}/cover", "get"),
        ("/api/playlists/{id}/cover", "put"),
        ("/api/playlists/{id}/cover", "delete"),
    ] {
        assert!(
            document["paths"][path][method].is_object(),
            "{method} {path}"
        );
    }
    assert!(document["components"]["schemas"]["PlaybackResponse"]["properties"]["current_playlist_item_id"].is_object());
    for field in ["title_unicode", "artist_unicode"] {
        assert!(
            document["components"]["schemas"]["PlaylistItemResponse"]["properties"][field]
                .is_object()
        );
    }
    for field in ["item_count", "cover_beatmap_id", "custom_cover_revision"] {
        assert!(
            document["components"]["schemas"]["PlaylistSummaryResponse"]["properties"][field]
                .is_object()
        );
    }
}

#[tokio::test]
async fn playlist_cover_routes_validate_store_replace_and_reset_png() {
    let state = crate::test_support::empty_state().await;
    let created = state.services().playlists().create("Cover").await.unwrap();
    let path = format!("/api/playlists/{}/cover", created.id);
    assert_eq!(
        request(&state, "GET", &path, None).await.0,
        StatusCode::NOT_FOUND
    );
    let png = playlist_cover_png();
    for expected_revision in 1..=2 {
        let response = binary_request(&state, "PUT", &path, png.clone()).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let summary: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(summary["item_count"], 0);
        assert_eq!(summary["custom_cover_revision"], expected_revision);
        let response = binary_request(&state, "GET", &path, Vec::new()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(
            axum::body::to_bytes(response.into_body(), 1024 * 1024)
                .await
                .unwrap(),
            png
        );
    }
    assert_eq!(
        binary_request(&state, "PUT", &path, b"broken PNG".to_vec())
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        binary_request(
            &state,
            "PUT",
            &path,
            vec![0; radio_services::MAX_PLAYLIST_COVER_BYTES + 1]
        )
        .await
        .status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(
        request(&state, "DELETE", &path, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&state, "DELETE", &path, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&state, "GET", &path, None).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, summaries) = request(&state, "GET", "/api/playlists", None).await;
    assert_eq!(summaries[0]["custom_cover_revision"], Value::Null);
    assert_eq!(
        binary_request(&state, "PUT", "/api/playlists/2147483647/cover", png)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&state, "DELETE", "/api/playlists/2147483647/cover", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

async fn binary_request(
    state: &AppState,
    method: &str,
    path: &str,
    body: Vec<u8>,
) -> axum::response::Response {
    crate::routes::router(state.clone())
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, "image/png")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap()
}

fn playlist_cover_png() -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(512, 512)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // One HTTP scenario retains the playlist and queue through every operation.
async fn playlist_routes_cover_crud_validation_and_distinct_playback_items() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.mp3");
    let state = state_with(&[beatmap_set(1, fixture.to_str().unwrap())]).await;
    let maps = state
        .services()
        .beatmap_sets()
        .search_tracks("")
        .await
        .unwrap()[0]
        .difficulties
        .clone();
    let (status, _) = request(&state, "POST", "/api/playlists", Some(json!({"name":"  "}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, created) = request(
        &state,
        "POST",
        "/api/playlists",
        Some(json!({"name":"  Test  "})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["name"], "Test");
    let id = created["id"].as_i64().unwrap();
    let path = format!("/api/playlists/{id}");
    let (_, all) = request(&state, "GET", "/api/playlists", None).await;
    assert_eq!(all.as_array().unwrap().len(), 1);
    let (status, _) = request(&state, "PATCH", &path, Some(json!({"name":" Renamed "}))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = request(&state, "POST", &format!("{path}/play"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = request(
        &state,
        "POST",
        &format!("{path}/items"),
        Some(json!({"beatmap_ids":[maps[0].beatmap_id,i32::MAX]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, playlist) = request(&state, "GET", &path, None).await;
    assert_eq!(playlist["items"], json!([]));
    let (status, playlist) = request(
        &state,
        "POST",
        &format!("{path}/items"),
        Some(json!({"beatmap_ids":maps.iter().map(|map|map.beatmap_id).collect::<Vec<_>>()})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let item = playlist["items"][1]["id"].clone();
    let (status, playing) = request(
        &state,
        "POST",
        &format!("{path}/play"),
        Some(json!({"start_item_id":item})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(playing["current_playlist_item_id"], item);
    assert_eq!(playing["duration_ms"], Value::Null);
    assert_eq!(playing["availability"], "checking");
    assert_eq!(playing["waiting_for_check"], true);
    let (status, _) = request(&state, "POST", &format!("{path}/play"), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, next) = request(
        &state,
        "POST",
        "/api/playback/commands",
        Some(json!({"command":"next"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(next["current_playlist_item_id"], item);
    let (status, _) = request(&state, "DELETE", &format!("{path}/items/{item}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, queue) = request(&state, "GET", "/api/queue", None).await;
    let item_ids: Vec<_> = playlist["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].clone())
        .collect();
    assert_eq!(
        queue["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["playlist_item_id"].clone())
            .collect::<Value>(),
        json!([item_ids[0], item_ids[1], item_ids[0], item_ids[1]])
    );
    let (status, _) = request(&state, "DELETE", &path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for (method, body) in [
        ("GET", None),
        ("PATCH", Some(json!({"name":"Lost"}))),
        ("DELETE", None),
    ] {
        assert_eq!(
            request(&state, method, &path, body).await.0,
            StatusCode::NOT_FOUND
        );
    }
}
