use super::{audio_mods::wire_mods_profile, playback::committed_response};
use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{StatusCode, header},
};
use radio_protocol::{
    PlaybackAssignment, Playlist, PlaylistItem, PlaylistItemsRequest, PlaylistNameRequest,
    PlaylistPlayRequest, PlaylistSummary,
};
use radio_services::PlaylistError;

fn wire_playlist_summary(value: radio_services::PlaylistSummary) -> PlaylistSummary {
    PlaylistSummary {
        id: value.id,
        name: value.name,
        item_count: value.item_count,
        cover_beatmap_id: value.cover_beatmap_id,
        custom_cover_revision: value.custom_cover_revision,
    }
}

fn wire_playlist_item(item: radio_services::PlaylistItem) -> PlaylistItem {
    PlaylistItem {
        id: item.id,
        osu_last_played_at_ms: item.osu_last_played_at_ms,
        last_played_at_ms: item.last_played_at_ms,
        volume_percent: item.volume_percent,
        mods: item.mods.map(wire_mods_profile),
        playlist_id: item.playlist_id,
        source_kind: item.source_kind,
        beatmap_hash: item.beatmap_hash,
        title: item.title,
        title_unicode: item.title_unicode,
        artist: item.artist,
        artist_unicode: item.artist_unicode,
        difficulty_name: item.difficulty_name,
        beatmap_id: item.beatmap_id,
        beatmap_set_id: item.beatmap_set_id,
        audio_source_id: item.audio_source_id,
        cover_beatmap_id: item.cover_beatmap_id,
    }
}

fn wire_playlist(value: radio_services::Playlist) -> Playlist {
    Playlist {
        id: value.id,
        name: value.name,
        items: value.items.into_iter().map(wire_playlist_item).collect(),
    }
}

fn playlist_error(error: anyhow::Error) -> ApiError {
    if let Some(reason) = error.downcast_ref::<PlaylistError>() {
        return match reason {
            PlaylistError::NotFound(_) | PlaylistError::ItemNotFound(_) => {
                ApiError::not_found(reason.to_string())
            }
            _ => ApiError::bad_request(reason.to_string()),
        };
    }
    error.into()
}

#[cfg_attr(feature = "docs", utoipa::path(get, path = "/api/playlists", tag = "playlists",
    responses((status = OK, body = Vec<PlaylistSummary>))))]
pub(crate) async fn list(
    State(state): State<AppState>,
) -> Result<Json<Vec<PlaylistSummary>>, ApiError> {
    Ok(Json(
        state
            .services()
            .playlists()
            .all()
            .await?
            .into_iter()
            .map(wire_playlist_summary)
            .collect(),
    ))
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/playlists", tag = "playlists", request_body = PlaylistNameRequest,
    responses((status = CREATED, body = PlaylistSummary), (status = BAD_REQUEST))))]
pub(crate) async fn create(
    State(state): State<AppState>,
    Json(body): Json<PlaylistNameRequest>,
) -> Result<(StatusCode, Json<PlaylistSummary>), ApiError> {
    let playlist = state
        .services()
        .playlists()
        .create(&body.name)
        .await
        .map_err(playlist_error)?;
    Ok((StatusCode::CREATED, Json(wire_playlist_summary(playlist))))
}

#[cfg_attr(feature = "docs", utoipa::path(get, path = "/api/playlists/{id}", tag = "playlists", params(("id" = i32, Path)),
    responses((status = OK, body = Playlist), (status = NOT_FOUND))))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<Playlist>, ApiError> {
    let playlist = state
        .services()
        .playlists()
        .get(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Playlist was not found."))?;
    Ok(Json(wire_playlist(playlist)))
}

#[cfg_attr(feature = "docs", utoipa::path(patch, path = "/api/playlists/{id}", tag = "playlists", params(("id" = i32, Path)), request_body = PlaylistNameRequest,
    responses((status = OK, body = PlaylistSummary), (status = NOT_FOUND), (status = BAD_REQUEST))))]
pub(crate) async fn rename(
    State(state): State<AppState>,
    Path(id): Path<i32>,
    Json(body): Json<PlaylistNameRequest>,
) -> Result<Json<PlaylistSummary>, ApiError> {
    Ok(Json(wire_playlist_summary(
        state
            .services()
            .playlists()
            .rename(id, &body.name)
            .await
            .map_err(playlist_error)?,
    )))
}

