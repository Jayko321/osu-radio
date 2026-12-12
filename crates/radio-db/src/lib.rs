#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::unwrap_used
    )
)]

#[cfg(all(feature = "sqlite", feature = "postgres"))]
compile_error!("radio-db requires exactly one backend: enable sqlite or postgres, not both");
#[cfg(not(any(feature = "sqlite", feature = "postgres")))]
compile_error!("radio-db requires exactly one backend: enable sqlite or postgres");

mod connection;
mod entities;
mod migrations;
pub mod model;
pub mod repositories;

use anyhow::Result;
use repositories::{
    AudioModsRepository, AudioSourceRepository, AudioVolumeRepository, BeatmapMetadataRepository,
    BeatmapRepository, BeatmapSetRepository, ListeningHistoryRepository, OsuInstallationRepository,
    PlaylistRepository, QueueRepository, TagRepository, UserDataRepository,
};
pub use repositories::{RegisteredInstallation, metadata_hash};
use sea_orm::TransactionTrait;

macro_rules! repository_accessors {
    ($executor:ident) => {
        repository_accessors!(
            $executor,
            audio_mods => AudioModsRepository,
            audio_sources => AudioSourceRepository,
            audio_volume => AudioVolumeRepository,
            beatmap_metadata => BeatmapMetadataRepository,
            beatmap_sets => BeatmapSetRepository,
            beatmaps => BeatmapRepository,
            listening_history => ListeningHistoryRepository,
            osu_installations => OsuInstallationRepository,
            playlists => PlaylistRepository,
            queue => QueueRepository,
            tags => TagRepository,
            user_data => UserDataRepository,
        );
    };
    ($executor:ident, $($method:ident => $repo:ident),* $(,)?) => {
        $(
            #[must_use]
            pub const fn $method(&self) -> $repo<'_> {
                $repo {
                    connection: sea_orm::DatabaseExecutor::$executor(&self.connection),
                }
            }
        )*
    };
}

/// Cloneable pool handle. Domain operations are exposed by concrete repositories.
#[derive(Clone)]
pub struct Database {
    connection: sea_orm::DatabaseConnection,
}

impl Database {
    /// Opens the pool without modifying the schema, so legacy databases can be reset explicitly.
    pub async fn connect(database_url: &str) -> Result<Self> {
        Ok(Self {
            connection: connection::connect(database_url).await?,
        })
    }

    pub async fn check_connection(&self) -> Result<()> {
        self.connection.ping().await?;
        Ok(())
    }

    pub async fn migrate(&self) -> Result<()> {
        migrations::migrate(&self.connection).await
    }

    /// Discards application data only. This is never called by ordinary startup.
    pub async fn reset(&self) -> Result<()> {
        migrations::reset(&self.connection).await
    }

    /// Begins an opaque transaction. Dropping it without commit rolls back its writes.
    pub async fn begin(&self) -> Result<Transaction> {
        Ok(Transaction {
            connection: self.connection.begin().await?,
        })
    }

    /// Keeps bulk library reads on one snapshot while concurrent imports may commit.
    pub async fn begin_read(&self) -> Result<Transaction> {
        #[cfg(feature = "postgres")]
        let connection = self
            .connection
            .begin_with_config(
                Some(sea_orm::IsolationLevel::RepeatableRead),
                Some(sea_orm::AccessMode::ReadOnly),
            )
            .await?;
        // A SQLite read transaction retains the snapshot established by its first SELECT.
        #[cfg(feature = "sqlite")]
        let connection = self.connection.begin().await?;
        Ok(Transaction { connection })
    }

    repository_accessors!(Connection);
}

/// Transaction-bound repositories never fall back to the connection pool.
/// Dropping this handle rolls back an unfinished transaction, including on cancellation.
pub struct Transaction {
    connection: sea_orm::DatabaseTransaction,
}

impl Transaction {
    pub async fn commit(self) -> Result<()> {
        self.connection.commit().await?;
        Ok(())
    }

    pub async fn rollback(self) -> Result<()> {
        self.connection.rollback().await?;
        Ok(())
    }

    repository_accessors!(Transaction);
}

#[cfg(test)]
mod tests;
