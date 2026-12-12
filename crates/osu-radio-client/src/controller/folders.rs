//! Linear folder-selection discovery/import wizard orchestration.
use super::{AppUpdate, Completed, Controller};
use crate::{
    DiscoverFolders, DiscoveryDepth, FolderDiscoveryEvent, Loading, OsuFolder, describe,
    view_models::{
        FolderAction, FolderSelection,
        folders::{FolderEvent, Scan},
    },
};
use std::path::PathBuf;

impl Controller {
    pub(crate) fn emit_selection_state(&self) {
        (self.emit)(AppUpdate::FolderSelection(
            self.folder_selection.state.clone(),
        ));
    }

    pub(crate) fn cancel_selection(&mut self) {
        self.folder_selection.cancel();
    }

    #[cfg(test)]
    pub(crate) fn merge_candidate(
        &mut self,
        kind: String,
        root_path: String,
        marker_path: String,
        registered_id: Option<i32>,
    ) {
        self.folder_selection
            .merge_candidate(kind, root_path, marker_path, registered_id);
    }

    pub(crate) fn open_selection(&mut self) {
        if self.session.is_none() || self.folder_selection.state.open {
            return;
        }
        self.folder_selection.cancel();
        self.folder_selection.state = FolderSelection {
            open: true,
            ..Default::default()
        };
        self.reconcile_selection();
        self.discover_selection(DiscoverFolders::default(), false);
    }

    pub(crate) fn close_selection(&mut self) {
        if self.folder_selection.state.applying {
            return;
        }
        self.folder_selection.cancel();
        self.folder_selection.state = FolderSelection::default();
        self.emit_selection_state();
    }

    pub(crate) fn reconcile_selection(&mut self) {
        if !self.folder_selection.state.open {
            return;
        }
        for folder in self.settings.folders.clone() {
            if let Some(row) = self
                .folder_selection
                .state
                .rows
                .iter_mut()
                .find(|row| row.registered_id == Some(folder.id))
            {
                if row.pending == Some(FolderAction::Add) {
                    row.pending = None;
                }
            } else {
                self.folder_selection.merge_candidate(
                    folder.kind,
                    folder.root_path,
                    folder.marker_path,
                    Some(folder.id),
                );
            }
        }
        self.emit_selection_state();
    }

    pub(crate) fn discover_selection(&mut self, request: DiscoverFolders, scoped: bool) {
        let Some(api) = self.api() else {
            return;
        };
        self.folder_selection.scan = self.folder_selection.scan.wrapping_add(1);
        let scan = self.folder_selection.scan;
        let epoch = self.folder_selection.epoch;
        let sender = self.folder_sender.clone();
        let task = self.task(async move {
            let result = api
                .discover_osu_folders(&request, |event| {
                    let _ = sender.send(FolderEvent::Candidate { epoch, scan, event });
                })
                .await
                .map_err(|error| describe(&error));
            // Preserve channel ordering: all candidates must arrive before completion.
            let _ = sender.send(FolderEvent::Discovered {
                epoch,
                scan,
                result,
            });
            Completed::Cancelled
        });
        self.folder_selection.scans.insert(
            scan,
            Scan {
                task,
                scoped,
                markers: Vec::new(),
            },
        );
        self.folder_selection.state.discovering = true;
        self.emit_selection_state();
    }

    pub(crate) fn browse_selection(&mut self) {
        let state = &mut self.folder_selection.state;
        if !state.open || state.applying || state.picking {
            return;
        }
        state.picking = true;
        self.emit_selection_state();
        (self.emit)(AppUpdate::FolderSelectionPickerRequested(
            self.folder_selection.epoch,
        ));
    }

    pub(crate) fn selection_picked(&mut self, epoch: u64, path: Option<PathBuf>) {
        if epoch != self.folder_selection.epoch
            || !self.folder_selection.state.open
            || !self.folder_selection.state.picking
        {
            return;
        }
        self.folder_selection.state.picking = false;
        if let Some(path) = path {
            self.folder_selection.state.message.clear();
            self.discover_selection(
                DiscoverFolders {
                    roots: vec![path],
                    depth: DiscoveryDepth::Known,
                },
                true,
            );
        } else {
            self.emit_selection_state();
        }
    }

    pub(crate) fn toggle_selection(&mut self, path: &str) {
        if self.folder_selection.stage(path, false) {
            self.emit_selection_state();
        }
    }

    pub(crate) fn refresh_selection(&mut self, path: &str) {
        if self.folder_selection.stage(path, true) {
            self.emit_selection_state();
        }
    }

    pub(crate) fn retry_count(&mut self, path: &str) {
        if self.folder_selection.retry_count(path) {
            self.emit_selection_state();
        }
    }

    pub(crate) fn start_counts(&mut self) {
        let Some(api) = self.api() else {
            return;
        };
        while self.folder_selection.state.open && self.folder_selection.counts.len() < 2 {
            let Some(path) = self.folder_selection.queue.pop_front() else {
                break;
            };
            let api = api.clone();
            let epoch = self.folder_selection.epoch;
            let key = path.clone();
            let task = self.task(async move {
                Completed::FolderSelection(FolderEvent::Count {
                    epoch,
                    path: path.clone(),
                    result: api
                        .osu_folder_metadata(&path)
                        .await
                        .map(|metadata| metadata.beatmap_count)
                        .map_err(|error| describe(&error)),
                })
            });
            self.folder_selection.counts.insert(key, task);
        }
    }

