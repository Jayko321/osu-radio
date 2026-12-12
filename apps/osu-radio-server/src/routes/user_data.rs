use axum::{
    Json,
    extract::{Path as RoutePath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use radio_protocol::{OsuFolder, OsuFolderChanges, RegisterOsuFolder, UserData};
use radio_services::model::OsuInstallation;
use radio_services::{FolderChanges, RegisterFolderError, UserDataOverview};

use crate::{error::ApiError, state::AppState};

pub(super) fn wire_osu_folder(installation: OsuInstallation) -> OsuFolder {
    OsuFolder {
        id: installation.id,
        kind: installation.kind.as_str().to_owned(),
        root_path: installation.root_path.to_string_lossy().into_owned(),
        marker_path: installation.marker_path.to_string_lossy().into_owned(),
        label: installation.label,
        enabled: installation.enabled,
        last_scanned_at: installation.last_scanned_at,
    }
}

fn wire_user_data(overview: UserDataOverview) -> UserData {
    UserData {
        id: overview.id,
        osu_folders: overview
            .osu_folders
            .into_iter()
            .map(wire_osu_folder)
            .collect(),
    }
}

pub(super) fn registration_error(error: RegisterFolderError) -> ApiError {
    match error {
        RegisterFolderError::RelativePath(path) => ApiError::bad_request(format!(
            "`{}` is not an absolute path. Register an osu! folder by its full path.",
            path.display()
        )),
        RegisterFolderError::NotAnOsuFolder(path) => ApiError::bad_request(format!(
            "No osu! installation was found in `{}`. Expected a client.realm or osu!.db there.",
            path.display()
        )),
        RegisterFolderError::Ambiguous { path, found } => ApiError::bad_request(format!(
            "`{}` holds {} osu! installations. Register each one by its own folder.",
            path.display(),
            found.len()
        )),
        RegisterFolderError::Failed(error) => ApiError::from(error),
    }
}

#[cfg_attr(
    feature = "docs",
    utoipa::path(
        get,
        path = "/api/user-data",
        tag = "user-data",
        description = "The singleton settings row with every registered osu! folder.",
        responses(
            (status = OK, body = UserData),
            (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody)
        )
    )
)]
pub(crate) async fn get_user_data(
    State(state): State<AppState>,
) -> Result<Json<UserData>, ApiError> {
    let overview = state.services().user_data().overview().await?;

    Ok(Json(wire_user_data(overview)))
}

#[cfg_attr(
    feature = "docs",
    utoipa::path(
        get,
        path = "/api/user-data/osu-folders",
        tag = "user-data",
        description = "Every registered osu! folder. An empty list is a valid state.",
        responses(
            (status = OK, body = Vec<OsuFolder>),
            (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody)
        )
    )
)]
pub(crate) async fn list_osu_folders(
    State(state): State<AppState>,
) -> Result<Json<Vec<OsuFolder>>, ApiError> {
    let folders = state.services().osu_installations().all().await?;

    Ok(Json(folders.into_iter().map(wire_osu_folder).collect()))
}

#[cfg_attr(
    feature = "docs",
    utoipa::path(
        post,
        path = "/api/user-data/osu-folders",
        tag = "user-data",
        description = "Registers an osu! folder by its absolute path. Discovery re-proves the installation and derives its kind; the client's claim is never trusted.",
        request_body = RegisterOsuFolder,
        responses(
            (status = CREATED, body = OsuFolder),
            (status = CONFLICT, description = "The folder is already registered.", body = OsuFolder),
            (status = BAD_REQUEST, description = "The path is relative, holds no installation, or holds more than one.", body = crate::error::ApiErrorBody),
            (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody)
        )
    )
)]
pub(crate) async fn register_osu_folder(
    State(state): State<AppState>,
    Json(request): Json<RegisterOsuFolder>,
) -> Result<Response, ApiError> {
    let registered = state
        .services()
        .osu_installations()
        .register_folder(request.path, request.label)
        .await
        .map_err(registration_error)?;

    let status = if registered.was_created() {
        StatusCode::CREATED
    } else {
        StatusCode::CONFLICT
    };
    let folder = wire_osu_folder(registered.into_installation());

    Ok((status, Json(folder)).into_response())
}

