use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
};
use radio_protocol::{AudioModsMode, AudioModsPatch, AudioModsProfile, AudioModsSettings};
use radio_services::AudioModsError;

pub(super) const fn wire_mods_mode(mode: radio_services::AudioModsMode) -> AudioModsMode {
    match mode {
        radio_services::AudioModsMode::None => AudioModsMode::None,
        radio_services::AudioModsMode::Dt => AudioModsMode::Dt,
        radio_services::AudioModsMode::Ht => AudioModsMode::Ht,
    }
}

const fn service_mods_mode(mode: AudioModsMode) -> radio_services::AudioModsMode {
    match mode {
        AudioModsMode::None => radio_services::AudioModsMode::None,
        AudioModsMode::Dt => radio_services::AudioModsMode::Dt,
        AudioModsMode::Ht => radio_services::AudioModsMode::Ht,
    }
}

pub(super) const fn wire_mods_profile(
    profile: radio_services::AudioModsProfile,
) -> AudioModsProfile {
    AudioModsProfile {
        mode: wire_mods_mode(profile.mode),
        speed_percent: profile.speed_percent,
        adjust_pitch: profile.adjust_pitch,
    }
}

const fn service_mods_profile(profile: AudioModsProfile) -> radio_services::AudioModsProfile {
    radio_services::AudioModsProfile {
        mode: service_mods_mode(profile.mode),
        speed_percent: profile.speed_percent,
        adjust_pitch: profile.adjust_pitch,
    }
}

const fn wire_mods_settings(settings: radio_services::AudioModsSettings) -> AudioModsSettings {
    AudioModsSettings {
        individual_mods_enabled: settings.individual_mods_enabled,
        global_profile: wire_mods_profile(settings.global_profile),
    }
}

fn mods_error(error: anyhow::Error) -> ApiError {
    match error.downcast_ref::<AudioModsError>() {
        Some(reason @ AudioModsError::UnknownAudio(_)) => ApiError::not_found(reason.to_string()),
        Some(reason) => ApiError::bad_request(reason.to_string()),
        None => error.into(),
    }
}

#[cfg_attr(feature = "docs", utoipa::path(get, path = "/api/user-data/audio-mods", tag = "user-data",
    responses((status = OK, body = AudioModsSettings), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn get(
    State(state): State<AppState>,
) -> Result<Json<AudioModsSettings>, ApiError> {
    Ok(Json(wire_mods_settings(
        state.services().audio_mods().get().await?,
    )))
}

#[cfg_attr(feature = "docs", utoipa::path(patch, path = "/api/user-data/audio-mods", tag = "user-data", request_body = AudioModsPatch,
    responses((status = OK, body = AudioModsSettings), (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn patch(
    State(state): State<AppState>,
    body: Result<Json<AudioModsPatch>, JsonRejection>,
) -> Result<Json<AudioModsSettings>, ApiError> {
    let Json(body) = body.map_err(|error| ApiError::bad_request(error.body_text()))?;
    let settings = state
        .services()
        .audio_mods()
        .update(radio_services::AudioModsPatch {
            individual_mods_enabled: body.individual_mods_enabled,
            global_mode: body.global_mode.map(service_mods_mode),
            global_speed_percent: body.global_speed_percent,
            global_adjust_pitch: body.global_adjust_pitch,
        })
        .await
        .map_err(mods_error)?;
    Ok(Json(wire_mods_settings(settings)))
}

#[cfg_attr(feature = "docs", utoipa::path(put, path = "/api/audio-sources/{id}/mods", tag = "user-data", params(("id" = i32, Path)), request_body = AudioModsProfile,
    responses((status = NO_CONTENT), (status = BAD_REQUEST, body = crate::error::ApiErrorBody), (status = NOT_FOUND, body = crate::error::ApiErrorBody), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn put(
    State(state): State<AppState>,
    Path(id): Path<i32>,
    body: Result<Json<AudioModsProfile>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(|error| ApiError::bad_request(error.body_text()))?;
    state
        .services()
        .audio_mods()
        .set_profile(id, Some(service_mods_profile(body)))
        .await
        .map_err(mods_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg_attr(feature = "docs", utoipa::path(delete, path = "/api/audio-sources/{id}/mods", tag = "user-data", params(("id" = i32, Path)),
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = crate::error::ApiErrorBody), (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody))))]
pub(crate) async fn delete(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    state
        .services()
        .audio_mods()
        .set_profile(id, None)
        .await
        .map_err(mods_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(all(test, feature = "sqlite"))]
mod tests;
