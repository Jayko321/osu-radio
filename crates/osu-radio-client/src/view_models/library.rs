//! Library presentation state and request/selection transitions (stores audio source IDs only).
use super::track::selection_id_after_refresh;
use super::{Track, TrackCache, TrackSort};
use crate::controller::{OperationStatus, SettingsRetry, failure};
use std::{collections::HashMap, time::Duration};
use tokio::{task::AbortHandle, time::Instant};

pub struct LibraryViewModel {
    pub(crate) track_ids: Vec<i32>,
    pub(crate) indices: HashMap<i32, usize>,
    pub(crate) selected: Option<i32>,
    pub(crate) status: OperationStatus,
    pub(crate) query: String,
    pub(crate) request: u64,
    pub(crate) task: Option<AbortHandle>,
    pub(crate) deadline: Option<Instant>,
    pub(crate) invalidation_pending: bool,
}

impl Default for LibraryViewModel {
    fn default() -> Self {
        Self {
            track_ids: Vec::new(),
            indices: HashMap::new(),
            selected: None,
            status: OperationStatus::default(),
            query: String::new(),
            request: 0,
            task: None,
            deadline: None,
            invalidation_pending: true,
        }
    }
}

impl LibraryViewModel {
    #[must_use]
    pub fn track_ids(&self) -> &[i32] {
        &self.track_ids
    }

    #[must_use]
    pub const fn selected_id(&self) -> Option<i32> {
        self.selected
    }

    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    #[must_use]
    pub const fn status(&self) -> &OperationStatus {
        &self.status
    }

    #[must_use]
    pub(crate) fn contains(&self, audio_id: i32) -> bool {
        self.indices.contains_key(&audio_id)
    }

    #[must_use]
    pub(crate) fn project_tracks(&self, cache: &TrackCache) -> Vec<Track> {
        self.track_ids
            .iter()
            .filter_map(|id| cache.get(*id).cloned())
            .collect()
    }

    pub(crate) fn search(&mut self, query: String) -> bool {
        if self.query == query {
            return false;
        }
        self.query = query;
        true
    }

    pub(crate) fn begin_load(&mut self, delay: Duration, invalidate: bool) -> (u64, bool) {
        self.invalidation_pending |= invalidate;
        self.deadline = Instant::now().checked_add(delay);
        self.request = self.request.wrapping_add(1);
        if let Some(task) = self.task.take() {
            task.abort();
        }
        (self.request, self.invalidation_pending)
    }

    pub(crate) fn accepts(&mut self, request: u64) -> bool {
        if request != self.request {
            return false;
        }
        self.task = None;
        self.status = OperationStatus::default();
        true
    }

    pub(crate) const fn select(&mut self, id: Option<i32>, available: bool) -> bool {
        if id.is_some() && !available {
            return false;
        }
        self.selected = id;
        true
    }

    pub(crate) fn replace(
        &mut self,
        mut ids: Vec<i32>,
        current_id: Option<i32>,
        sort: TrackSort,
        cache: &TrackCache,
    ) {
        sort.sort_ids(&mut ids, cache);
        if self.selected != current_id || self.selected.is_none() {
            self.selected = selection_id_after_refresh(&ids, self.selected);
        }
        self.track_ids = ids;
        self.reindex();
        if self.track_ids.is_empty() {
            self.status.message = if self.query.trim().is_empty() {
                "No songs yet. Import an osu! folder to populate your library."
            } else {
                "Nothing found."
            }
            .into();
        }
    }

