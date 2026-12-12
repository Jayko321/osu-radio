use std::time::Duration;

use axum::{
    Json,
    body::Body,
    extract::{Path, State},
    http::header,
    response::{IntoResponse, Response},
};
use radio_protocol::{
    PlaybackAssignment, PlaybackCommand, PlaybackMode, QueueAppendRequest, QueueAvailability,
    QueueEntry, QueueEntryId, QueueItemRef, QueueMoveRequest, QueuePlacement, QueueState,
    RepeatMode,
};
use radio_services::{QueueError, QueueSnapshot, probe_source_duration};

use super::{audio_mods::wire_mods_profile, tracks::wire_track};
use crate::{error::ApiError, state::AppState};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

const fn wire_playback_mode(mode: radio_services::PlaybackMode) -> PlaybackMode {
    match mode {
        radio_services::PlaybackMode::Stopped => PlaybackMode::Stopped,
        radio_services::PlaybackMode::Paused => PlaybackMode::Paused,
        radio_services::PlaybackMode::Playing => PlaybackMode::Playing,
    }
}

const fn wire_repeat_mode(mode: radio_services::RepeatMode) -> RepeatMode {
    match mode {
        radio_services::RepeatMode::Off => RepeatMode::Off,
        radio_services::RepeatMode::All => RepeatMode::All,
        radio_services::RepeatMode::One => RepeatMode::One,
    }
}

const fn service_repeat_mode(mode: RepeatMode) -> radio_services::RepeatMode {
    match mode {
        RepeatMode::Off => radio_services::RepeatMode::Off,
        RepeatMode::All => radio_services::RepeatMode::All,
        RepeatMode::One => radio_services::RepeatMode::One,
    }
}

const fn wire_availability(value: radio_services::QueueAvailability) -> QueueAvailability {
    match value {
        radio_services::QueueAvailability::Checking => QueueAvailability::Checking,
        radio_services::QueueAvailability::Available => QueueAvailability::Available,
        radio_services::QueueAvailability::Unavailable => QueueAvailability::Unavailable,
    }
}

fn service_entry_id(id: QueueEntryId) -> Result<radio_services::QueueEntryId, ApiError> {
    radio_services::QueueEntryId::new(id.get()).map_err(ApiError::from)
}

fn wire_entry_id(id: radio_services::QueueEntryId) -> Result<QueueEntryId, ApiError> {
    QueueEntryId::new(id.get()).map_err(|message| ApiError::from(anyhow::anyhow!(message)))
}

fn wire_queue_entry(snapshot: radio_services::QueueSnapshotEntry) -> Result<QueueEntry, ApiError> {
    let entry = snapshot.entry;
    Ok(QueueEntry {
        id: wire_entry_id(entry.id)?,
        position: entry.position,
        audio_source_id: entry.audio_source_id,
        playlist_item_id: entry.playlist_item_id,
        title: entry.title,
        title_unicode: entry.title_unicode,
        artist: entry.artist,
        artist_unicode: entry.artist_unicode,
        difficulty_name: entry.difficulty_name,
        beatmap_id: entry.beatmap_id,
        beatmap_set_id: entry.beatmap_set_id,
        cover_beatmap_id: entry.cover_beatmap_id,
        availability: wire_availability(entry.availability),
        last_played_at_ms: snapshot.last_played_at_ms,
        volume_percent: snapshot.volume_percent,
        mods: snapshot.mods.map(wire_mods_profile),
    })
}

fn wire_queue_state(queue: QueueSnapshot) -> Result<QueueState, ApiError> {
    Ok(QueueState {
        entries: queue
            .entries
            .into_iter()
            .map(wire_queue_entry)
            .collect::<Result<Vec<_>, _>>()?,
        current_entry_id: queue.current_entry_id.map(wire_entry_id).transpose()?,
        history_len: queue.history_len,
        mode: wire_playback_mode(queue.mode),
        waiting_for_check: queue.waiting_for_check,
        shuffle: queue.shuffle,
        repeat: wire_repeat_mode(queue.repeat),
        revision: queue.revision,
        playback_token: queue.playback_token,
    })
}

