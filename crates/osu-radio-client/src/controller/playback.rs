//! Linear playback assignment, worker lifecycle, transport commands, and Discord updates.
use super::{AppUpdate, Completed, Controller};
use crate::{
    describe,
    models::{PlaybackAssignment, PlaybackCommand, PlaybackMode},
    playback::{Playback, PlayerState},
    view_models::{
        player::{PrimaryAction, repeat_from_media, scaled, speed_percent},
        queue::{PendingPlayback, PlaylistPlayback},
    },
};
use std::{sync::Arc, time::Duration};

impl Controller {
    pub(crate) fn emit_player(&self) {
        let selected = self.player.selected_track(&self.tracks);
        (self.emit)(AppUpdate::Player(self.player.build_presentation(
            selected.as_ref(),
            &self.playlists,
            &self.settings,
            self.session.is_some(),
        )));
    }

    pub(crate) fn update_discord(&mut self) {
        let track = self
            .player
            .current_track(&self.tracks)
            .filter(|_| self.player.system_worker_current());
        self.discord.update(track, &self.player.playback);
    }

    /// Never starts the worker: with no worker there is no engine to silence yet.
    pub(crate) fn set_muted(&mut self, muted: bool) {
        if self.player.muted == muted {
            return;
        }
        self.player.muted = muted;
        if let Some(worker) = &self.playback {
            worker.send(crate::playback::Command::SetMuted(muted));
        }
        self.emit_player();
    }

    pub(crate) fn ensure_playback(&mut self) -> bool {
        if self.playback.is_none() {
            let sender = self.worker_sender.clone();
            match crate::playback::Worker::spawn(Arc::new(move |state| {
                let _ = sender.send(state);
            })) {
                Ok((worker, downloads)) => {
                    if self.player.muted {
                        worker.send(crate::playback::Command::SetMuted(true));
                    }
                    self.playback = Some(worker);
                    self.downloads = Some(downloads);
                }
                Err(error) => {
                    self.worker_start_failed(error.to_string());
                    return false;
                }
            }
        }
        true
    }

    pub(crate) fn worker_start_failed(&mut self, error: String) {
        self.player.playback = Playback {
            error: Some(error),
            ..Default::default()
        };
        self.player.transport_error = None;
        (self.emit)(AppUpdate::Playback(self.player.playback.clone()));
        self.emit_player();
    }

    pub(crate) fn playback_error(&mut self, error: String) {
        let assignment = self.player.assignment.as_ref();
        let mut playback = self.player.playback.clone();
        playback.current_entry_id = assignment.and_then(|state| state.current_entry_id);
        playback.waiting_for_check = assignment.is_some_and(|state| state.waiting_for_check);
        playback.current_audio_id = assignment.and_then(|state| state.current_audio_source_id);
        playback.current_playlist_item_id =
            assignment.and_then(|state| state.current_playlist_item_id);
        playback.playback_token = assignment.map_or(0, |state| state.playback_token);
        playback.can_next = assignment.is_some_and(|state| state.can_next);
        playback.can_previous = assignment.is_some_and(|state| state.can_previous);
        playback.error = Some(error.clone());
        self.player.transport_error = Some(error);
        (self.emit)(AppUpdate::Playback(playback));
        self.emit_player();
    }

    pub(crate) fn player_command(&mut self, command: crate::playback::Command) {
        if self.ensure_playback()
            && let Some(worker) = &self.playback
        {
            worker.send(command);
        }
    }

    pub(crate) fn cancel_audio(&mut self) {
        if let Some(worker) = &self.playback {
            worker.invalidate();
        }
        if let Some(task) = self.audio_task.take() {
            task.abort();
        }
    }

    pub(crate) fn download(&mut self, request: crate::playback::Download) {
        let Some(worker) = &self.playback else {
            return;
        };
        if !worker.is_current(request.generation) {
            return;
        }
        let Some(api) = self.api() else {
            worker.send(crate::playback::Command::Loaded {
                generation: request.generation,
                id: request.id,
                result: Err("Connect to the server before playing a track.".into()),
            });
            return;
        };
        let gate = self.audio_gate.clone();
        self.audio_task = Some(self.task(async move {
            let Ok(_permit) = gate.acquire_owned().await else {
                return Completed::Cancelled;
            };
            Completed::Audio {
                generation: request.generation,
                id: request.id,
                result: api
                    .download_audio(request.id)
                    .await
                    .map_err(|error| describe(&error)),
            }
        }));
    }

