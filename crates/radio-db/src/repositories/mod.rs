pub mod audio_mods;
pub mod audio_source;
pub mod audio_volume;
pub mod beatmap;
pub mod beatmap_metadata;
pub mod beatmap_set;
pub mod listening_history;
pub mod osu_installation;
pub mod playlist;
pub mod queue;
pub mod tag;
pub mod user_data;

pub use audio_mods::AudioModsRepository;
pub use audio_source::AudioSourceRepository;
pub use audio_volume::AudioVolumeRepository;
pub use beatmap::BeatmapRepository;
pub use beatmap_metadata::{BeatmapMetadataRepository, metadata_hash};
pub use beatmap_set::BeatmapSetRepository;
pub use listening_history::ListeningHistoryRepository;
pub use osu_installation::{OsuInstallationRepository, RegisteredInstallation};
pub use playlist::PlaylistRepository;
pub use queue::QueueRepository;
pub use tag::TagRepository;
pub use user_data::UserDataRepository;

use std::collections::HashMap;

use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect, QueryTrait,
    sea_query::{Expr, ExprTrait},
};

pub(crate) fn param(index: usize) -> String {
    #[cfg(feature = "postgres")]
    {
        format!("${index}")
    }
    #[cfg(feature = "sqlite")]
    {
        let _ = index;
        "?".to_owned()
    }
}

pub(crate) fn placeholders(count: usize) -> String {
    (1..=count).map(param).collect::<Vec<_>>().join(",")
}

struct SqlParams(Vec<sea_orm::Value>);

impl SqlParams {
    const fn new() -> Self {
        Self(Vec::new())
    }

    fn push(&mut self, value: impl Into<sea_orm::Value>) -> String {
        self.0.push(value.into());
        param(self.0.len())
    }

    fn into_values(self) -> Vec<sea_orm::Value> {
        self.0
    }
}

fn sql_contains(haystack: &str, needle: &str) -> String {
    #[cfg(feature = "sqlite")]
    let func = "instr";
    #[cfg(feature = "postgres")]
    let func = "strpos";
    format!("{func}({haystack}, {needle}) > 0")
}

pub(crate) fn normalize_search(text: Option<&str>) -> String {
    text.unwrap_or_default().to_lowercase()
}

async fn delete_unreferenced<Target, Ref>(
    connection: &sea_orm::DatabaseExecutor<'_>,
    target_col: Target::Column,
    ref_col: Ref::Column,
) -> anyhow::Result<()>
where
    Target: EntityTrait,
    Ref: EntityTrait,
{
    Target::delete_many()
        .filter(
            Expr::exists(
                Ref::find()
                    .select_only()
                    .column(ref_col)
                    .filter(
                        Expr::col((Ref::default(), ref_col))
                            .equals((Target::default(), target_col)),
                    )
                    .into_query(),
            )
            .not(),
        )
        .exec(connection)
        .await?;
    Ok(())
}

async fn query_for_sources<E, V>(
    connection: &sea_orm::DatabaseExecutor<'_>,
    kind: E::Column,
    location: E::Column,
    sources: &[crate::model::SourceType],
    mut map: impl FnMut(E::Model) -> anyhow::Result<((String, String), V)>,
) -> anyhow::Result<HashMap<(String, String), V>>
where
    E: EntityTrait,
{
    let mut values = HashMap::new();
    for chunk in sources.chunks(250) {
        let condition = chunk.iter().fold(Condition::any(), |condition, source| {
            condition.add(
                Condition::all()
                    .add(kind.eq(source.kind()))
                    .add(location.eq(source.location())),
            )
        });
        for row in E::find().filter(condition).all(connection).await? {
            let (key, value) = map(row)?;
            values.insert(key, value);
        }
    }
    Ok(values)
}

async fn query_for_audio_sources<V>(
    connection: &sea_orm::DatabaseExecutor<'_>,
    table: &str,
    columns: &str,
    ids: &[i32],
    mut map: impl FnMut(sea_orm::QueryResult) -> anyhow::Result<V>,
) -> anyhow::Result<HashMap<i32, V>> {
    let mut values = HashMap::new();
    for chunk in ids.chunks(500) {
        let placeholders = placeholders(chunk.len());
        let rows = connection
            .query_all_raw(sea_orm::Statement::from_sql_and_values(
                connection.get_database_backend(),
                format!(
                    "SELECT a.id, {columns} FROM audio_sources a \
                     JOIN {table} t ON t.audio_kind = a.kind AND t.source_location = a.location \
                     WHERE a.id IN ({placeholders})"
                ),
                chunk.iter().copied().map(sea_orm::Value::from),
            ))
            .await?;
        for row in rows {
            let id = row.try_get("", "id")?;
            values.insert(id, map(row)?);
        }
    }
    Ok(values)
}

