use std::collections::HashMap;

use anyhow::{Context, Result};
use sea_orm::{EntityTrait, Set, sea_query::OnConflict};

use crate::{entities::listening_history, model::SourceType};

pub struct ListeningHistoryRepository<'a> {
    pub(crate) connection: sea_orm::DatabaseExecutor<'a>,
}

impl ListeningHistoryRepository<'_> {
    /// Caller holds the singleton writer lock for the complete queue transaction.
    pub async fn record_started(
        &self,
        source: &SourceType,
        playback_token: u64,
        last_played_at_ms: i64,
    ) -> Result<bool> {
        let playback_token =
            i64::try_from(playback_token).context("Playback token exceeds BIGINT")?;
        if listening_history::Entity::find_by_id((
            source.kind().to_owned(),
            source.location().to_owned(),
        ))
        .one(&self.connection)
        .await?
        .is_some_and(|row| row.playback_token == playback_token)
        {
            return Ok(false);
        }
        listening_history::Entity::insert(listening_history::ActiveModel {
            audio_kind: Set(source.kind().to_owned()),
            source_location: Set(source.location().to_owned()),
            last_played_at_ms: Set(last_played_at_ms),
            playback_token: Set(playback_token),
        })
        .on_conflict(
            OnConflict::columns([
                listening_history::Column::AudioKind,
                listening_history::Column::SourceLocation,
            ])
            .update_columns([
                listening_history::Column::LastPlayedAtMs,
                listening_history::Column::PlaybackToken,
            ])
            .to_owned(),
        )
        .exec_without_returning(&self.connection)
        .await?;
        Ok(true)
    }

    /// Resolve dates by the current source IDs without binding history to their lifetime.
    pub async fn for_sources(
        &self,
        sources: &[SourceType],
    ) -> Result<HashMap<(String, String), i64>> {
        super::query_for_sources::<listening_history::Entity, _>(
            &self.connection,
            listening_history::Column::AudioKind,
            listening_history::Column::SourceLocation,
            sources,
            |row| Ok(((row.audio_kind, row.source_location), row.last_played_at_ms)),
        )
        .await
    }

    pub async fn for_audio_sources(&self, ids: &[i32]) -> Result<HashMap<i32, i64>> {
        super::query_for_audio_sources(
            &self.connection,
            "listening_history",
            "t.last_played_at_ms",
            ids,
            |row| Ok(row.try_get("", "last_played_at_ms")?),
        )
        .await
    }
}
