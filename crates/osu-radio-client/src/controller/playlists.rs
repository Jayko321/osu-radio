//! Linear playlist navigation, editor, mutation, image loading, and detail projection orchestration.
use super::{AppUpdate, Completed, Controller};
use crate::{
    Track, describe,
    models::Playlist,
    view_models::{
        PlaylistAction,
        playlists::{Mutation, PlaylistEvent, PlaylistImage},
        queue::PlaylistPlayback,
    },
};
use std::sync::Arc;

impl Controller {
    pub(crate) fn emit_playlists(&self) {
        (self.emit)(AppUpdate::Playlists(self.playlists.view.clone()));
    }

    #[allow(clippy::too_many_lines)] // Keep command guards and state transitions together.
    pub(crate) fn playlist_action(&mut self, action: PlaylistAction) {
        if matches!(
            action,
            PlaylistAction::Select(_)
                | PlaylistAction::SelectItem(_)
                | PlaylistAction::ShowLibrary
                | PlaylistAction::ShowPlaylists
        ) {
            self.finish_volume_editing();
        }
        match action {
            PlaylistAction::ShowLibrary => self.show_playlists(false),
            PlaylistAction::ShowPlaylists | PlaylistAction::Open => {
                self.show_playlists(true);
                self.refresh_playlists();
                if let Some(id) = self.playlists.view.active_id
                    && self.playlists.view.active.is_none()
                {
                    self.load_playlist(id);
                }
            }
            PlaylistAction::Search(query) => self.playlists.view.query = query,
            PlaylistAction::BeginCreate => self.playlists.begin_playlist_editor(None),
            PlaylistAction::BeginEdit(id) => self.playlists.begin_playlist_editor(Some(id)),
            PlaylistAction::SetEditorName(name) => {
                if self.playlists.view.editor_open && !self.playlists.view.busy {
                    self.playlists.view.editor_name = name;
                }
            }
            PlaylistAction::CancelEditor => {
                if !self.playlists.view.busy {
                    self.playlists.close_playlist_editor();
                }
            }
            PlaylistAction::SaveEditor => self.save_playlist_editor(),
            PlaylistAction::CompleteCoverPick { epoch, png } => {
                if !self.playlists.view.busy {
                    self.playlists.view.complete_cover_pick(epoch, png);
                }
            }
            PlaylistAction::ResetEditorCover => {
                if !self.playlists.view.busy {
                    self.playlists.view.reset_editor_cover();
                }
            }
            PlaylistAction::RequestCover { id, revision } => {
                self.playlists
                    .request_playlist_image(PlaylistImage::Custom { id, revision });
                return;
            }
            PlaylistAction::RequestArtwork { id, beatmap_id } => {
                self.playlists
                    .request_playlist_image(PlaylistImage::Automatic { id, beatmap_id });
                return;
            }
            PlaylistAction::Close => {
                if !self.playlists.view.busy {
                    self.playlists.view.open = false;
                    self.playlists.view.adding = false;
                    self.playlists.candidates_epoch =
                        self.playlists.candidates_epoch.wrapping_add(1);
                }
            }
            PlaylistAction::Refresh => self.refresh_active_playlist_views(),
            PlaylistAction::Select(id) => self.select_playlist(id),
            PlaylistAction::SelectItem(id) => {
                if self.playlists.select_item(id) {
                    self.emit_selection();
                }
            }
            PlaylistAction::Play { id, start_item_id } => {
                self.queue_playlist(PlaylistPlayback::Play(id, start_item_id));
            }
            PlaylistAction::AddToQueue(id) => {
                self.queue_playlist(PlaylistPlayback::Append(id));
            }
            PlaylistAction::TogglePlayback => {
                if self.playlists.view.showing_detail() {
                    self.toggle_playback();
                }
            }
            PlaylistAction::OpenAdd => self.open_playlist_add(),
            PlaylistAction::ChooseTarget(id) => {
                if self
                    .playlists
                    .view
                    .playlists
                    .iter()
                    .any(|playlist| playlist.id == id)
                {
                    self.playlists.view.target_id = Some(id);
                }
            }
            PlaylistAction::ToggleDifficulty(id) => {
                if !self.playlists.view.busy
                    && let Some(candidate) = self
                        .playlists
                        .view
                        .candidates
                        .iter_mut()
                        .find(|candidate| candidate.beatmap_id == id)
                {
                    candidate.checked = !candidate.checked;
                }
            }
            action => self.mutate_playlist(action),
        }
        self.emit_playlists();
    }

