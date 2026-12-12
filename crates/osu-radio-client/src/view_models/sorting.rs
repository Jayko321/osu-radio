use super::Track;
use super::track::preferred_text;
use super::track_cache::TrackCache;
#[cfg(test)]
use crate::controller::AppUpdate;
use crate::models::Playlist;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub enum TrackSort {
    #[default]
    TitleAsc,
    ArtistAsc,
    RecentlyPlayed,
    RecentlyListened,
}

impl TrackSort {
    pub(crate) fn key(
        self,
        title: &str,
        artist: &str,
        last_played_at_ms: Option<i64>,
        id: i64,
    ) -> (Reverse<Option<i64>>, String, String, i64) {
        let (first, second) = if self == Self::ArtistAsc {
            (artist, title)
        } else {
            (title, artist)
        };
        (
            Reverse(
                matches!(self, Self::RecentlyPlayed | Self::RecentlyListened)
                    .then_some(last_played_at_ms)
                    .flatten(),
            ),
            first.to_lowercase(),
            second.to_lowercase(),
            id,
        )
    }

    fn date(self, track: &Track) -> Option<i64> {
        match self {
            Self::RecentlyPlayed => track
                .difficulties
                .iter()
                .filter_map(|map| map.osu_last_played_at_ms)
                .max(),
            Self::RecentlyListened => track.last_played_at_ms,
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn sort_tracks(self, tracks: &mut [Track]) {
        tracks.sort_by_cached_key(|track| {
            self.key(
                &track.title,
                &track.artist,
                self.date(track),
                i64::from(track.audio_source_id),
            )
        });
    }

    pub(crate) fn sort_ids(self, ids: &mut [i32], cache: &TrackCache) {
        ids.sort_by_cached_key(|id| {
            cache.get(*id).map_or_else(
                || self.key("", "", None, i64::from(*id)),
                |track| {
                    self.key(
                        &track.title,
                        &track.artist,
                        self.date(track),
                        i64::from(*id),
                    )
                },
            )
        });
    }

    pub(crate) fn sort_playlist_items(self, playlist: &mut Playlist, cache: &TrackCache) {
        let preferences = cache.preferences();
        playlist.items.sort_by_cached_key(|item| {
            let title = preferred_text(
                item.title.as_deref(),
                item.title_unicode.as_deref(),
                preferences.use_unicode_titles,
                "Unknown title",
            );
            let artist = preferred_text(
                item.artist.as_deref(),
                item.artist_unicode.as_deref(),
                preferences.use_unicode_artists,
                "Unknown artist",
            );
            let date = match self {
                Self::RecentlyPlayed => item
                    .beatmap_id
                    .zip(item.beatmap_set_id)
                    .and(item.osu_last_played_at_ms),
                Self::RecentlyListened => item
                    .audio_source_id
                    .and_then(|audio_id| cache.last_played(audio_id))
                    .or(item.last_played_at_ms),
                _ => None,
            };
            self.key(&title, &artist, date, i64::from(item.id))
        });
    }
}

#[cfg(test)]
mod tests;