#[cfg_attr(feature = "docs", utoipa::path(delete, path = "/api/playlists/{id}", tag = "playlists", params(("id" = i32, Path)),
    responses((status = NO_CONTENT), (status = NOT_FOUND))))]
pub(crate) async fn delete(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    state
        .services()
        .playlists()
        .delete(id)
        .await
        .map_err(playlist_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg_attr(feature = "docs", utoipa::path(get, path = "/api/playlists/{id}/cover", tag = "playlists", params(("id" = i32, Path)),
    responses((status = OK, body = [u8], content_type = "image/png"), (status = NOT_FOUND))))]
pub(crate) async fn get_cover(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<([(header::HeaderName, &'static str); 1], Vec<u8>), ApiError> {
    let png = state
        .services()
        .playlists()
        .cover(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Playlist cover was not found."))?;
    Ok(([(header::CONTENT_TYPE, "image/png")], png))
}

#[cfg_attr(feature = "docs", utoipa::path(put, path = "/api/playlists/{id}/cover", tag = "playlists", params(("id" = i32, Path)),
    request_body(content = [u8], content_type = "image/png"),
    responses((status = OK, body = PlaylistSummary), (status = NOT_FOUND), (status = BAD_REQUEST), (status = PAYLOAD_TOO_LARGE))))]
pub(crate) async fn put_cover(
    State(state): State<AppState>,
    Path(id): Path<i32>,
    body: Bytes,
) -> Result<Json<PlaylistSummary>, ApiError> {
    Ok(Json(wire_playlist_summary(
        state
            .services()
            .playlists()
            .set_cover(id, &body)
            .await
            .map_err(playlist_error)?,
    )))
}

#[cfg_attr(feature = "docs", utoipa::path(delete, path = "/api/playlists/{id}/cover", tag = "playlists", params(("id" = i32, Path)),
    responses((status = NO_CONTENT), (status = NOT_FOUND))))]
pub(crate) async fn delete_cover(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    state
        .services()
        .playlists()
        .clear_cover(id)
        .await
        .map_err(playlist_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/playlists/{id}/items", tag = "playlists", params(("id" = i32, Path)), request_body = PlaylistItemsRequest,
    responses((status = OK, body = Playlist), (status = NOT_FOUND), (status = BAD_REQUEST))))]
pub(crate) async fn add_items(
    State(state): State<AppState>,
    Path(id): Path<i32>,
    Json(body): Json<PlaylistItemsRequest>,
) -> Result<Json<Playlist>, ApiError> {
    Ok(Json(wire_playlist(
        state
            .services()
            .playlists()
            .add_items(id, &body.beatmap_ids)
            .await
            .map_err(playlist_error)?,
    )))
}

#[cfg_attr(feature = "docs", utoipa::path(delete, path = "/api/playlists/{id}/items/{item_id}", tag = "playlists", params(("id" = i32, Path), ("item_id" = i32, Path)),
    responses((status = NO_CONTENT), (status = NOT_FOUND))))]
pub(crate) async fn remove_item(
    State(state): State<AppState>,
    Path((id, item_id)): Path<(i32, i32)>,
) -> Result<StatusCode, ApiError> {
    state
        .services()
        .playlists()
        .remove_item(id, item_id)
        .await
        .map_err(playlist_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/playlists/{id}/play", tag = "playlists", params(("id" = i32, Path)), request_body = Option<PlaylistPlayRequest>,
    responses((status = OK, body = PlaybackAssignment), (status = NOT_FOUND), (status = BAD_REQUEST), (status = UNPROCESSABLE_ENTITY), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn play(
    State(state): State<AppState>,
    Path(id): Path<i32>,
    body: Option<Json<PlaylistPlayRequest>>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state
        .services()
        .playlists()
        .play(id, body.and_then(|body| body.start_item_id))
        .await
        .map_err(playlist_error)?;
    committed_response(&state, assignment).await
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/playlists/{id}/queue", tag = "playlists", params(("id" = i32, Path)),
    responses((status = OK, body = PlaybackAssignment), (status = NOT_FOUND, body = crate::error::ApiErrorBody),
    (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn append_queue(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state
        .services()
        .playlists()
        .append_to_queue(id)
        .await
        .map_err(playlist_error)?;
    committed_response(&state, assignment).await
}

#[cfg(all(test, feature = "sqlite"))]
mod tests;