#[cfg_attr(
    feature = "docs",
    utoipa::path(
        patch,
        path = "/api/user-data/osu-folders/{id}",
        tag = "user-data",
        description = "Edits `label` and `enabled` only. An absent field is left alone; an explicit null label clears it. Changing the path means DELETE then POST.",
        params(("id" = i32, Path, description = "The registered folder's id.")),
        request_body = OsuFolderChanges,
        responses(
            (status = OK, body = OsuFolder),
            (status = NOT_FOUND, body = crate::error::ApiErrorBody),
            (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody)
        )
    )
)]
pub(crate) async fn update_osu_folder(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<i32>,
    Json(request): Json<OsuFolderChanges>,
) -> Result<Json<OsuFolder>, ApiError> {
    let updated = state
        .services()
        .osu_installations()
        .update(
            id,
            FolderChanges {
                label: request.label,
                enabled: request.enabled,
            },
        )
        .await?;

    let folder = updated.ok_or_else(|| unknown_folder(id))?;
    Ok(Json(wire_osu_folder(folder)))
}

#[cfg_attr(
    feature = "docs",
    utoipa::path(
        delete,
        path = "/api/user-data/osu-folders/{id}",
        tag = "user-data",
        description = "Removes a registered folder. Every beatmap set imported from it cascades away.",
        params(("id" = i32, Path, description = "The registered folder's id.")),
        responses(
            (status = NO_CONTENT, description = "The folder was removed."),
            (status = NOT_FOUND, body = crate::error::ApiErrorBody),
            (status = INTERNAL_SERVER_ERROR, body = crate::error::ApiErrorBody)
        )
    )
)]
pub(crate) async fn remove_osu_folder(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<i32>,
) -> Result<StatusCode, ApiError> {
    let removed = state.services().osu_installations().delete(id).await?;

    if removed {
        state.wake_queue_checks();
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(unknown_folder(id))
    }
}

pub(super) fn unknown_folder(id: i32) -> ApiError {
    ApiError::not_found(format!("No osu! folder is registered with id {id}."))
}

#[cfg(all(test, feature = "sqlite"))]
mod tests {
    use std::path::PathBuf;

    use crate::test_support::{empty_state, lazer_folder};

    use super::*;

    async fn register(state: &AppState, path: PathBuf, label: Option<&str>) -> Response {
        register_osu_folder(
            State(state.clone()),
            Json(RegisterOsuFolder {
                path,
                label: label.map(str::to_owned),
            }),
        )
        .await
        .expect("registration should answer")
    }