    pub(crate) fn assign_worker(&mut self) {
        let Some(assignment) = &self.player.assignment else {
            return;
        };
        let (id, token, mode) = (
            assignment.current_audio_source_id,
            assignment.playback_token,
            assignment.mode,
        );
        let entry_id = assignment.current_entry_id;
        let waiting_for_check = assignment.waiting_for_check;
        if self.ensure_playback() {
            if let Some(worker) = &self.playback {
                worker.send(crate::playback::Command::Assign {
                    generation: worker.generation(),
                    id,
                    playback_token: token,
                    entry_id,
                    waiting_for_check,
                    mode,
                    volume: self.assignment_volume(),
                    parameters: self.assignment_parameters(),
                });
            }
        } else if mode == PlaybackMode::Playing && !waiting_for_check {
            self.player.device_failed(token);
        }
    }

    pub(crate) fn toggle_playback(&mut self) {
        if self.session.is_none() || !self.settings.playback_ready() {
            return;
        }
        let detail = self.playlists.view.showing_detail();
        let selected = if detail {
            self.playlists.selected_track(&self.tracks)
        } else {
            self.player.selected_track(&self.tracks)
        };
        let playlist = if detail {
            let Some(item) = self.playlists.view.selected_item() else {
                return;
            };
            Some((item.playlist_id, item.id))
        } else {
            None
        };
        match self.player.primary_action(selected.as_ref(), playlist) {
            Some(PrimaryAction::Playback(command)) => self.queue_playback(command),
            Some(PrimaryAction::Playlist(playlist)) => self.queue_playlist(playlist),
            None => {}
        }
    }

    /// The one Previous rule for the button and system controls: restart locally past
    /// the threshold, else the server's Previous. The seek keeps pause and sends no `Started`.
    pub(crate) fn previous(&mut self) {
        if let Some(assignment) = &self.player.assignment
            && self.player.previous_restarts()
        {
            let command = crate::playback::Command::Seek {
                expected_id: assignment.current_audio_source_id,
                playback_token: assignment.playback_token,
                position: Duration::ZERO,
            };
            self.player_command(command);
            return;
        }
        self.queue_playback(PlaybackCommand::Previous);
    }

    pub(crate) fn toggle_shuffle(&mut self) {
        let Some(assignment) = &self.player.assignment else {
            return;
        };
        let enabled = !assignment.shuffle;
        self.queue_playback(PlaybackCommand::SetShuffle { enabled });
    }

    pub(crate) fn cycle_repeat(&mut self) {
        let Some(assignment) = &self.player.assignment else {
            return;
        };
        let mode = assignment.repeat.cycled();
        self.queue_playback(PlaybackCommand::SetRepeat { mode });
    }

    pub(crate) fn queue_playback(&mut self, command: PlaybackCommand) {
        if self.session.is_none() {
            self.playback_error("Connect to the server before playing a track.".into());
            return;
        }
        self.player
            .commands
            .push_back(PendingPlayback::command(command));
    }

    pub(crate) fn queue_playlist(&mut self, playlist: PlaylistPlayback) {
        if matches!(playlist, PlaylistPlayback::Append(_)) {
            let connected = self.session.is_some();
            self.set_queue_operation_status(
                connected,
                (!connected).then(|| "Connect to the server to queue a playlist.".into()),
            );
            if !connected {
                return;
            }
        }
        if self.session.is_none() {
            self.playback_error("Connect to the server to queue a playlist.".into());
            return;
        }
        self.player
            .commands
            .push_back(PendingPlayback::playlist(playlist));
    }

