//! Playlist presentation state and item projection against `TrackCache`.
use super::{Track, TrackCache, TrackSort};
#[cfg(test)]
use crate::controller::Controller;
use crate::models::{Playlist, PlaylistItem, PlaylistSummary, TrackDifficulty};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaylistAction {
    ShowLibrary,
    ShowPlaylists,
    Search(String),
    BeginCreate,
    BeginEdit(i32),
    SetEditorName(String),
    CancelEditor,
    SaveEditor,
    CompleteCoverPick {
        epoch: u64,
        png: Result<Option<Vec<u8>>, String>,
    },
    ResetEditorCover,
    RequestCover {
        id: i32,
        revision: i64,
    },
    RequestArtwork {
        id: i32,
        beatmap_id: i32,
    },
    Open,
    Close,
    Refresh,
    Create(String),
    Rename {
        id: i32,
        name: String,
    },
    Delete(i32),
    AddToQueue(i32),
    Select(Option<i32>),
    SelectItem(i32),
    Play {
        id: i32,
        start_item_id: Option<i32>,
    },
    TogglePlayback,
    OpenAdd,
    ChooseTarget(i32),
    ToggleDifficulty(i32),
    Add,
    RemoveItem(i32),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlaylistCandidate {
    pub beatmap_id: i32,
    pub name: String,
    pub checked: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[allow(clippy::struct_excessive_bools)] // Independent modal and request flags.
pub struct PlaylistsState {
    pub visible: bool,
    pub query: String,
    pub editor_open: bool,
    pub editor_id: Option<i32>,
    pub editor_name: String,
    pub editor_epoch: u64,
    #[serde(skip)]
    pub editor_cover_png: Option<Arc<Vec<u8>>>,
    pub editor_cover_reset: bool,
    pub open: bool,
    pub adding: bool,
    pub loading: bool,
    pub busy: bool,
    pub message: String,
    pub playlists: Vec<PlaylistSummary>,
    pub active_id: Option<i32>,
    pub active: Option<Arc<Playlist>>,
    pub selected_item_id: Option<i32>,
    pub target_id: Option<i32>,
    pub candidates: Vec<PlaylistCandidate>,
}

impl PlaylistsState {
    #[must_use]
    pub const fn showing_detail(&self) -> bool {
        self.visible && self.active_id.is_some()
    }

    #[must_use]
    pub fn filtered_playlists(&self) -> Vec<&PlaylistSummary> {
        let query = self.query.to_lowercase();
        self.playlists
            .iter()
            .filter(|playlist| playlist.name.to_lowercase().contains(&query))
            .collect()
    }

    #[must_use]
    pub fn selected_item(&self) -> Option<&PlaylistItem> {
        self.active
            .as_ref()?
            .items
            .iter()
            .find(|item| Some(item.id) == self.selected_item_id)
    }

    pub fn tracks(&self) -> Vec<Track> {
        self.active.as_ref().map_or_else(Vec::new, |playlist| {
            playlist
                .items
                .iter()
                .map(Track::from_playlist_item)
                .collect()
        })
    }

    pub(crate) fn open_editor(&mut self, id: Option<i32>, name: String) {
        self.editor_epoch = self.editor_epoch.wrapping_add(1);
        self.editor_open = true;
        self.editor_id = id;
        self.editor_name = name;
        self.editor_cover_png = None;
        self.editor_cover_reset = false;
        self.message.clear();
    }

    pub(crate) fn close_editor(&mut self) {
        self.editor_epoch = self.editor_epoch.wrapping_add(1);
        self.editor_open = false;
        self.editor_id = None;
        self.editor_name.clear();
        self.editor_cover_png = None;
        self.editor_cover_reset = false;
        self.message.clear();
    }

    pub(crate) fn complete_cover_pick(&mut self, epoch: u64, png: Result<Option<Vec<u8>>, String>) {
        const COVER_LIMIT: usize = 2 * 1024 * 1024;
        if epoch != self.editor_epoch || !self.editor_open {
            return;
        }
        match png {
            Ok(Some(bytes)) if bytes.len() <= COVER_LIMIT => {
                self.editor_epoch = self.editor_epoch.wrapping_add(1);
                self.editor_cover_png = Some(Arc::new(bytes));
                self.editor_cover_reset = false;
                self.message.clear();
            }
            Ok(Some(_)) => {
                self.message = "Playlist cover exceeds 2 MiB.".into();
            }
            Ok(None) => {}
            Err(error) => self.message = error,
        }
    }

    pub(crate) fn reset_editor_cover(&mut self) {
        if self.editor_open {
            self.editor_epoch = self.editor_epoch.wrapping_add(1);
            self.editor_cover_png = None;
            self.editor_cover_reset = true;
            self.message.clear();
        }
    }
}

impl Track {
    #[must_use]
    pub fn from_playlist_item(item: &PlaylistItem) -> Self {
        let mut track = Self::from(crate::models::LibraryTrack {
            audio_source_id: item.audio_source_id.unwrap_or(-1),
            last_played_at_ms: item.last_played_at_ms,
            volume_percent: item.volume_percent,
            mods: item.mods,
            title: item.title.clone(),
            title_unicode: item.title_unicode.clone(),
            artist: item.artist.clone(),
            artist_unicode: item.artist_unicode.clone(),
            cover_beatmap_id: item.cover_beatmap_id,
            difficulties: item
                .beatmap_id
                .zip(item.beatmap_set_id)
                .map(|(beatmap_id, beatmap_set_id)| TrackDifficulty {
                    osu_last_played_at_ms: item.osu_last_played_at_ms,
                    beatmap_id,
                    beatmap_set_id,
                    beatmap_set_online_id: None,
                    difficulty_name: item.difficulty_name.clone(),
                    set_has_multiple_audio_sources: true,
                })
                .into_iter()
                .collect(),
        });
        let difficulty = item
            .difficulty_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("Unknown difficulty");
        track.subtitle_suffix = format!(
            " | {difficulty}{}",
            if item.audio_source_id.is_none() {
                " · Unavailable"
            } else {
                ""
            }
        );
        track.apply_name_preferences(crate::TrackNamePreferences::default());
        track
    }
}

/// Projects a single `PlaylistItem` onto a `PlaylistTrack` using canonical per-audio state from `cache`
/// while preserving item-specific difficulty/title/unavailable captions.
pub(crate) fn project_playlist_item(item: &PlaylistItem, cache: &TrackCache) -> PlaylistTrack {
    let mut track = Track::from_playlist_item(item);
    track.apply_name_preferences(cache.preferences());
    if let Some(audio_id) = item.audio_source_id
        && let Some(cached) = cache.get(audio_id)
    {
        track.duration = cached.duration;
        track.last_played_at_ms = cached.last_played_at_ms;
        track.volume_percent = cached.volume_percent;
        track.mods = cached.mods;
        if track.cover_beatmap_id.is_none() {
            track.cover_beatmap_id = cached.cover_beatmap_id;
        }
    }
    PlaylistTrack {
        item_id: item.id,
        track,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistTrack {
    pub item_id: i32,
    pub track: Track,
}

impl std::ops::Deref for PlaylistTrack {
    type Target = Track;
    fn deref(&self) -> &Track {
        &self.track
    }
}

impl std::ops::DerefMut for PlaylistTrack {
    fn deref_mut(&mut self) -> &mut Track {
        &mut self.track
    }
}

#[derive(Default)]
pub struct PlaylistsViewModel {
    pub(crate) view: PlaylistsState,
    pub(crate) list_epoch: u64,
    pub(crate) detail_epoch: u64,
    pub(crate) refresh_pending: bool,
    pub(crate) candidates_epoch: u64,
    pub(crate) images: HashSet<PlaylistImage>,
    pub(crate) pending_images: VecDeque<PlaylistImage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PlaylistImage {
    Custom { id: i32, revision: i64 },
    Automatic { id: i32, beatmap_id: i32 },
}

pub(crate) enum PlaylistEvent {
    Image {
        request: PlaylistImage,
        result: Result<Option<Vec<u8>>, String>,
    },
    EditorSaved {
        epoch: u64,
        saved: Option<PlaylistSummary>,
        result: Result<PlaylistSummary, String>,
    },
    List {
        epoch: u64,
        result: Result<Vec<PlaylistSummary>, String>,
    },
    Detail {
        epoch: u64,
        id: i32,
        result: Result<Playlist, String>,
    },
    Candidates {
        epoch: u64,
        result: Result<Track, String>,
    },
    Mutation(Result<Mutation, String>),
}

pub(crate) enum Mutation {
    Created(PlaylistSummary),
    Renamed(PlaylistSummary),
    Deleted(i32),
    Items(Playlist),
    Removed { playlist_id: i32, item_id: i32 },
}

#[cfg(test)]
mod tests;

impl PlaylistsViewModel {
    #[must_use]
    pub const fn state(&self) -> &PlaylistsState {
        &self.view
    }

    #[must_use]
    pub(crate) fn contains_audio(&self, audio_id: i32) -> bool {
        self.view.active.as_ref().is_some_and(|playlist| {
            playlist
                .items
                .iter()
                .any(|item| item.audio_source_id == Some(audio_id))
        })
    }

    #[must_use]
    pub(crate) fn project_tracks(&self, cache: &TrackCache) -> Vec<PlaylistTrack> {
        self.view.active.as_ref().map_or_else(Vec::new, |playlist| {
            playlist
                .items
                .iter()
                .map(|item| project_playlist_item(item, cache))
                .collect()
        })
    }

    #[must_use]
    pub(crate) fn project_items_with_audio(
        &self,
        audio_id: i32,
        cache: &TrackCache,
    ) -> Vec<PlaylistTrack> {
        self.view.active.as_ref().map_or_else(Vec::new, |playlist| {
            playlist
                .items
                .iter()
                .filter(|item| item.audio_source_id == Some(audio_id))
                .map(|item| project_playlist_item(item, cache))
                .collect()
        })
    }

    #[must_use]
    pub(crate) fn selected_track(&self, cache: &TrackCache) -> Option<Track> {
        self.view
            .selected_item()
            .map(|item| project_playlist_item(item, cache).track)
    }

    pub(crate) fn begin_playlist_editor(&mut self, id: Option<i32>) {
        if self.view.busy {
            return;
        }
        let name = match id {
            Some(id) => {
                let Some(playlist) = self
                    .view
                    .playlists
                    .iter()
                    .find(|playlist| playlist.id == id)
                else {
                    return;
                };
                playlist.name.clone()
            }
            None => String::new(),
        };
        self.view.open_editor(id, name);
    }

    pub(crate) fn close_playlist_editor(&mut self) {
        self.view.close_editor();
    }

    pub(crate) fn install_playlist_summary(&mut self, summary: PlaylistSummary) {
        if let Some(active) = self
            .view
            .active
            .as_mut()
            .filter(|active| active.id == summary.id)
        {
            Arc::make_mut(active).name.clone_from(&summary.name);
        }
        if let Some(row) = self
            .view
            .playlists
            .iter_mut()
            .find(|row| row.id == summary.id)
        {
            *row = summary;
        } else {
            self.view.playlists.push(summary);
        }
    }

    pub(crate) fn install_candidates(&mut self, track: &Track) {
        self.view.candidates = track
            .difficulties
            .iter()
            .cloned()
            .map(|difficulty| PlaylistCandidate {
                beatmap_id: difficulty.beatmap_id,
                name: difficulty
                    .difficulty_name
                    .unwrap_or_else(|| "Unknown difficulty".into()),
                checked: true,
            })
            .collect();
    }

    pub(crate) fn playlist_image_current(&self, request: PlaylistImage) -> bool {
        self.view.playlists.iter().any(|playlist| match request {
            PlaylistImage::Custom { id, revision } => {
                playlist.id == id && playlist.custom_cover_revision == Some(revision)
            }
            PlaylistImage::Automatic { id, beatmap_id } => {
                playlist.id == id && playlist.cover_beatmap_id == Some(beatmap_id)
            }
        })
    }

    pub(crate) fn request_playlist_image(&mut self, request: PlaylistImage) {
        if self.playlist_image_current(request)
            && !self.images.contains(&request)
            && !self.pending_images.contains(&request)
        {
            self.pending_images.push_back(request);
        }
    }

    pub(crate) const fn set_visible(&mut self, visible: bool) -> bool {
        if self.view.visible == visible {
            return false;
        }
        self.view.visible = visible;
        true
    }

    pub(crate) fn clear_detail(&mut self, id: Option<i32>) {
        if id.is_some() {
            self.view.visible = true;
        }
        self.detail_epoch = self.detail_epoch.wrapping_add(1);
        self.view.active_id = id;
        self.view.active = None;
        self.view.selected_item_id = None;
        self.view.open = false;
    }

    pub(crate) fn replace_detail(
        &mut self,
        playlist: Playlist,
        sort: TrackSort,
        cache: &TrackCache,
    ) {
        let selected = self.view.selected_item_id;
        self.view.active = Some(Arc::new(playlist));
        self.reorder(sort, cache);
        self.view.selected_item_id = self.view.active.as_ref().and_then(|active| {
            selected
                .filter(|id| active.items.iter().any(|item| item.id == *id))
                .or_else(|| active.items.first().map(|item| item.id))
        });
    }

    pub(crate) fn reorder(&mut self, sort: TrackSort, cache: &TrackCache) {
        if let Some(playlist) = &mut self.view.active {
            sort.sort_playlist_items(Arc::make_mut(playlist), cache);
        }
    }

    pub(crate) fn select_item(&mut self, id: i32) -> bool {
        if !self.view.showing_detail()
            || !self
                .view
                .active
                .as_ref()
                .is_some_and(|playlist| playlist.items.iter().any(|item| item.id == id))
        {
            return false;
        }
        self.view.selected_item_id = Some(id);
        true
    }
}
