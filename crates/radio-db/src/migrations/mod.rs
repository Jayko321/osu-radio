use anyhow::{Result, bail};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use sea_orm_migration::{MigratorTrait, SchemaManager, prelude::*};

mod m20260913_000001_library;
mod m20260913_000002_background;
mod m20260914_000003_native_paths;
mod m20260919_000004_tags;
mod m20261001_000005_playback_queue;
mod m20261001_000006_playlists;
mod m20261001_000007_listening_history;
mod m20261001_000008_audio_settings;
mod m20261001_000009_playlist_covers;
mod m20261003_000010_playlist_unicode_names;
mod m20261004_000011_imported_collections;

mod m20261016_000012_queue_entries;
mod m20261016_000013_queue_waiting;
mod m20261016_000014_queue_launch_source;

mod m20261020_000015_audio_mods;

mod m20261024_000016_queue_modes;
mod m20261027_000017_search_text;
mod m20261105_000018_osu_last_played;
mod m20261106_000019_library_search;

pub(crate) struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20260913_000001_library::Migration),
            Box::new(m20260913_000002_background::Migration),
            Box::new(m20260914_000003_native_paths::Migration),
            Box::new(m20260919_000004_tags::Migration),
            Box::new(m20261001_000005_playback_queue::Migration),
            Box::new(m20261001_000006_playlists::Migration),
            Box::new(m20261001_000007_listening_history::Migration),
            Box::new(m20261001_000008_audio_settings::Migration),
            Box::new(m20261001_000009_playlist_covers::Migration),
            Box::new(m20261003_000010_playlist_unicode_names::Migration),
            Box::new(m20261004_000011_imported_collections::Migration),
            Box::new(m20261016_000012_queue_entries::Migration),
            Box::new(m20261016_000013_queue_waiting::Migration),
            Box::new(m20261016_000014_queue_launch_source::Migration),
            Box::new(m20261020_000015_audio_mods::Migration),
            Box::new(m20261024_000016_queue_modes::Migration),
            Box::new(m20261027_000017_search_text::Migration),
            Box::new(m20261105_000018_osu_last_played::Migration),
            Box::new(m20261106_000019_library_search::Migration),
        ]
    }
}

// Child-first order is also valid for the legacy Diesel schema.
pub(crate) const APPLICATION_TABLES: &[&str] = &[
    "queue_entries",
    "audio_volume",
    "audio_mods",
    "listening_history",
    "playlist_items",
    "playlists",
    "playback_queue",
    "beatmap_set_tags",
    "tags",
    "beatmaps",
    "beatmap_sets",
    "beatmap_metadata",
    "audio_sources",
    "osu_installations",
    "user_data",
];

pub(crate) async fn migrate(connection: &DatabaseConnection) -> Result<()> {
    let transaction = begin_schema_change(connection).await?;
    let manager = SchemaManager::new(&transaction);
    let has_history = manager.has_table("seaql_migrations").await?
        && !Migrator::get_applied_migrations(&transaction)
            .await?
            .is_empty();
    if !has_history {
        for table in APPLICATION_TABLES {
            if manager.has_table(*table).await? {
                bail!(
                    "Legacy or unversioned osu-radio database detected. Use a new database or explicitly reset it with `store --clear` (discards the stored library and settings); legacy data migration is not supported."
                );
            }
        }
    }
    Migrator::up(&transaction, None).await?;
    transaction.commit().await?;
    Ok(())
}

pub(crate) async fn reset(connection: &DatabaseConnection) -> Result<()> {
    let transaction = begin_schema_change(connection).await?;
    for table in APPLICATION_TABLES
        .iter()
        .copied()
        .chain(["__diesel_schema_migrations", "seaql_migrations"])
    {
        transaction
            .execute(
                &Table::drop()
                    .table(Alias::new(table))
                    .if_exists()
                    .to_owned(),
            )
            .await?;
    }
    // Migrate within the same transaction: a failed reset cannot leave a half-created schema.
    Migrator::up(&transaction, None).await?;
    transaction.commit().await?;
    Ok(())
}

// Lock before reading history, including on a database with no application tables yet.
async fn begin_schema_change(
    connection: &DatabaseConnection,
) -> Result<sea_orm::DatabaseTransaction> {
    #[cfg(feature = "sqlite")]
    let transaction = connection
        .begin_with_options(sea_orm::TransactionOptions {
            sqlite_transaction_mode: Some(sea_orm::SqliteTransactionMode::Immediate),
            ..Default::default()
        })
        .await?;
    #[cfg(feature = "postgres")]
    let transaction = {
        let transaction = connection
            .begin_with_config(Some(sea_orm::IsolationLevel::ReadCommitted), None)
            .await?;
        // Fixed application namespace and schema-lock ID; released on commit/rollback/drop.
        transaction
            .execute_unprepared("SELECT pg_advisory_xact_lock(1918985321, 1)")
            .await?;
        transaction
    };
    Ok(transaction)
}
