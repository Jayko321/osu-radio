use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use radio_db::{Transaction, model::SourceType, repositories::ListeningHistoryRepository};

pub struct ListeningHistoryService<'a> {
    pub(crate) repository: ListeningHistoryRepository<'a>,
}

impl ListeningHistoryService<'_> {
    pub async fn for_audio_sources(&self, ids: &[i32]) -> Result<HashMap<i32, i64>> {
        self.repository.for_audio_sources(ids).await
    }

    pub(crate) async fn record_started(
        transaction: &Transaction,
        source: &SourceType,
        playback_token: u64,
    ) -> Result<bool> {
        let millis = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let millis = i64::try_from(millis).context("Playback timestamp exceeds BIGINT")?;
        transaction
            .listening_history()
            .record_started(source, playback_token, millis)
            .await
    }
}