    pub(crate) fn apply_selection(&mut self) {
        if !self.folder_selection.state.open
            || self.folder_selection.state.applying
            || self.folder_selection.state.picking
        {
            return;
        }
        let Some(api) = self.api() else {
            return;
        };
        let mut actions: Vec<_> = self
            .folder_selection
            .state
            .rows
            .iter()
            .filter_map(|row| {
                row.pending
                    .map(|action| (action, row.marker_path.clone(), row.registered_id))
            })
            .collect();
        actions.sort_by_key(|(action, _, _)| *action == FolderAction::Remove);
        self.folder_selection.changed = false;
        self.folder_selection.state.applying = true;
        self.folder_selection.state.message.clear();
        self.emit_selection_state();
        let epoch = self.folder_selection.epoch;
        let sender = self.folder_sender.clone();
        self.task(async move {
            for (action, path, id) in actions {
                let result = match (action, id) {
                    (FolderAction::Add, _) => api.import_osu_folder(&path).await.map(Some),
                    (FolderAction::Refresh, Some(id)) => {
                        api.reimport_osu_folder(id).await.map(Some)
                    }
                    (FolderAction::Remove, Some(id)) => {
                        api.remove_osu_folder(id).await.map(|()| None)
                    }
                    (FolderAction::Refresh | FolderAction::Remove, None) => Err(
                        crate::ApiError::Protocol("Missing registered folder ID.".into()),
                    ),
                }
                .map_err(|error| describe(&error));
                let _ = sender.send(FolderEvent::Applied {
                    epoch,
                    path,
                    result,
                });
            }
            let _ = sender.send(FolderEvent::ApplyDone { epoch });
            Completed::Cancelled
        });
    }

    fn selection_applied(&mut self, path: &str, result: Result<Option<OsuFolder>, String>) {
        if let Some(row) = self
            .folder_selection
            .state
            .rows
            .iter_mut()
            .find(|row| row.marker_path == path)
        {
            match result {
                Ok(folder) => {
                    self.folder_selection.changed = true;
                    row.pending = None;
                    row.error = None;
                    if let Some(folder) = folder {
                        row.registered_id = Some(folder.id);
                        self.settings.upsert_folder(folder);
                    } else {
                        let id = row.registered_id.take();
                        self.settings.folders.retain(|folder| Some(folder.id) != id);
                    }
                    (self.emit)(AppUpdate::FoldersReplaced(self.settings.folders.clone()));
                }
                Err(error) => row.error = Some(error),
            }
        }
    }

    pub(crate) fn selection_event(&mut self, event: FolderEvent) {
        if event.epoch() != self.folder_selection.epoch || !self.folder_selection.state.open {
            return;
        }
        match event {
            FolderEvent::Candidate {
                scan,
                event:
                    FolderDiscoveryEvent::Candidate {
                        kind,
                        root_path,
                        marker_path,
                        registered_id,
                    },
                ..
            } => {
                let Some(scan) = self.folder_selection.scans.get_mut(&scan) else {
                    return;
                };
                if !scan.markers.contains(&marker_path) {
                    scan.markers.push(marker_path.clone());
                }
                // Discovery's registration snapshot can predate an Apply removal.
                let registered_id = registered_id
                    .filter(|id| self.settings.folders.iter().any(|folder| folder.id == *id));
                self.folder_selection
                    .merge_candidate(kind, root_path, marker_path, registered_id);
            }
            FolderEvent::Candidate { .. } => return,
            FolderEvent::Discovered { scan, result, .. } => {
                let Some(scan) = self.folder_selection.scans.remove(&scan) else {
                    return;
                };
                self.folder_selection.state.discovering = !self.folder_selection.scans.is_empty();
                match result {
                    Err(error) => self.folder_selection.state.message = error,
                    Ok(()) if scan.scoped => {
                        self.folder_selection.state.message = match scan.markers.len() {
                            0 => "No osu! installation found in the selected folder.".into(),
                            1 => {
                                if !self.folder_selection.state.applying
                                    && let Some(row) =
                                        self.folder_selection.state.rows.iter_mut().find(|row| {
                                            Some(&row.marker_path) == scan.markers.first()
                                                && row.registered_id.is_none()
                                        })
                                {
                                    row.pending = Some(FolderAction::Add);
                                    row.error = None;
                                }
                                String::new()
                            }
                            _ => "Multiple installations found. Select each folder to add.".into(),
                        };
                    }
                    Ok(()) => {}
                }
            }
            FolderEvent::Count { path, result, .. } => {
                self.folder_selection.counts.remove(&path);
                if let Some(row) = self
                    .folder_selection
                    .state
                    .rows
                    .iter_mut()
                    .find(|row| row.marker_path == path)
                {
                    row.count = match result {
                        Ok(count) => Loading::Ready(count),
                        Err(error) => Loading::Failed(error),
                    };
                }
            }
            FolderEvent::Applied { path, result, .. } => {
                self.selection_applied(&path, result);
            }
            FolderEvent::ApplyDone { .. } => {
                self.folder_selection.state.applying = false;
                if self.folder_selection.changed {
                    self.refresh_folders();
                    self.refresh_library();
                    self.refresh_playlist_views();
                }
                if self
                    .folder_selection
                    .state
                    .rows
                    .iter()
                    .all(|row| row.pending.is_none())
                {
                    self.close_selection();
                    return;
                }
                self.folder_selection.state.message = "Some changes failed. Successful changes are saved; Apply retries the remaining rows.".into();
            }
        }
        self.emit_selection_state();
    }
}