/// Decode bulk reads as rows arrive, without retaining a second full `SQLx` result buffer.
async fn query_all<T: sea_orm::FromQueryResult + Send>(
    connection: &sea_orm::DatabaseExecutor<'_>,
    statement: sea_orm::Statement,
) -> anyhow::Result<Vec<T>> {
    let mut rows = Vec::new();
    query_each(connection, statement, |row| {
        rows.push(row);
        Ok(())
    })
    .await?;
    Ok(rows)
}

async fn query_each<T: sea_orm::FromQueryResult + Send>(
    connection: &sea_orm::DatabaseExecutor<'_>,
    statement: sea_orm::Statement,
    mut consume: impl FnMut(T) -> anyhow::Result<()> + Send,
) -> anyhow::Result<()> {
    let query = T::find_by_statement(statement);
    let mut stream = match connection {
        sea_orm::DatabaseExecutor::Connection(connection) => query.stream(*connection).await?,
        sea_orm::DatabaseExecutor::Transaction(transaction) => query.stream(*transaction).await?,
        sea_orm::DatabaseExecutor::OwnedTransaction(transaction) => {
            query.stream(transaction).await?
        }
    };
    while let Some(row) =
        tokio::task::coop::cooperative(std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)))
            .await
    {
        consume(row?)?;
    }
    Ok(())
}

#[cfg(all(test, feature = "sqlite"))]
mod tests {
    use super::{query_all, query_each};
    use sea_orm::{DatabaseExecutor, DbBackend, FromQueryResult, Statement, TransactionTrait};

    #[derive(Debug, PartialEq, Eq, FromQueryResult)]
    struct Row {
        value: i32,
    }

    #[tokio::test]
    async fn bulk_reads_preserve_order_and_release_connections_after_errors_and_cancellation() {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            // One connection makes a leaked stream or transaction lock observable as a timeout.
            let connection = crate::connection::connect(":memory:").await.unwrap();
            check_reads(DatabaseExecutor::Connection(&connection)).await;
            let transaction = connection.begin().await.unwrap();
            check_reads(DatabaseExecutor::Transaction(&transaction)).await;
            transaction.commit().await.unwrap();
            check_reads(DatabaseExecutor::OwnedTransaction(
                connection.begin().await.unwrap(),
            ))
            .await;
            check_reads(DatabaseExecutor::Connection(&connection)).await;
        })
        .await
        .unwrap();
    }

    async fn check_reads(connection: DatabaseExecutor<'_>) {
        let statement = |sql: &str| Statement::from_string(DbBackend::Sqlite, sql);
        assert!(
            query_each::<Row>(
                &connection,
                statement("SELECT 1 AS value"),
                |_| anyhow::bail!("rejected row"),
            )
            .await
            .is_err()
        );
        assert!(
            tokio::time::timeout(
                std::time::Duration::from_millis(20),
                query_each::<Row>(
                    &connection,
                    statement(
                        "WITH RECURSIVE numbers(value) AS \
                         (SELECT 1 UNION ALL SELECT value + 1 FROM numbers WHERE value < 1024) \
                         SELECT value FROM numbers",
                    ),
                    |_| {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        Ok(())
                    },
                ),
            )
            .await
            .is_err()
        );
        assert!(
            query_all::<Row>(
                &connection,
                statement("SELECT 1 AS value UNION ALL SELECT NULL AS value"),
            )
            .await
            .is_err()
        );
        assert_eq!(
            query_all::<Row>(
                &connection,
                statement("SELECT 3 AS value UNION ALL SELECT 1 AS value"),
            )
            .await
            .unwrap(),
            [Row { value: 3 }, Row { value: 1 }]
        );
        assert!(
            query_all::<Row>(&connection, statement("SELECT 1 AS value WHERE 0"))
                .await
                .unwrap()
                .is_empty()
        );
    }
}
