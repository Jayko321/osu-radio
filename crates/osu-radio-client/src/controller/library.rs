//! Linear library loading, selection, sorting, and name-preference orchestration.
use super::{AppUpdate, Completed, Controller, OperationStatus, SettingsRetry, failure};
use crate::{
    Track, TrackNamePreferences, describe,
    view_models::{PlaylistAction, TrackSort},
};
use std::time::Duration;

impl Controller {
    pub(crate) fn refresh_library(&mut self) {
        self.load_library(Duration::ZERO, true);
    }

    pub(crate) fn load_library(&mut self, delay: Duration, invalidate_artwork: bool) {
        let (request, invalidate_artwork) = self.library.begin_load(delay, invalidate_artwork);
        let Some(api) = self.api() else {
            self.connect();
            return;
        };
        let query = self.library.query.clone();
        self.library.status = OperationStatus {
            loading: true,
            message: "Loading library…".into(),
            ..Default::default()
        };
        (self.emit)(AppUpdate::LibraryStatus(self.library.status.clone()));
        self.library.task = Some(self.task(async move {
            tokio::time::sleep(delay).await;
            Completed::Library {
                request,
                invalidate_artwork,
                result: api
                    .search_tracks(&query)
                    .await
                    .map(|tracks| tracks.into_iter().map(Track::from).collect())
                    .map_err(|error| describe(&error)),
            }
        }));
    }

    pub(crate) fn library_loaded(
        &mut self,
        request: u64,
        invalidate_artwork: bool,
        result: Result<Vec<Track>, String>,
    ) {
        if !self.library.accepts(request) {
            return;
        }
        match result {
            Ok(tracks) => {
                self.library.invalidation_pending = false;
                self.replace_tracks(tracks, invalidate_artwork);
                if self.playlists.view.active_id.is_some() {
                    self.playlist_action(PlaylistAction::Refresh);
                }
            }
            Err(error) => self.library.status = failure(error, SettingsRetry::Load),
        }
        (self.emit)(AppUpdate::LibraryStatus(self.library.status.clone()));
    }

    pub(crate) fn replace_tracks(&mut self, tracks: Vec<Track>, invalidate_artwork: bool) {
        self.advance_media(invalidate_artwork);
        let ids: Vec<i32> = tracks
            .into_iter()
            .filter_map(|track| {
                let id = track.audio_source_id;
                if id < 0 {
                    return None;
                }
                let overrides = self.track_overrides(id, !invalidate_artwork);
                self.tracks.upsert_library_track(track, overrides);
                Some(id)
            })
            .collect();
        self.library.replace(
            ids,
            self.player.current_audio_id,
            self.settings.sort,
            &self.tracks,
        );
        (self.emit)(AppUpdate::LibraryTracksReplaced {
            tracks: self.library.project_tracks(&self.tracks),
            invalidate_artwork,
        });
        (self.emit)(AppUpdate::LibrarySelected(self.library.selected));
        self.emit_selection();
        self.prune_track_cache();
    }

    pub(crate) fn select_track(&mut self, id: Option<i32>) {
        self.finish_volume_editing();
        let available = id.is_none_or(|id| self.track(id).is_some());
        if self.library.select(id, available) {
            (self.emit)(AppUpdate::LibrarySelected(id));
            self.emit_selection();
            self.media.prioritize_selected(id);
        }
    }

    pub(crate) fn set_track_sort(&mut self, sort: TrackSort) {
        if !self.settings.set_sort(sort) {
            return;
        }
        (self.emit)(AppUpdate::TrackSort(sort));
        self.reorder_tracks();
        self.emit_selection();
    }

    pub(crate) fn set_name_preferences(&mut self, preferences: TrackNamePreferences) {
        if !self.settings.set_name_preferences(preferences) {
            return;
        }
        (self.emit)(AppUpdate::SettingsPreferences(
            self.settings.preferences.clone(),
        ));
        self.tracks.set_name_preferences(preferences);
        self.update_discord();
        self.reorder_tracks();
        self.emit_queue();
        if self.playlists.view.showing_detail() && self.playlists.view.active.is_none() {
            // Loading retains the old caption; adapters keep the selection unavailable.
            (self.emit)(AppUpdate::TrackSelected(
                self.player.selected_track(&self.tracks),
            ));
            self.emit_player();
        } else {
            self.emit_selection();
        }
    }

    pub(crate) fn reorder_tracks(&mut self) {
        self.library.reorder(self.settings.sort, &self.tracks);
        self.playlists.reorder(self.settings.sort, &self.tracks);
        (self.emit)(AppUpdate::LibraryTracksReordered(
            self.library.project_tracks(&self.tracks),
        ));
        self.emit_playlists();
        (self.emit)(AppUpdate::PlaylistTracksReordered(
            self.playlists.project_tracks(&self.tracks),
        ));
    }

    #[cfg(test)]
    pub(crate) fn record_last_played(&mut self, audio_id: i32, timestamp_ms: i64) {
        if self.tracks.record_last_played(audio_id, timestamp_ms)
            && (self.library.contains(audio_id) || self.playlists.contains_audio(audio_id))
        {
            self.reorder_tracks();
        }
    }
}
