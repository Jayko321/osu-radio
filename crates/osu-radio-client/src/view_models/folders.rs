//! Temporary discovery/import wizard state, independent of long-lived `SettingsViewModel`.
#[cfg(test)]
use crate::controller::Controller;
use crate::{Loading, OsuFolder, models::FolderDiscoveryEvent};
use std::collections::{HashMap, VecDeque};
use tokio::task::AbortHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderAction {
    Add,
    Remove,
    Refresh,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderSelectionRow {
    pub kind: String,
    pub root_path: String,
    pub marker_path: String,
    pub registered_id: Option<i32>,
    pub pending: Option<FolderAction>,
    pub count: Loading<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct FolderSelection {
    pub open: bool,
    pub applying: bool,
    pub discovering: bool,
    pub picking: bool,
    pub rows: Vec<FolderSelectionRow>,
    pub message: String,
}

#[derive(Default)]
pub struct FolderSelectionViewModel {
    pub(crate) state: FolderSelection,
    pub(crate) epoch: u64,
    pub(crate) scan: u64,
    pub(crate) scans: HashMap<u64, Scan>,
    pub(crate) queue: VecDeque<String>,
    pub(crate) counts: HashMap<String, AbortHandle>,
    pub(crate) changed: bool,
}

impl FolderSelectionViewModel {
    #[must_use]
    pub const fn state(&self) -> &FolderSelection {
        &self.state
    }

    pub(crate) fn cancel(&mut self) {
        for scan in self.scans.drain().map(|(_, scan)| scan) {
            scan.task.abort();
        }
        for task in self.counts.drain().map(|(_, task)| task) {
            task.abort();
        }
        self.queue.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub(crate) fn merge_candidate(
        &mut self,
        kind: String,
        root_path: String,
        marker_path: String,
        registered_id: Option<i32>,
    ) {
        if let Some(row) = self.state.rows.iter_mut().find(|row| {
            row.marker_path == marker_path
                || registered_id.is_some() && row.registered_id == registered_id
        }) {
            // The server resolves aliases. Replace the seeded marker and restart its preview once.
            if row.marker_path != marker_path {
                if let Some(task) = self.counts.remove(&row.marker_path) {
                    task.abort();
                }
                self.queue.retain(|path| *path != row.marker_path);
                row.marker_path.clone_from(&marker_path);
                row.root_path = root_path;
                row.count = Loading::Pending;
                self.queue.push_back(marker_path);
            }
            if registered_id.is_some() {
                row.registered_id = registered_id;
                if row.pending == Some(FolderAction::Add) {
                    row.pending = None;
                }
            }
            return;
        }
        self.queue.push_back(marker_path.clone());
        self.state.rows.push(FolderSelectionRow {
            kind,
            root_path,
            marker_path,
            registered_id,
            pending: None,
            count: Loading::Pending,
            error: None,
        });
    }

    pub(crate) fn stage(&mut self, path: &str, refresh: bool) -> bool {
        if !self.state.open || self.state.applying {
            return false;
        }
        let Some(row) = self
            .state
            .rows
            .iter_mut()
            .find(|row| row.marker_path == path)
        else {
            return false;
        };
        let action = if row.registered_id.is_some() {
            if refresh {
                FolderAction::Refresh
            } else {
                FolderAction::Remove
            }
        } else if refresh {
            return false;
        } else {
            FolderAction::Add
        };
        row.pending = if row.pending == Some(action) {
            None
        } else {
            Some(action)
        };
        row.error = None;
        true
    }

    pub(crate) fn retry_count(&mut self, path: &str) -> bool {
        if !self.state.open || self.state.applying {
            return false;
        }
        let Some(row) = self
            .state
            .rows
            .iter_mut()
            .find(|row| row.marker_path == path && matches!(row.count, Loading::Failed(_)))
        else {
            return false;
        };
        row.count = Loading::Pending;
        self.queue.push_back(path.into());
        true
    }
}

pub(crate) struct Scan {
    pub(crate) task: AbortHandle,
    pub(crate) scoped: bool,
    pub(crate) markers: Vec<String>,
}

pub(crate) enum FolderEvent {
    Candidate {
        epoch: u64,
        scan: u64,
        event: FolderDiscoveryEvent,
    },
    Discovered {
        epoch: u64,
        scan: u64,
        result: Result<(), String>,
    },
    Count {
        epoch: u64,
        path: String,
        result: Result<u64, String>,
    },
    Applied {
        epoch: u64,
        path: String,
        result: Result<Option<OsuFolder>, String>,
    },
    ApplyDone {
        epoch: u64,
    },
}

impl FolderEvent {
    pub(crate) const fn epoch(&self) -> u64 {
        match self {
            Self::Candidate { epoch, .. }
            | Self::Discovered { epoch, .. }
            | Self::Count { epoch, .. }
            | Self::Applied { epoch, .. }
            | Self::ApplyDone { epoch } => *epoch,
        }
    }
}

#[cfg(test)]
#[path = "folders_tests.rs"]
mod tests;