    pub(crate) fn start_playback_command(&mut self) {
        if self.player.command_busy || !self.settings.playback_ready() {
            return;
        }
        let Some(api) = self.api() else {
            return;
        };
        for _ in 0..self.player.commands.len() {
            let Some(pending) = self.player.commands.pop_front() else {
                break;
            };
            if pending.expected_token.is_some_and(|token| {
                self.player
                    .assignment
                    .as_ref()
                    .is_none_or(|state| state.playback_token != token)
            }) {
                continue;
            }
            if matches!(
                pending.command,
                PlaybackCommand::Finished { playback_token }
                    | PlaybackCommand::Failed { playback_token }
                    if self.player.pending_start == Some(playback_token)
            ) {
                // Finish may follow an immediate EOF; retain its start through callback retries.
                self.player.commands.push_back(pending);
                continue;
            }
            self.player.command_busy = true;
            self.task(async move {
                let result = match (&pending.queue, pending.playlist) {
                    (Some(crate::view_models::QueueAction::Play(id)), _) => {
                        api.play_queue_entry(*id).await
                    }
                    (Some(crate::view_models::QueueAction::Remove(id)), _) => {
                        api.remove_queue_entry(*id).await
                    }
                    (
                        Some(crate::view_models::QueueAction::Move {
                            id,
                            before_entry_id,
                        }),
                        _,
                    ) => api.move_queue_entry(*id, *before_entry_id).await,
                    (Some(crate::view_models::QueueAction::ClearUpcoming), _) => {
                        api.clear_upcoming_queue().await
                    }
                    (Some(crate::view_models::QueueAction::ClearAll), _) => api.clear_queue().await,
                    (Some(crate::view_models::QueueAction::Insert { items, placement }), _) => {
                        api.insert_queue(items, *placement).await
                    }
                    (_, Some(PlaylistPlayback::Play(id, start))) => {
                        api.play_playlist(id, start).await
                    }
                    (_, Some(PlaylistPlayback::Append(id))) => {
                        api.append_playlist_to_queue(id).await
                    }
                    _ => api.playback_command(&pending.command).await,
                }
                .map_err(|error| describe(&error));
                Completed::PlaybackCommand { pending, result }
            });
            break;
        }
    }

    pub(crate) fn playback_command_completed(
        &mut self,
        pending: PendingPlayback,
        result: Result<PlaybackAssignment, String>,
    ) {
        let queue_operation = pending.queue.is_some()
            || matches!(pending.playlist, Some(PlaylistPlayback::Append(_)));
        let previous_revision = self.player.assignment.as_ref().map(|state| state.revision);
        let success = result.is_ok();
        let operation_error = result.as_ref().err().cloned();
        self.player.command_busy = false;
        match result {
            Ok(assignment) => {
                if matches!(
                    pending.command,
                    PlaybackCommand::Started { playback_token }
                        if self.player.pending_start == Some(playback_token)
                ) {
                    self.player.pending_start = None;
                }
                self.apply_assignment(assignment);
            }
            Err(error) => {
                if !queue_operation {
                    self.playback_error(error);
                }
                // Completion callbacks are token-bound and idempotent, so retrying cannot skip twice.
                if matches!(
                    pending.command,
                    PlaybackCommand::Finished { .. }
                        | PlaybackCommand::Failed { .. }
                        | PlaybackCommand::Started { .. }
                        | PlaybackCommand::PauseIfCurrent { .. }
                ) {
                    self.task(async move {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        Completed::PlaybackRetry(pending)
                    });
                }
            }
        }
        if queue_operation {
            let busy = self.player.commands.iter().any(|pending| {
                pending.queue.is_some()
                    || matches!(pending.playlist, Some(PlaylistPlayback::Append(_)))
            });
            self.set_queue_operation_status(busy, operation_error);
        }
        // Even a successful no-op must refresh the open panel.
        if success
            && previous_revision == self.player.assignment.as_ref().map(|state| state.revision)
        {
            self.refresh_queue();
        }
    }