    fn show_playlists(&mut self, visible: bool) {
        if !self.playlists.set_visible(visible) {
            return;
        }
        self.advance_media(false);
        self.emit_playlists();
        self.emit_selection();
    }

    fn save_playlist_editor(&mut self) {
        if !self.playlists.view.editor_open || self.playlists.view.busy {
            return;
        }
        let name = self.playlists.view.editor_name.trim().to_owned();
        if name.is_empty() {
            self.playlists.view.message = "Playlist name cannot be empty.".into();
            return;
        }
        let Some(api) = self.api() else {
            self.playlists.view.message = "Connect to the server to edit playlists.".into();
            return;
        };
        let epoch = self.playlists.view.editor_epoch;
        let id = self.playlists.view.editor_id;
        let png = self.playlists.view.editor_cover_png.clone();
        let reset = self.playlists.view.editor_cover_reset;
        self.playlists.view.busy = true;
        self.playlists.view.loading = false;
        self.playlists.view.message.clear();
        self.playlists.list_epoch = self.playlists.list_epoch.wrapping_add(1);
        self.playlists.detail_epoch = self.playlists.detail_epoch.wrapping_add(1);
        self.task(async move {
            let saved = match id {
                Some(id) => api.rename_playlist(id, &name).await,
                None => api.create_playlist(&name).await,
            }
            .map_err(|error| describe(&error));
            let result = match &saved {
                Err(error) => Err(error.clone()),
                Ok(playlist) => {
                    if let Some(png) = png {
                        api.set_playlist_cover(playlist.id, (*png).clone())
                            .await
                            .map_err(|error| describe(&error))
                    } else if reset {
                        api.reset_playlist_cover(playlist.id)
                            .await
                            .map_err(|error| describe(&error))
                            .map(|()| {
                                let mut summary = playlist.clone();
                                summary.custom_cover_revision = None;
                                summary
                            })
                    } else {
                        Ok(playlist.clone())
                    }
                }
            };
            Completed::Playlist(PlaylistEvent::EditorSaved {
                epoch,
                saved: saved.ok(),
                result,
            })
        });
    }

    pub(crate) fn start_playlist_images(&mut self) {
        if self.media.gui_hidden {
            return;
        }
        let Some(api) = self.api() else {
            return;
        };
        while self.playlists.images.len() < 4 {
            let Some(request) = self.playlists.pending_images.pop_front() else {
                break;
            };
            if !self.playlists.playlist_image_current(request) {
                continue;
            }
            self.playlists.images.insert(request);
            let api = api.clone();
            self.task(async move {
                let result = match request {
                    PlaylistImage::Custom { id, .. } => api.playlist_cover(id).await,
                    PlaylistImage::Automatic { beatmap_id, .. } => api.cover(beatmap_id).await,
                }
                .map_err(|error| describe(&error));
                Completed::Playlist(PlaylistEvent::Image { request, result })
            });
        }
    }