const fn service_queue_item(item: QueueItemRef) -> radio_services::QueueItemRef {
    match item {
        QueueItemRef::Audio { audio_source_id } => {
            radio_services::QueueItemRef::Audio(audio_source_id)
        }
        QueueItemRef::PlaylistItem {
            playlist_id,
            item_id,
        } => radio_services::QueueItemRef::PlaylistItem {
            playlist_id,
            item_id,
        },
    }
}

const fn service_queue_placement(placement: QueuePlacement) -> radio_services::QueuePlacement {
    match placement {
        QueuePlacement::End => radio_services::QueuePlacement::End,
        QueuePlacement::Next => radio_services::QueuePlacement::Next,
    }
}

const fn service_command(command: &PlaybackCommand) -> radio_services::PlaybackCommand {
    match *command {
        PlaybackCommand::Play { audio_source_id } => {
            radio_services::PlaybackCommand::Play { audio_source_id }
        }
        PlaybackCommand::Pause => radio_services::PlaybackCommand::Pause,
        PlaybackCommand::PauseIfCurrent { playback_token } => {
            radio_services::PlaybackCommand::PauseIfCurrent { playback_token }
        }
        PlaybackCommand::Stop => radio_services::PlaybackCommand::Stop,
        PlaybackCommand::Next => radio_services::PlaybackCommand::Next,
        PlaybackCommand::Previous => radio_services::PlaybackCommand::Previous,
        PlaybackCommand::Started { playback_token } => {
            radio_services::PlaybackCommand::Started { playback_token }
        }
        PlaybackCommand::Finished { playback_token } => {
            radio_services::PlaybackCommand::Finished { playback_token }
        }
        PlaybackCommand::Failed { playback_token } => {
            radio_services::PlaybackCommand::Failed { playback_token }
        }
        PlaybackCommand::SetShuffle { enabled } => {
            radio_services::PlaybackCommand::SetShuffle { enabled }
        }
        PlaybackCommand::SetRepeat { mode } => {
            radio_services::PlaybackCommand::SetRepeat(service_repeat_mode(mode))
        }
    }
}

async fn wire_assignment(
    state: &AppState,
    assignment: radio_services::PlaybackAssignment,
) -> Result<PlaybackAssignment, ApiError> {
    let duration_ms = if assignment.availability
        == Some(radio_services::QueueAvailability::Available)
        && !assignment.waiting_for_check
        && let Some(id) = assignment.current_audio_source_id
    {
        if let Some(source) = state.services().audio_sources().get(id).await? {
            probe_source_duration(source.s_type).await?
        } else {
            None
        }
    } else {
        None
    };
    Ok(PlaybackAssignment {
        current_entry_id: assignment.current_entry_id.map(wire_entry_id).transpose()?,
        availability: assignment.availability.map(wire_availability),
        waiting_for_check: assignment.waiting_for_check,
        volume_percent: assignment.volume_percent,
        mods: assignment.mods.map(wire_mods_profile),
        current_audio_source_id: assignment.current_audio_source_id,
        current_playlist_item_id: assignment.current_playlist_item_id,
        track: assignment.track.map(wire_track),
        duration_ms,
        mode: wire_playback_mode(assignment.mode),
        shuffle: assignment.shuffle,
        repeat: wire_repeat_mode(assignment.repeat),
        revision: assignment.revision,
        playback_token: assignment.playback_token,
        can_next: assignment.can_next,
        can_previous: assignment.can_previous,
    })
}

fn queue_error(error: anyhow::Error) -> ApiError {
    if let Some(reason) = error.downcast_ref::<QueueError>() {
        return match reason {
            QueueError::UnavailableEntry(_) => ApiError::bad_request(reason.to_string()),
            _ => ApiError::not_found(reason.to_string()),
        };
    }
    error.into()
}

