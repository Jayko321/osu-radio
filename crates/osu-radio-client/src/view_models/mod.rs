//! Toolkit-free presentation state and domain models.
pub(crate) mod folders;
pub(crate) mod library;
pub(crate) mod mods;
pub(crate) mod player;
pub(crate) mod playlists;
pub(crate) mod queue;
pub(crate) mod settings;
mod sorting;
mod track;
pub(crate) mod track_cache;
pub(crate) mod volume;

pub use folders::{FolderAction, FolderSelection, FolderSelectionRow, FolderSelectionViewModel};
pub use library::LibraryViewModel;
pub use mods::{AudioModsState, ModsAction, ModsEdit, ModsEditTarget};
pub use player::{PlayerPresentation, PlayerViewModel};
pub use playlists::{
    PlaylistAction, PlaylistCandidate, PlaylistTrack, PlaylistsState, PlaylistsViewModel,
};
pub use queue::{QueueAction, QueueRow, QueueView, QueueViewModel};
pub use settings::{SettingsGroup, SettingsPreferences, SettingsViewModel};
pub use sorting::TrackSort;
pub use track::{Track, TrackMetadata, TrackNamePreferences, selection_after_refresh};
pub(crate) use track_cache::TrackCache;
pub use volume::AudioSettingsState;