    fn open_playlist_add(&mut self) {
        let selected = if self.playlists.view.showing_detail() {
            self.playlists
                .view
                .selected_item()
                .and_then(|item| item.audio_source_id)
        } else {
            self.library.selected
        };
        let Some(id) = selected else {
            return;
        };
        self.playlists.candidates_epoch = self.playlists.candidates_epoch.wrapping_add(1);
        self.playlists.view.open = true;
        self.playlists.view.adding = true;
        self.playlists.view.candidates.clear();
        self.refresh_playlists();
        if self.library.contains(id)
            && let Some(track) = self.tracks.get(id).cloned()
        {
            self.playlists.install_candidates(&track);
        } else if let Some(api) = self.api() {
            // Search results may omit a playlist song; reload its complete difficulty group.
            let epoch = self.playlists.candidates_epoch;
            self.playlists.view.message = "Loading difficulties…".into();
            self.task(async move {
                let result = api
                    .search_tracks("")
                    .await
                    .map_err(|error| describe(&error))
                    .and_then(|tracks| {
                        tracks
                            .into_iter()
                            .find(|track| track.audio_source_id == id)
                            .map(Track::from)
                            .ok_or_else(|| {
                                "This song is no longer available. Refresh the library.".into()
                            })
                    });
                Completed::Playlist(PlaylistEvent::Candidates { epoch, result })
            });
        }
    }

    fn refresh_active_playlist_views(&mut self) {
        self.refresh_playlists();
        if let Some(id) = self.playlists.view.active_id {
            self.load_playlist(id);
        }
    }

    pub(crate) fn refresh_playlist_views(&mut self) {
        // Import changes membership even if the library request or a pending edit fails.
        self.playlists.list_epoch = self.playlists.list_epoch.wrapping_add(1);
        self.playlists.detail_epoch = self.playlists.detail_epoch.wrapping_add(1);
        self.playlists.refresh_pending = self.playlists.view.busy;
        if self.playlists.refresh_pending {
            return;
        }
        self.refresh_active_playlist_views();
        self.emit_playlists();
    }

    pub(crate) fn refresh_playlists(&mut self) {
        if self.playlists.view.busy {
            return;
        }
        let Some(api) = self.api() else {
            self.playlists.view.message = "Connect to the server to load playlists.".into();
            return;
        };
        self.playlists.list_epoch = self.playlists.list_epoch.wrapping_add(1);
        let epoch = self.playlists.list_epoch;
        self.playlists.view.loading = true;
        self.playlists.view.message.clear();
        self.task(async move {
            Completed::Playlist(PlaylistEvent::List {
                epoch,
                result: api.playlists().await.map_err(|error| describe(&error)),
            })
        });
    }

    fn select_playlist(&mut self, id: Option<i32>) {
        self.playlists.clear_detail(id);
        self.advance_media(false);
        self.emit_playlists();
        if let Some(id) = id {
            self.load_playlist(id);
        }
        (self.emit)(AppUpdate::PlaylistTracksReplaced {
            tracks: Vec::new(),
            invalidate_artwork: false,
        });
        self.emit_selection();
        self.prune_track_cache();
    }

    fn load_playlist(&mut self, id: i32) {
        let Some(api) = self.api() else {
            return;
        };
        self.playlists.detail_epoch = self.playlists.detail_epoch.wrapping_add(1);
        let epoch = self.playlists.detail_epoch;
        if self.playlists.view.message.is_empty() {
            self.playlists.view.message = "Loading playlist…".into();
        }
        self.task(async move {
            Completed::Playlist(PlaylistEvent::Detail {
                epoch,
                id,
                result: api.playlist(id).await.map_err(|error| describe(&error)),
            })
        });
    }