pub(super) async fn committed_response(
    state: &AppState,
    assignment: radio_services::PlaybackAssignment,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    // Notify immediately after commit, before duration probing can fail or be cancelled.
    state.publish_playback(assignment.revision);
    state.wake_queue_checks();
    Ok(Json(wire_assignment(state, assignment).await?))
}

#[cfg_attr(feature = "docs", utoipa::path(get, path = "/api/queue", tag = "playback",
    responses((status = OK, body = QueueState), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn get_queue(State(state): State<AppState>) -> Result<Json<QueueState>, ApiError> {
    Ok(Json(wire_queue_state(
        state.services().queue().snapshot().await?,
    )?))
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/queue/items", tag = "playback",
    request_body = QueueAppendRequest, responses((status = OK, body = PlaybackAssignment),
    (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = NOT_FOUND, body = crate::error::ApiErrorBody), (status = UNPROCESSABLE_ENTITY), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn append_items(
    State(state): State<AppState>,
    Json(request): Json<QueueAppendRequest>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state
        .services()
        .queue()
        .insert(
            request.items.into_iter().map(service_queue_item).collect(),
            service_queue_placement(request.placement),
        )
        .await
        .map_err(queue_error)?;
    committed_response(&state, assignment).await
}

#[cfg_attr(feature = "docs", utoipa::path(delete, path = "/api/queue", tag = "playback",
    responses((status = OK, body = PlaybackAssignment), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn clear_queue(
    State(state): State<AppState>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state.services().queue().clear().await?;
    committed_response(&state, assignment).await
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/queue/items/{entry_id}/play", tag = "playback",
    params(("entry_id" = QueueEntryId, Path)), responses((status = OK, body = PlaybackAssignment),
    (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = NOT_FOUND, body = crate::error::ApiErrorBody),
    (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn play_entry(
    State(state): State<AppState>,
    Path(entry_id): Path<QueueEntryId>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state
        .services()
        .queue()
        .play_entry(service_entry_id(entry_id)?)
        .await
        .map_err(queue_error)?;
    committed_response(&state, assignment).await
}

#[cfg_attr(feature = "docs", utoipa::path(patch, path = "/api/queue/items/{entry_id}", tag = "playback",
    params(("entry_id" = QueueEntryId, Path)), request_body = QueueMoveRequest, responses((status = OK, body = PlaybackAssignment),
    (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = NOT_FOUND, body = crate::error::ApiErrorBody),
    (status = UNPROCESSABLE_ENTITY), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn move_entry(
    State(state): State<AppState>,
    Path(entry_id): Path<QueueEntryId>,
    Json(request): Json<QueueMoveRequest>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state
        .services()
        .queue()
        .move_entry(
            service_entry_id(entry_id)?,
            request.before_entry_id.map(service_entry_id).transpose()?,
        )
        .await
        .map_err(queue_error)?;
    committed_response(&state, assignment).await
}

#[cfg_attr(feature = "docs", utoipa::path(delete, path = "/api/queue/items/{entry_id}", tag = "playback",
    params(("entry_id" = QueueEntryId, Path)), responses((status = OK, body = PlaybackAssignment),
    (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = NOT_FOUND, body = crate::error::ApiErrorBody),
    (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn remove_entry(
    State(state): State<AppState>,
    Path(entry_id): Path<QueueEntryId>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state
        .services()
        .queue()
        .remove_entry(service_entry_id(entry_id)?)
        .await
        .map_err(queue_error)?;
    committed_response(&state, assignment).await
}

#[cfg_attr(feature = "docs", utoipa::path(delete, path = "/api/queue/upcoming", tag = "playback",
    responses((status = OK, body = PlaybackAssignment), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn clear_upcoming(
    State(state): State<AppState>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state
        .services()
        .queue()
        .clear_upcoming()
        .await
        .map_err(queue_error)?;
    committed_response(&state, assignment).await
}

#[cfg_attr(feature = "docs", utoipa::path(get, path = "/api/playback", tag = "playback",
    responses((status = OK, body = PlaybackAssignment), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn get_playback(
    State(state): State<AppState>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state.services().queue().playback().await?;
    Ok(Json(wire_assignment(&state, assignment).await?))
}

#[cfg_attr(feature = "docs", utoipa::path(post, path = "/api/playback/commands", tag = "playback",
    request_body = PlaybackCommand, responses((status = OK, body = PlaybackAssignment),
    (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = NOT_FOUND, body = crate::error::ApiErrorBody), (status = UNPROCESSABLE_ENTITY), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn command(
    State(state): State<AppState>,
    Json(request): Json<PlaybackCommand>,
) -> Result<Json<PlaybackAssignment>, ApiError> {
    let assignment = state
        .services()
        .queue()
        .command(service_command(&request))
        .await
        .map_err(queue_error)?;
    committed_response(&state, assignment).await
}

#[cfg_attr(feature = "docs", utoipa::path(get, path = "/api/playback/events", tag = "playback",
    description = "Immediately returns the current assignment, then committed revisions as NDJSON. Blank-line heartbeats every 15 seconds. Reconnect to synchronize after the client one-hour stream timeout.",
    responses((status = OK, body = PlaybackAssignment, content_type = "application/x-ndjson"),
    (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn events(State(state): State<AppState>) -> Result<Response, ApiError> {
    // Subscribe before reading: a commit during initial metadata probing is still observed.
    let changes = state.subscribe_playback();
    let initial = wire_assignment(&state, state.services().queue().playback().await?).await?;
    let mut heartbeat = tokio::time::interval(HEARTBEAT_INTERVAL);
    heartbeat.tick().await;
    let last_revision = initial.revision;
    let stream = futures_util::stream::unfold(
        (state, changes, heartbeat, Some(initial), last_revision),
        |(state, mut changes, mut heartbeat, initial, mut last_revision)| async move {
            if let Some(initial) = initial {
                return Some((
                    super::ndjson_line(&initial),
                    (state, changes, heartbeat, None, last_revision),
                ));
            }
            loop {
                let heartbeat_tick = tokio::select! {
                    notification = changes.changed() => {
                        if notification.is_err() { return None; }
                        false
                    }
                    _ = heartbeat.tick() => true,
                };
                // Heartbeats also detect commits made by a different Services handle/process,
                // or a request cancelled after its commit but before notification.
                let revision = match state.services().queue().revision().await {
                    Ok(revision) => revision,
                    Err(error) => {
                        eprintln!("Playback stream revision read failed: {error:#}");
                        return None;
                    }
                };
                if revision > last_revision {
                    let assignment = match state.services().queue().playback().await {
                        Ok(assignment) => assignment,
                        Err(error) => {
                            eprintln!("Playback stream failed: {error:#}");
                            return None;
                        }
                    };
                    if assignment.revision > last_revision {
                        state.publish_playback(assignment.revision);
                        last_revision = assignment.revision;
                        let response = match wire_assignment(&state, assignment).await {
                            Ok(response) => response,
                            Err(error) => {
                                eprintln!("Playback stream failed: {error:?}");
                                return None;
                            }
                        };
                        return Some((
                            super::ndjson_line(&response),
                            (state, changes, heartbeat, None, last_revision),
                        ));
                    }
                }
                if heartbeat_tick {
                    return Some((
                        Ok("\n".to_owned()),
                        (state, changes, heartbeat, None, last_revision),
                    ));
                }
            }
        },
    );
    // The response owns the stream and its watch receiver. Cancellation drops both;
    // there is no detached task or transaction waiting for the next notification.
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-ndjson"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}

#[cfg(all(test, feature = "sqlite"))]
#[path = "playback_tests.rs"]
mod tests;
