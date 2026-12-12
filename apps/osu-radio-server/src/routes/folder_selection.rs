use std::path::PathBuf;

use super::user_data::{registration_error, unknown_folder, wire_osu_folder};
use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    body::Body,
    extract::{Path as RoutePath, State},
    http::header,
    response::{IntoResponse, Response},
};
use radio_protocol::{
    DiscoverFolders, DiscoveryDepth, FolderDiscoveryEvent, FolderMarker, FolderMetadata, OsuFolder,
};
use radio_services::DiscoveryOptions;

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/user-data/osu-folders/discover", tag = "user-data",
    request_body = DiscoverFolders, responses((status = OK, body = FolderDiscoveryEvent, content_type = "application/x-ndjson"),
    (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn discover(
    State(state): State<AppState>,
    Json(request): Json<DiscoverFolders>,
) -> Result<Response, ApiError> {
    if request.roots.iter().any(|root| !root.is_absolute()) {
        return Err(ApiError::bad_request(
            "Discovery roots must be absolute paths.",
        ));
    }
    let discovery = state
        .services()
        .osu_installations()
        .discover_folders(DiscoveryOptions {
            roots: request.roots,
            depth: match request.depth {
                DiscoveryDepth::Known => radio_services::DiscoveryDepth::Known,
                DiscoveryDepth::Shallow => radio_services::DiscoveryDepth::Shallow,
                DiscoveryDepth::Full => radio_services::DiscoveryDepth::Full,
            },
            ..DiscoveryOptions::default()
        })
        .await?;
    let stream = futures_util::stream::unfold(Some(discovery), |discovery| async move {
        let mut discovery = discovery?;
        let (event, next) = if let Some(candidate) = discovery.next().await {
            (
                FolderDiscoveryEvent::Candidate {
                    kind: candidate.marker.kind.as_str().into(),
                    root_path: candidate.marker.root_path.to_string_lossy().into_owned(),
                    marker_path: candidate.marker.marker_path.to_string_lossy().into_owned(),
                    registered_id: candidate.registered_id,
                },
                Some(discovery),
            )
        } else {
            (FolderDiscoveryEvent::Complete, None)
        };
        // All fields are strings/integers; serialization cannot fail for this event.
        Some((super::ndjson_line(&event), next))
    });
    Ok((
        [(header::CONTENT_TYPE, "application/x-ndjson")],
        Body::from_stream(stream),
    )
        .into_response())
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/user-data/osu-folders/metadata", tag = "user-data",
    request_body = FolderMarker, responses((status = OK, body = FolderMetadata),
    (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn metadata(
    State(state): State<AppState>,
    Json(request): Json<FolderMarker>,
) -> Result<Json<FolderMetadata>, ApiError> {
    let beatmap_count = state
        .services()
        .osu_installations()
        .folder_metadata(PathBuf::from(request.marker_path))
        .await
        .map_err(registration_error)?;
    Ok(Json(FolderMetadata {
        beatmap_count: u64::try_from(beatmap_count).unwrap_or(u64::MAX),
    }))
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/user-data/osu-folders/import", tag = "user-data",
    request_body = FolderMarker, responses((status = OK, body = OsuFolder),
    (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn import(
    State(state): State<AppState>,
    Json(request): Json<FolderMarker>,
) -> Result<Json<OsuFolder>, ApiError> {
    let folder = state
        .services()
        .osu_installations()
        .import_folder(PathBuf::from(request.marker_path))
        .await
        .map_err(registration_error)?
        .into_installation();
    state.wake_queue_checks();
    Ok(Json(wire_osu_folder(folder)))
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/user-data/osu-folders/{id}/import", tag = "user-data",
    params(("id" = i32, Path, description = "The registered folder's id.")),
    responses((status = OK, body = OsuFolder), (status = NOT_FOUND, body = crate::error::ApiErrorBody),
    (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn reimport(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<i32>,
) -> Result<Json<OsuFolder>, ApiError> {
    let folder = state
        .services()
        .osu_installations()
        .reimport_folder(id)
        .await
        .map_err(registration_error)?
        .ok_or_else(|| unknown_folder(id))?;
    state.wake_queue_checks();
    Ok(Json(wire_osu_folder(folder)))
}

#[cfg(all(test, feature = "sqlite"))]
#[path = "folder_selection_tests.rs"]
mod tests;
