use super::*;
use crate::{
    routes::router,
    test_support::{TestServer, empty_state},
};
use axum::{
    body::to_bytes,
    http::{Request, StatusCode},
};
use tower::ServiceExt;

async fn discover_events(state: &AppState, body: serde_json::Value) -> Vec<serde_json::Value> {
    let response = router(state.clone())
        .oneshot(
            Request::post("/api/user-data/osu-folders/discover")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "application/x-ndjson");
    let bytes = to_bytes(response.into_body(), 10_000).await.unwrap();
    std::str::from_utf8(&bytes)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn discovery_stream_has_resolved_candidates_and_explicit_completion() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("osu!.db"), b"").unwrap();
    let state = empty_state().await;
    let events = discover_events(
        &state,
        serde_json::json!({"roots": [directory.path()], "depth": "full"}),
    )
    .await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "candidate");
    assert_eq!(events[0]["kind"], "stable");
    let root = std::fs::canonicalize(directory.path()).unwrap();
    assert_eq!(events[0]["root_path"], root.to_str().unwrap());
    assert_eq!(
        events[0]["marker_path"],
        root.join("osu!.db").to_str().unwrap()
    );
    assert!(events[0]["registered_id"].is_null());
    assert_eq!(events[1]["event"], "complete");
    assert!(
        state
            .services()
            .osu_installations()
            .all()
            .await
            .unwrap()
            .is_empty()
    );
    for depth in ["known", "shallow"] {
        let scoped = discover_events(
            &state,
            serde_json::json!({"roots": [directory.path()], "depth": depth}),
        )
        .await;
        assert_eq!(scoped, events, "{depth}");
    }
    let response = router(state.clone())
        .oneshot(
            Request::post("/api/user-data/osu-folders/discover")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"roots":["relative"],"depth":"known"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        serde_json::json!({"error": "Discovery roots must be absolute paths."})
    );
    for operation in ["metadata", "import"] {
        let response = router(state.clone())
            .oneshot(
                Request::post(format!("/api/user-data/osu-folders/{operation}"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"marker_path":"relative/osu!.db"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn preview_and_import_http_roundtrip_is_read_only_then_atomic_and_idempotent() {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("osu!.db");
    let mut bytes = 20_250_108_i32.to_le_bytes().to_vec();
    bytes.extend(0_i32.to_le_bytes());
    bytes.push(1);
    bytes.extend([0; 8]);
    bytes.push(0);
    bytes.extend(0_i32.to_le_bytes());
    bytes.extend(1_i32.to_le_bytes());
    std::fs::write(&marker, &bytes).unwrap();
    let state = empty_state().await;
    let server = TestServer::start(state).await;
    let api = &server.api;
    let path = marker.to_str().unwrap();
    assert_eq!(
        api.osu_folder_metadata(path).await.unwrap().beatmap_count,
        0
    );
    assert!(api.osu_folders().await.unwrap().is_empty());
    let stored = api.import_osu_folder(path).await.unwrap();
    assert!(stored.last_scanned_at.is_some());
    assert_eq!(stored.kind, "stable");
    std::fs::write(&marker, b"broken source").unwrap();
    assert_eq!(api.import_osu_folder(path).await.unwrap(), stored);
    assert!(api.osu_folder_metadata(path).await.is_err());
    assert_eq!(
        api.osu_folders().await.unwrap().as_slice(),
        std::slice::from_ref(&stored)
    );
    assert!(api.reimport_osu_folder(stored.id).await.is_err());
    assert_eq!(
        api.osu_folders().await.unwrap().as_slice(),
        std::slice::from_ref(&stored)
    );
    std::fs::write(&marker, bytes).unwrap();
    let refreshed = api.reimport_osu_folder(stored.id).await.unwrap();
    assert_eq!(refreshed.id, stored.id);
    assert_eq!(refreshed.marker_path, stored.marker_path);
    assert!(refreshed.last_scanned_at.is_some());
    assert!(matches!(
        api.reimport_osu_folder(-1).await,
        Err(osu_radio_client::ApiError::Status {
            status: StatusCode::NOT_FOUND,
            ..
        })
    ));
    let mut events = Vec::new();
    api.discover_osu_folders(
        &osu_radio_client::DiscoverFolders {
            roots: vec![directory.path().to_path_buf()],
            depth: osu_radio_client::DiscoveryDepth::Known,
        },
        |event| events.push(event),
    )
    .await
    .unwrap();
    assert!(matches!(
        events.first(),
        Some(osu_radio_client::FolderDiscoveryEvent::Candidate {
            registered_id: Some(_),
            ..
        })
    ));
    assert_eq!(
        events.last(),
        Some(&osu_radio_client::FolderDiscoveryEvent::Complete)
    );
    server.shutdown().await;
}

#[cfg(feature = "docs")]
#[tokio::test]
async fn folder_selection_routes_are_in_the_served_openapi_document() {
    let document = crate::test_support::openapi_document(empty_state().await).await;
    for operation in ["discover", "metadata", "import", "{id}/import"] {
        assert!(
            document["paths"][format!("/api/user-data/osu-folders/{operation}")]["post"]
                .is_object()
        );
    }
}