    pub(crate) fn reindex(&mut self) {
        self.indices = self
            .track_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, index))
            .collect();
    }

    pub(crate) fn reorder(&mut self, sort: TrackSort, cache: &TrackCache) {
        sort.sort_ids(&mut self.track_ids, cache);
        self.reindex();
    }

    pub(crate) fn connection_pending(&mut self) {
        self.status = OperationStatus {
            loading: true,
            message: "Connecting…".into(),
            ..Default::default()
        };
    }

    pub(crate) const fn connection_finished(&mut self) {
        self.status.loading = false;
    }

    pub(crate) fn connection_failed(&mut self, error: String) {
        self.status = failure(error, SettingsRetry::Load);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::tests::track;

    #[tokio::test]
    async fn new_load_cancels_old_work_and_stale_completion_preserves_current_status() {
        let mut library = LibraryViewModel::default();
        let old = tokio::spawn(std::future::pending::<()>());
        library.task = Some(old.abort_handle());
        library.request = u64::MAX;
        library.connection_pending();
        assert!(library.status().loading);
        assert_eq!(library.status().message, "Connecting…");
        let before = Instant::now();
        assert_eq!(library.begin_load(Duration::from_secs(1), false), (0, true));
        assert!(library.deadline.unwrap() >= before.checked_add(Duration::from_secs(1)).unwrap());
        assert!(
            library.deadline.unwrap()
                <= Instant::now().checked_add(Duration::from_secs(1)).unwrap()
        );
        assert!(old.await.unwrap_err().is_cancelled());
        assert!(!library.accepts(u64::MAX));
        assert!(
            library.status().loading,
            "stale completion cannot clear current status"
        );
        assert!(library.accepts(0));
        assert!(!library.status().loading);
        assert!(library.status().message.is_empty());
        library.invalidation_pending = false;
        assert_eq!(library.begin_load(Duration::ZERO, false), (1, false));
        assert_eq!(library.begin_load(Duration::ZERO, true), (2, true));
        assert_eq!(library.begin_load(Duration::ZERO, false), (3, true));
        library.connection_failed("offline".into());
        assert!(!library.status().loading);
        assert_eq!(library.status().message, "offline");
        assert_eq!(library.status().retry, Some(SettingsRetry::Load));
        library.connection_pending();
        library.connection_finished();
        assert!(!library.status().loading);
        assert!(library.status().retry.is_none());
    }

    #[test]
    fn refresh_preserves_current_selection_outside_results_and_rejects_unavailable_selection() {
        let mut cache = TrackCache::default();
        cache.insert_for_test(track(7));
        cache.insert_for_test(track(8));
        let mut library = LibraryViewModel::default();
        library.replace(vec![7, 8], None, TrackSort::TitleAsc, &cache);
        assert_eq!(library.track_ids().len(), 2);
        assert_eq!(library.selected_id(), Some(7));
        assert!(!library.select(Some(99), false));
        assert_eq!(library.selected_id(), Some(7));
        assert!(library.select(Some(8), true));
        library.replace(vec![7], Some(8), TrackSort::TitleAsc, &cache);
        assert_eq!(library.selected_id(), Some(8));
        library.replace(vec![7], None, TrackSort::TitleAsc, &cache);
        assert_eq!(library.selected_id(), Some(7));
        assert!(library.select(None, false));
        assert_eq!(library.selected_id(), None);
        library.replace(Vec::new(), None, TrackSort::TitleAsc, &cache);
        assert_eq!(library.selected_id(), None);
        assert_eq!(
            library.status().message,
            "No songs yet. Import an osu! folder to populate your library."
        );
        assert!(library.search(" 曲 ".into()));
        assert!(!library.search(" 曲 ".into()));
        assert_eq!(library.query(), " 曲 ");
        library.replace(Vec::new(), None, TrackSort::TitleAsc, &cache);
        assert_eq!(library.status().message, "Nothing found.");
        assert!(library.search(" \t ".into()));
        library.replace(Vec::new(), None, TrackSort::TitleAsc, &cache);
        assert_eq!(
            library.status().message,
            "No songs yet. Import an osu! folder to populate your library."
        );
    }

    #[test]
    fn history_only_moves_forward_and_updates_skip_unrelated_and_unavailable_rows() {
        let mut cache = TrackCache::default();
        let mut library = LibraryViewModel::default();
        cache.remember_dates(vec![(7, 20), (7, 10), (-1, 99)]);
        cache.upsert_library_track(
            track(7),
            crate::view_models::track_cache::TrackOverrides::default(),
        );
        cache.upsert_library_track(
            track(8),
            crate::view_models::track_cache::TrackOverrides::default(),
        );
        library.replace(vec![7, 8], None, TrackSort::TitleAsc, &cache);
        assert_eq!(
            library
                .project_tracks(&cache)
                .iter()
                .map(|r| r.last_played_at_ms)
                .collect::<Vec<_>>(),
            [Some(20), None]
        );
        assert!(cache.remember_dates(vec![(7, 15), (8, 30)]));
        assert!(!cache.remember_dates(vec![(7, 15), (8, 30)]));
        let before = library.project_tracks(&cache);
        cache.set_duration(7, None);
        cache.set_volume(7, Some(0));
        let projected = library.project_tracks(&cache);
        assert_eq!(projected.first().unwrap().duration, None);
        assert_eq!(projected.first().unwrap().volume_percent, Some(0));
        assert_eq!(projected.get(1..), before.get(1..));
        cache.set_duration(7, Some(Duration::ZERO));
        cache.set_volume(7, None);
        let projected = library.project_tracks(&cache);
        assert_eq!(projected.first().unwrap().duration, Some(Duration::ZERO));
        assert_eq!(projected.first().unwrap().volume_percent, None);
    }
}
