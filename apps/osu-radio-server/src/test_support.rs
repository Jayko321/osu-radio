use std::{fs, net::SocketAddr, path::PathBuf, time::Duration};

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use radio_core::import_types::{
    BeatmapMetadata, ImportedBeatmap, ImportedBeatmapSet, RealmFile, RealmNamedFileUsage,
};
use radio_core::{OsuKind, OsuMarker};
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;

use crate::state::AppState;

pub(crate) fn beatmap(difficulty_name: &str, audio_file: &str) -> ImportedBeatmap {
    ImportedBeatmap {
        stars: None,
        status: None,
        osu_last_played_at_ms: None,
        md5_hash: None,
        difficulty_name: Some(difficulty_name.to_owned()),
        bpm: Some(180.0),
        hash: Some(format!("hash-{difficulty_name}")),
        metadata: Some(BeatmapMetadata {
            title: Some("Song".to_owned()),
            title_unicode: None,
            artist: Some("Artist".to_owned()),
            artist_unicode: None,
            author: None,
            source: None,
            tags: None,
            user_tags: Vec::new(),
            preview_time: Some(4200),
            audio_file: Some(audio_file.to_owned()),
            background_file: None,
        }),
    }
}

pub(crate) fn beatmap_set(online_id: i32, audio_path: &str) -> ImportedBeatmapSet {
    ImportedBeatmapSet {
        ranked_at_ms: None,
        submitted_at_ms: None,
        source: OsuKind::Lazer,
        online_id: Some(online_id),
        hash: Some(format!("set-hash-{online_id}")),
        files: vec![RealmNamedFileUsage {
            filename: Some("audio.mp3".to_owned()),
            file: Some(RealmFile {
                hash: Some(format!("hash-{online_id}")),
                resolved_path: Some(PathBuf::from(audio_path)),
            }),
        }],
        beatmaps: vec![beatmap("Easy", "audio.mp3"), beatmap("Hard", "audio.mp3")],
    }
}

pub(crate) async fn state_with(beatmap_sets: &[ImportedBeatmapSet]) -> AppState {
    let state = empty_state().await;
    let installation = state
        .services()
        .osu_installations()
        .register(
            &OsuMarker {
                kind: OsuKind::Lazer,
                root_path: PathBuf::from("/test/osu"),
                marker_path: PathBuf::from("/test/osu/client.realm"),
            },
            None,
        )
        .await
        .expect("test installation should register")
        .into_installation();
    state
        .services()
        .osu_installations()
        .replace_snapshot(installation.id, beatmap_sets)
        .await
        .expect("beatmap sets should store");

    state
}

pub(crate) async fn empty_state() -> AppState {
    AppState::connect(":memory:")
        .await
        .expect("in-memory SQLite database should connect")
}

/// A directory that discovery recognizes as a lazer installation.
pub(crate) fn lazer_folder() -> TempDir {
    let folder = TempDir::new().expect("temp dir");
    fs::write(folder.path().join("client.realm"), b"").expect("write client.realm");

    folder
}

pub(crate) async fn audio_ids(state: &AppState) -> Vec<i32> {
    state
        .services()
        .beatmap_sets()
        .search_tracks("")
        .await
        .unwrap()
        .into_iter()
        .map(|track| track.audio_source_id)
        .collect()
}

pub(crate) async fn request(
    state: &AppState,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let body = body.map_or_else(Body::empty, |value| {
        Body::from(serde_json::to_vec(&value).unwrap())
    });
    let response = crate::routes::router(state.clone())
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub(crate) async fn json_request(
    state: &AppState,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    request(state, method, path, Some(body)).await
}

pub(crate) async fn next_ndjson_frame(body: &mut Body) -> Value {
    let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let bytes = frame.into_data().unwrap();
    assert!(bytes.ends_with(b"\n"));
    serde_json::from_slice(&bytes).unwrap()
}

#[cfg(feature = "docs")]
pub(crate) async fn openapi_document(state: AppState) -> Value {
    let response = crate::routes::router(state)
        .oneshot(
            Request::get(crate::docs::SCALAR_PATH)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let html = std::str::from_utf8(&bytes).unwrap();
    let spec = html
        .split_once("type=\"application/json\">")
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    serde_json::from_str(spec).unwrap()
}

pub(crate) struct TestServer {
    pub(crate) address: SocketAddr,
    pub(crate) api: osu_radio_client::ApiClient,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl TestServer {
    pub(crate) async fn start(state: AppState) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let api = osu_radio_client::ApiClient::new(format!("http://{address}")).unwrap();
        let task = tokio::spawn(async move {
            axum::serve(listener, crate::routes::router(state))
                .await
                .unwrap();
        });
        Self {
            address,
            api,
            task: Some(task),
        }
    }

    pub(crate) async fn shutdown(mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = task.await;
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