    pub(crate) fn start_playback_stream(&mut self) {
        let Some(api) = self.api() else {
            return;
        };
        let sender = self.assignment_sender.clone();
        self.task(async move {
            loop {
                // Re-read before each reconnect. Equal revisions must not restart a source.
                let snapshot = api.playback().await.map_err(|error| describe(&error));
                let _ = sender.send(snapshot);
                let stream_sender = sender.clone();
                let result = api
                    .playback_events(move |assignment| {
                        let _ = stream_sender.send(Ok(assignment));
                    })
                    .await;
                if let Err(error) = result {
                    let _ = sender.send(Err(describe(&error)));
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
    }

    pub(crate) fn assignment_result(&mut self, result: Result<PlaybackAssignment, String>) {
        match result {
            Ok(assignment) => self.apply_assignment(assignment),
            Err(error) => self.playback_error(error),
        }
    }

    pub(crate) fn apply_assignment(&mut self, assignment: PlaybackAssignment) {
        if !self.settings.playback_ready() {
            self.settings.defer_assignment(assignment);
            return;
        }
        if let Some(current) = &self.player.assignment
            && current.revision >= assignment.revision
        {
            if current.revision == assignment.revision
                && current.playback_token == assignment.playback_token
            {
                // The worker owns decoder/device errors; a healthy sync clears only transport errors.
                self.worker_update(self.player.playback.clone());
            }
            return;
        }
        let restart = self.player.assignment.as_ref().is_none_or(|current| {
            current.playback_token != assignment.playback_token
                || current.current_entry_id != assignment.current_entry_id
        });
        let last_played_changed = if let Some(wire) = assignment.track.clone() {
            let overrides = self.track_overrides(wire.audio_source_id, true);
            let (audio_id, changed) = self.tracks.upsert_assignment_track(
                wire,
                assignment.duration_ms.map(Duration::from_millis),
                assignment.volume_percent,
                assignment.mods,
                overrides,
            );
            self.player.current_audio_id = (audio_id >= 0).then_some(audio_id);
            changed
        } else {
            self.player.current_audio_id = None;
            if let Some(id) = assignment.current_audio_source_id.filter(|id| *id >= 0) {
                let overrides = self.track_overrides(id, false);
                self.tracks.update_assignment_without_track(
                    id,
                    assignment.duration_ms.map(Duration::from_millis),
                    assignment.volume_percent,
                    assignment.mods,
                    overrides,
                );
            }
            false
        };
        if last_played_changed
            && self
                .player
                .current_audio_id
                .is_some_and(|id| self.library.contains(id) || self.playlists.contains_audio(id))
        {
            self.reorder_tracks();
        }
        let recovered_paused =
            self.player.assignment.is_none() && assignment.mode == PlaybackMode::Paused;
        if restart
            && !recovered_paused
            && assignment.mode != PlaybackMode::Stopped
            && self.player.current_audio_id.is_some()
        {
            if self.playlists.view.showing_detail() {
                if let Some(item_id) = assignment.current_playlist_item_id
                    && self.playlists.select_item(item_id)
                {
                    self.emit_playlists();
                }
            } else {
                self.library
                    .select(assignment.current_audio_source_id, true);
                (self.emit)(AppUpdate::LibrarySelected(
                    assignment.current_audio_source_id,
                ));
            }
        }
        if let Some(id) = assignment.current_audio_source_id
            && let Some(duration) = self
                .player
                .current_track(&self.tracks)
                .and_then(|track| track.duration)
        {
            self.media.remember_duration(id, Some(duration));
        }
        self.player.assignment = Some(assignment);
        // A new assignment cannot borrow the old local track's Playing state.
        if restart {
            self.discord.update(None, &self.player.playback);
        }
        self.refresh_queue();
        if restart {
            self.finish_volume_editing();
            self.player.pending_start = None;
            self.cancel_audio();
        }
        self.assign_worker();
        self.emit_selection();
        self.prune_track_cache();
    }

    pub(crate) fn worker_update(&mut self, playback: Playback) {
        let Some(playback) = self.player.accept_worker(playback) else {
            return;
        };
        self.player.transport_error = None;
        self.update_discord();
        (self.emit)(AppUpdate::Playback(playback));
        self.emit_player();
    }

    pub(crate) fn worker_message(&mut self, message: crate::playback::Message) {
        use crate::playback::Message;
        let (command, token) = match message {
            Message::Download(download) => {
                self.download(download);
                return;
            }
            Message::Finished(token) => (
                PlaybackCommand::Finished {
                    playback_token: token,
                },
                token,
            ),
            Message::Started(token) => (
                PlaybackCommand::Started {
                    playback_token: token,
                },
                token,
            ),
            Message::Failed(token) => (
                PlaybackCommand::Failed {
                    playback_token: token,
                },
                token,
            ),
            Message::DeviceFailure(token) => {
                if self
                    .player
                    .assignment
                    .as_ref()
                    .is_none_or(|state| state.mode != PlaybackMode::Playing)
                {
                    return;
                }
                (
                    PlaybackCommand::PauseIfCurrent {
                        playback_token: token,
                    },
                    token,
                )
            }
        };
        if self
            .player
            .assignment
            .as_ref()
            .is_some_and(|state| state.playback_token == token && !state.waiting_for_check)
        {
            if matches!(command, PlaybackCommand::Started { .. }) {
                self.player.pending_start = Some(token);
            }
            self.player
                .commands
                .push_back(PendingPlayback::token_bound(command, token));
        }
    }

    pub(crate) fn seek_selected_command(
        &self,
        position: Duration,
    ) -> Option<crate::playback::Command> {
        if self.playlists.view.showing_detail()
            && self.player.assignment.as_ref().is_none_or(|state| {
                state.current_playlist_item_id != self.playlists.view.selected_item_id
            })
        {
            return None;
        }
        let expected_id = if self.playlists.view.showing_detail() {
            self.playlists
                .view
                .selected_item()
                .and_then(|item| item.audio_source_id)
        } else {
            self.library.selected
        };
        Some(crate::playback::Command::Seek {
            expected_id,
            playback_token: self
                .player
                .assignment
                .as_ref()
                .map_or(0, |state| state.playback_token),
            // UI time -> source time, the only conversion of this coordinate.
            position: scaled(
                position,
                speed_percent(self.player.playback.snapshot.parameters),
                100,
            ),
        })
    }

    pub(crate) fn seek_selected(&mut self, position: Duration) {
        if let Some(command) = self.seek_selected_command(position) {
            self.player_command(command);
        }
    }

    pub(crate) fn system_player_event(
        &mut self,
        event: &osu_radio_media_controls::Event,
        snapshot: &osu_radio_media_controls::Snapshot,
    ) {
        use osu_radio_media_controls::Event;
        let capabilities = snapshot.capabilities;
        let command = match *event {
            Event::Play if capabilities.play => PlaybackCommand::Play {
                audio_source_id: None,
            },
            Event::Pause if capabilities.pause => PlaybackCommand::Pause,
            Event::PlayPause => {
                let playing = if self.player.system_worker_current()
                    && self.player.playback.has_source
                    && self.player.playback.loading_audio_id.is_none()
                    && self.player.playback.error.is_none()
                {
                    self.player.playback.snapshot.state == PlayerState::Playing
                } else {
                    self.player
                        .assignment
                        .as_ref()
                        .is_some_and(|a| a.mode == PlaybackMode::Playing)
                };
                if playing && capabilities.pause {
                    PlaybackCommand::Pause
                } else if !playing && capabilities.play {
                    PlaybackCommand::Play {
                        audio_source_id: None,
                    }
                } else {
                    return;
                }
            }
            Event::SetShuffle(enabled) if capabilities.set_modes => {
                PlaybackCommand::SetShuffle { enabled }
            }
            Event::SetRepeat(repeat) if capabilities.set_modes => PlaybackCommand::SetRepeat {
                mode: repeat_from_media(repeat),
            },
            Event::Stop if capabilities.stop => PlaybackCommand::Stop,
            Event::Next if capabilities.next => PlaybackCommand::Next,
            Event::Previous if capabilities.previous => {
                self.previous();
                return;
            }
            Event::SeekAbsolute { launch, position } => {
                self.system_seek(launch, position, snapshot);
                return;
            }
            Event::SeekRelative {
                launch,
                offset_micros,
            } => {
                if !capabilities.seek || self.player.system_launch() != Some(launch) {
                    return;
                }
                let offset = Duration::from_micros(offset_micros.unsigned_abs());
                let position = if offset_micros < 0 {
                    snapshot.position.saturating_sub(offset)
                } else {
                    snapshot.position.saturating_add(offset)
                };
                if snapshot
                    .duration
                    .is_some_and(|duration| position > duration)
                {
                    if !capabilities.next {
                        return;
                    }
                    self.queue_playback(PlaybackCommand::Next);
                    if self.session.is_some()
                        && let Some(pending) = self.player.commands.back_mut()
                    {
                        pending.expected_token = Some(launch.playback_token);
                    }
                } else {
                    self.system_seek(launch, position, snapshot);
                }
                return;
            }
            _ => return,
        };
        self.queue_playback(command);
    }

    pub(crate) fn system_seek_command(
        &self,
        launch: osu_radio_media_controls::LaunchKey,
        position: Duration,
        snapshot: &osu_radio_media_controls::Snapshot,
    ) -> Option<crate::playback::Command> {
        if !snapshot.capabilities.seek || self.player.system_launch() != Some(launch) {
            return None;
        }
        Some(crate::playback::Command::Seek {
            expected_id: self
                .player
                .assignment
                .as_ref()
                .and_then(|a| a.current_audio_source_id),
            playback_token: launch.playback_token,
            position: snapshot
                .duration
                .map_or(position, |duration| position.min(duration)),
        })
    }

    fn system_seek(
        &mut self,
        launch: osu_radio_media_controls::LaunchKey,
        position: Duration,
        snapshot: &osu_radio_media_controls::Snapshot,
    ) {
        if let Some(command) = self.system_seek_command(launch, position, snapshot) {
            self.player_command(command);
        }
    }
}