    fn mutate_playlist(&mut self, action: PlaylistAction) {
        if self.playlists.view.busy {
            return;
        }
        let Some(api) = self.api() else {
            self.playlists.view.message = "Connect to the server to edit playlists.".into();
            return;
        };
        let active = self.playlists.view.active_id;
        let target = self.playlists.view.target_id;
        let ids: Vec<_> = self
            .playlists
            .view
            .candidates
            .iter()
            .filter(|candidate| candidate.checked)
            .map(|candidate| candidate.beatmap_id)
            .collect();
        if matches!(action, PlaylistAction::Add) && (target.is_none() || ids.is_empty()) {
            self.playlists.view.message = "Choose a playlist and at least one difficulty.".into();
            return;
        }
        self.playlists.list_epoch = self.playlists.list_epoch.wrapping_add(1);
        self.playlists.detail_epoch = self.playlists.detail_epoch.wrapping_add(1);
        self.playlists.view.busy = true;
        self.playlists.view.loading = false;
        self.playlists.view.message.clear();
        self.task(async move {
            let result = async {
                match action {
                    PlaylistAction::Create(name) => {
                        api.create_playlist(&name).await.map(Mutation::Created)
                    }
                    PlaylistAction::Rename { id, name } => {
                        api.rename_playlist(id, &name).await.map(Mutation::Renamed)
                    }
                    PlaylistAction::Delete(id) => api
                        .delete_playlist(id)
                        .await
                        .map(|()| Mutation::Deleted(id)),
                    PlaylistAction::Add => api
                        .add_playlist_items(target.unwrap_or(-1), &ids)
                        .await
                        .map(Mutation::Items),
                    PlaylistAction::RemoveItem(item_id) => api
                        .remove_playlist_item(active.unwrap_or(-1), item_id)
                        .await
                        .map(|()| Mutation::Removed {
                            playlist_id: active.unwrap_or(-1),
                            item_id,
                        }),
                    _ => Err(crate::ApiError::Protocol(
                        "Unsupported playlist action.".into(),
                    )),
                }
            }
            .await
            .map_err(|error| describe(&error));
            Completed::Playlist(PlaylistEvent::Mutation(result))
        });
    }

