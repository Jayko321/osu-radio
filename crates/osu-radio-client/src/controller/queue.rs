//! Linear queue visibility, snapshot loading, and command orchestration.
use super::{AppUpdate, Completed, Controller};
use crate::{
    describe,
    models::QueueState,
    view_models::{
        QueueAction,
        queue::{PendingPlayback, QueueItem},
    },
};

impl Controller {
    pub(crate) fn emit_queue(&self) {
        (self.emit)(AppUpdate::Queue(self.upcoming.project_view(&self.tracks)));
    }

    pub(crate) fn set_queue_visible(&mut self, visible: bool) {
        self.upcoming.open = visible;
        if visible {
            self.refresh_queue();
        } else {
            self.upcoming.loading = false;
            self.media.close_queue_demand();
            self.upcoming.request = self.upcoming.request.wrapping_add(1);
            if let Some(task) = self.upcoming.task.take() {
                task.abort();
            }
            self.reconcile_media();
        }
    }

    pub(crate) fn refresh_queue(&mut self) {
        if !self.upcoming.open {
            return;
        }
        if let Some(task) = self.upcoming.task.take() {
            task.abort();
        }
        self.upcoming.request = self.upcoming.request.wrapping_add(1);
        let request = self.upcoming.request;
        let Some(api) = self.api() else {
            self.upcoming.loading = false;
            self.upcoming.message = "Connect to the server to view the queue.".into();
            self.emit_queue();
            return;
        };
        self.upcoming.loading = true;
        self.upcoming.message.clear();
        self.emit_queue();
        self.upcoming.task = Some(self.task(async move {
            Completed::Queue {
                request,
                result: api.queue().await.map_err(|error| describe(&error)),
            }
        }));
    }

    pub(crate) fn queue_loaded(&mut self, request: u64, result: Result<QueueState, String>) {
        if request != self.upcoming.request || !self.upcoming.open {
            return;
        }
        self.upcoming.task = None;
        self.upcoming.loading = false;
        match result {
            Ok(queue) => {
                if self
                    .player
                    .assignment
                    .as_ref()
                    .is_some_and(|state| state.revision > queue.revision)
                {
                    self.refresh_queue();
                    return;
                }
                self.upcoming.current_entry_id = queue.current_entry_id;
                self.upcoming.history_len = queue.history_len;
                self.upcoming.mode = queue.mode;
                self.upcoming.waiting_for_check = queue.waiting_for_check;
                self.upcoming.revision = queue.revision;
                self.upcoming.playback_token = queue.playback_token;
                let mut items = Vec::with_capacity(queue.entries.len());
                for entry in &queue.entries {
                    if let Some(audio_id) = entry.audio_source_id.filter(|id| *id >= 0) {
                        let overrides = self.track_overrides(audio_id, true);
                        self.tracks.ingest_queue_entry(entry, overrides);
                    }
                    items.push(QueueItem::from_entry(entry));
                }
                self.upcoming.entries = items;
                self.upcoming.message.clear();
                self.prune_track_cache();
            }
            Err(error) => {
                self.upcoming.message = error;
            }
        }
        self.reconcile_media();
        self.emit_queue();
    }

    pub(crate) fn set_queue_operation_status(&mut self, busy: bool, error: Option<String>) {
        self.upcoming.busy = busy;
        self.upcoming.operation_error = error;
        self.emit_queue();
    }

    pub(crate) fn queue_action(&mut self, action: QueueAction) {
        if action == QueueAction::Refresh {
            self.refresh_queue();
            return;
        }
        if self.session.is_none() {
            self.upcoming.operation_error =
                Some("Connect to the server to change the queue.".into());
        } else {
            self.upcoming.busy = true;
            self.upcoming.operation_error = None;
            self.player
                .commands
                .push_back(PendingPlayback::queue(action));
        }
        self.emit_queue();
    }
}