    #[tokio::test]
    async fn registration_errors_keep_expected_statuses_and_hide_unexpected_causes() {
        for (error, status, expected) in [
            (
                RegisterFolderError::RelativePath("relative".into()),
                StatusCode::BAD_REQUEST,
                "`relative` is not an absolute path. Register an osu! folder by its full path.",
            ),
            (
                RegisterFolderError::NotAnOsuFolder("fixture".into()),
                StatusCode::BAD_REQUEST,
                "No osu! installation was found in `fixture`. Expected a client.realm or osu!.db there.",
            ),
            (
                RegisterFolderError::Ambiguous {
                    path: "fixture".into(),
                    found: vec!["first".into(), "second".into()],
                },
                StatusCode::BAD_REQUEST,
                "`fixture` holds 2 osu! installations. Register each one by its own folder.",
            ),
            (
                RegisterFolderError::Failed(anyhow::anyhow!("private fixture failure")),
                StatusCode::INTERNAL_SERVER_ERROR,
                "The server failed to handle the request.",
            ),
        ] {
            let response = registration_error(error).into_response();
            assert_eq!(response.status(), status);
            let body = axum::body::to_bytes(response.into_body(), 1024)
                .await
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                serde_json::json!({"error": expected})
            );
        }
    }

    #[tokio::test]
    async fn registering_a_folder_answers_201_and_listing_returns_it() {
        let state = empty_state().await;
        let folder = lazer_folder();

        let response = register(&state, folder.path().to_path_buf(), Some("Desktop")).await;
        assert_eq!(response.status(), StatusCode::CREATED);

        let Json(listed) = list_osu_folders(State(state))
            .await
            .expect("folders should be listed");

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].kind, "lazer");
        assert_eq!(listed[0].label.as_deref(), Some("Desktop"));
        assert!(listed[0].enabled);
        assert_eq!(listed[0].last_scanned_at, None);
    }

    #[tokio::test]
    async fn registering_the_same_folder_again_answers_409() {
        let state = empty_state().await;
        let folder = lazer_folder();

        register(&state, folder.path().to_path_buf(), Some("Desktop")).await;
        let response = register(&state, folder.path().to_path_buf(), Some("Changed")).await;

        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("conflict body should be readable");
        let stored: serde_json::Value = serde_json::from_slice(&body)
            .expect("conflict body should retain the folder response shape");
        assert_eq!(stored["id"], 1);
        assert_eq!(stored["label"], "Desktop");
        assert_eq!(stored["enabled"], true);
        assert!(stored["last_scanned_at"].is_null());
    }

    #[tokio::test]
    async fn registering_a_folder_without_an_installation_answers_400() {
        let state = empty_state().await;
        let empty = tempfile::TempDir::new().expect("temp dir");

        let error = register_osu_folder(
            State(state),
            Json(RegisterOsuFolder {
                path: empty.path().to_path_buf(),
                label: None,
            }),
        )
        .await
        .expect_err("an empty folder should be rejected");

        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn get_user_data_returns_the_settings_row_with_its_folders() {
        let state = empty_state().await;
        let folder = lazer_folder();
        register(&state, folder.path().to_path_buf(), None).await;

        let Json(user_data) = get_user_data(State(state))
            .await
            .expect("user data should load");

        assert_eq!(user_data.id, 1);
        assert_eq!(user_data.osu_folders.len(), 1);
    }

    #[tokio::test]
    async fn patching_only_the_supplied_fields_leaves_the_rest_alone() {
        let state = empty_state().await;
        let folder = lazer_folder();
        register(&state, folder.path().to_path_buf(), Some("Desktop")).await;

        let Json(updated) = update_osu_folder(
            State(state.clone()),
            RoutePath(1),
            Json(OsuFolderChanges {
                enabled: Some(false),
                ..OsuFolderChanges::default()
            }),
        )
        .await
        .expect("the folder should update");

        assert!(!updated.enabled);
        assert_eq!(updated.label.as_deref(), Some("Desktop"));

        let Json(cleared) = update_osu_folder(
            State(state),
            RoutePath(1),
            Json(OsuFolderChanges {
                label: Some(None),
                ..OsuFolderChanges::default()
            }),
        )
        .await
        .expect("the folder should update");

        assert_eq!(cleared.label, None);
        assert!(!cleared.enabled);
    }

    #[tokio::test]
    async fn an_absent_label_and_an_explicit_null_label_differ() {
        let absent: OsuFolderChanges =
            serde_json::from_str(r#"{"enabled":true}"#).expect("body should parse");
        let null = serde_json::from_str::<OsuFolderChanges>(r#"{"label":null}"#)
            .expect("body should parse");

        assert_eq!(absent.label, None);
        assert_eq!(null.label, Some(None));
    }

    #[tokio::test]
    async fn deleting_a_folder_answers_204_then_404() {
        let state = empty_state().await;
        let folder = lazer_folder();
        register(&state, folder.path().to_path_buf(), None).await;

        let status = remove_osu_folder(State(state.clone()), RoutePath(1))
            .await
            .expect("the folder should be removed");
        assert_eq!(status, StatusCode::NO_CONTENT);

        let error = remove_osu_folder(State(state), RoutePath(1))
            .await
            .expect_err("a removed folder should not be found");
        assert_eq!(error.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn patching_an_unknown_folder_answers_404() {
        let state = empty_state().await;

        let error = update_osu_folder(
            State(state),
            RoutePath(404),
            Json(OsuFolderChanges {
                enabled: Some(false),
                ..OsuFolderChanges::default()
            }),
        )
        .await
        .expect_err("an unknown folder should not be found");

        assert_eq!(error.status(), StatusCode::NOT_FOUND);
    }
}