    #[allow(clippy::too_many_lines)] // Keep epoch checks and their state transitions together.
    pub(crate) fn playlist_event(&mut self, event: PlaylistEvent) {
        match event {
            PlaylistEvent::Image { request, result } => {
                self.playlists.images.remove(&request);
                if self.playlists.playlist_image_current(request)
                    && let Ok(Some(bytes)) = result
                {
                    (self.emit)(match request {
                        PlaylistImage::Custom { id, revision } => AppUpdate::PlaylistCover {
                            id,
                            revision,
                            bytes,
                        },
                        PlaylistImage::Automatic { id, beatmap_id } => AppUpdate::PlaylistArtwork {
                            id,
                            beatmap_id,
                            bytes,
                        },
                    });
                }
                return;
            }
            PlaylistEvent::EditorSaved {
                epoch,
                saved,
                result,
            } => {
                if epoch != self.playlists.view.editor_epoch || !self.playlists.view.editor_open {
                    return;
                }
                self.playlists.view.busy = false;
                if let Some(saved) = saved {
                    self.playlists.view.editor_id = Some(saved.id);
                    self.playlists.view.target_id = Some(saved.id);
                    self.playlists.install_playlist_summary(saved);
                }
                match result {
                    Ok(summary) => {
                        self.playlists.install_playlist_summary(summary);
                        self.playlists.close_playlist_editor();
                        self.refresh_playlists();
                    }
                    Err(error) => self.playlists.view.message = error,
                }
                if let Some(id) = self.playlists.view.active_id {
                    self.load_playlist(id);
                }
            }
            PlaylistEvent::Candidates { epoch, result } => {
                if epoch != self.playlists.candidates_epoch
                    || !self.playlists.view.open
                    || !self.playlists.view.adding
                {
                    return;
                }
                match result {
                    Ok(track) => {
                        self.playlists.install_candidates(&track);
                        if self.playlists.view.message == "Loading difficulties…" {
                            self.playlists.view.message.clear();
                        }
                    }
                    Err(error) => self.playlists.view.message = error,
                }
            }
            PlaylistEvent::List { epoch, result } => {
                if epoch != self.playlists.list_epoch {
                    return;
                }
                self.playlists.view.loading = false;
                match result {
                    Ok(playlists) => {
                        self.playlists.view.target_id = self
                            .playlists
                            .view
                            .target_id
                            .filter(|id| playlists.iter().any(|playlist| playlist.id == *id))
                            .or_else(|| playlists.first().map(|playlist| playlist.id));
                        self.playlists.view.playlists = playlists;
                        if self.playlists.view.active_id.is_some_and(|id| {
                            !self
                                .playlists
                                .view
                                .playlists
                                .iter()
                                .any(|playlist| playlist.id == id)
                        }) {
                            self.select_playlist(None);
                        }
                    }
                    Err(error) => self.playlists.view.message = error,
                }
            }
            PlaylistEvent::Detail { epoch, id, result } => {
                if epoch != self.playlists.detail_epoch || Some(id) != self.playlists.view.active_id
                {
                    return;
                }
                match result {
                    Ok(playlist) => {
                        self.install_playlist(playlist);
                        if self.playlists.view.message == "Loading playlist…" {
                            self.playlists.view.message.clear();
                        }
                    }
                    Err(error) => self.playlists.view.message = error,
                }
            }
            PlaylistEvent::Mutation(result) => {
                self.playlists.view.busy = false;
                match result {
                    Ok(mutation) => {
                        match mutation {
                            Mutation::Created(playlist) => {
                                self.playlists.view.target_id = Some(playlist.id);
                                self.playlists.view.playlists.push(playlist);
                            }
                            Mutation::Renamed(playlist) => {
                                self.playlists.install_playlist_summary(playlist);
                            }
                            Mutation::Deleted(id) => {
                                self.playlists
                                    .view
                                    .playlists
                                    .retain(|playlist| playlist.id != id);
                                if self.playlists.view.editor_id == Some(id) {
                                    self.playlists.close_playlist_editor();
                                }
                                if self.playlists.view.active_id == Some(id) {
                                    self.select_playlist(None);
                                }
                            }
                            Mutation::Items(playlist) => {
                                if self.playlists.view.active_id == Some(playlist.id) {
                                    self.install_playlist(playlist);
                                }
                                self.playlists.view.open = false;
                            }
                            Mutation::Removed {
                                playlist_id,
                                item_id,
                            } => {
                                if let Some(playlist) = self
                                    .playlists
                                    .view
                                    .active
                                    .clone()
                                    .filter(|active| active.id == playlist_id)
                                {
                                    let mut playlist = Arc::unwrap_or_clone(playlist);
                                    playlist.items.retain(|item| item.id != item_id);
                                    self.install_playlist(playlist);
                                }
                            }
                        }
                        self.refresh_active_playlist_views();
                    }
                    Err(error) => self.playlists.view.message = error,
                }
            }
        }
        if self.playlists.refresh_pending && !self.playlists.view.busy {
            let message = std::mem::take(&mut self.playlists.view.message);
            self.refresh_playlist_views();
            if !message.is_empty() {
                self.playlists.view.message = message;
            }
        }
        self.emit_playlists();
        self.emit_selection();
        self.prune_track_cache();
    }

    pub(crate) fn install_playlist(&mut self, playlist: Playlist) {
        for item in &playlist.items {
            if let Some(audio_id) = item.audio_source_id.filter(|id| *id >= 0) {
                let overrides = self.track_overrides(audio_id, true);
                self.tracks.ingest_playlist_item(item, overrides);
            }
        }
        if self.playlists.view.showing_detail() {
            self.advance_media(false);
        }
        self.playlists
            .replace_detail(playlist, self.settings.sort, &self.tracks);
        self.emit_playlists();
        (self.emit)(AppUpdate::PlaylistTracksReplaced {
            tracks: self.playlists.project_tracks(&self.tracks),
            invalidate_artwork: false,
        });
        self.prune_track_cache();
    }
}
