use radio_core::{
    OsuKind, OsuMarker,
    import_types::{
        BeatmapMetadata as ImportedMetadata, ImportedBeatmap, ImportedBeatmapSet, RealmFile,
        RealmNamedFileUsage, RealmUser,
    },
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, sea_query::Expr,
};

use crate::{
    Database,
    entities::{audio_source, beatmap, beatmap_metadata, beatmap_set},
    model::SourceType,
};

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite_repository_contracts() {
    let directory = tempfile::tempdir().unwrap();
    let url = directory.path().join("contracts.sqlite");
    repository_contracts(url.to_str().unwrap()).await;

    let memory = Database::connect(":memory:").await.unwrap();
    memory.migrate().await.unwrap();
    assert_eq!(memory.user_data().get().await.unwrap().id, 1);
    memory.clone().check_connection().await.unwrap();
}

#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "requires RADIO_DB_TEST_POSTGRES_URL pointing to a disposable radio_db_test_* database"]
async fn postgres_repository_contracts() {
    let url = std::env::var("RADIO_DB_TEST_POSTGRES_URL")
        .expect("set RADIO_DB_TEST_POSTGRES_URL to a disposable local test database");
    let database_name = url.rsplit('/').next().unwrap().split('?').next().unwrap();
    assert!(
        database_name.starts_with("radio_db_test_"),
        "test database name must start with radio_db_test_; never use the application database"
    );
    repository_contracts(&url).await;
}

async fn repository_contracts(url: &str) {
    let database = Database::connect(url).await.unwrap();
    database.check_connection().await.unwrap();
    concurrent_schema_changes(&database, url).await;
    #[cfg(feature = "postgres")]
    migration_lifecycle::contracts(&database).await;
    native_path_migration(&database).await;
    tag_migration::contracts(&database, url).await;
    queue::migration_contracts(&database, url).await;
    playlists::migration_contracts(&database, url).await;
    listening_history::migration_contracts(&database, url).await;
    audio_settings::migration_contracts(&database, url).await;
    audio_mods::contracts(&database, url).await;
    playlists::cover_migration_contracts(&database, url).await;
    playlists::unicode_migration_contracts(&database).await;
    collections::migration_contracts(&database).await;
    // A fresh database is expected: no configured application database is consulted.
    sql(
        &database,
        "CREATE TABLE unrelated_table (id INTEGER PRIMARY KEY)",
    )
    .await;
    sql(&database, "INSERT INTO unrelated_table VALUES (42)").await;
    sql(
        &database,
        "CREATE TABLE beatmap_sets (id INTEGER PRIMARY KEY)",
    )
    .await;
    let legacy_error = database.migrate().await.unwrap_err().to_string();
    assert!(
        legacy_error.to_lowercase().contains("reset"),
        "legacy error must explain explicit reset: {legacy_error}"
    );
    database.reset().await.unwrap();
    database.migrate().await.unwrap();
    assert_unrelated_table(&database).await;
    assert_eq!(database.user_data().get().await.unwrap().id, 1);

    let other_pool = Database::connect(url).await.unwrap();
    other_pool.migrate().await.unwrap();
    missing_settings_do_not_recreate_the_singleton(&database).await;
    model_projections::contracts(&database).await;
    native_path_registration(&database, &other_pool).await;
    aggregate_grouping_and_cleanup(&database).await;
    repository_transaction_contracts(&database).await;
    tag_repository_contracts(&database).await;
    metadata_corruption_is_rejected(&database).await;

    database.reset().await.unwrap();
    assert!(database.osu_installations().all().await.unwrap().is_empty());
    assert_counts(&database, [0, 0, 0, 0]).await;
    assert_unrelated_table(&database).await;
    assert_eq!(database.user_data().get().await.unwrap().id, 1);
}

async fn sql(database: &Database, statement: &str) {
    database
        .connection
        .execute_unprepared(statement)
        .await
        .unwrap();
}

async fn query_one(database: &Database, statement: &str) -> sea_orm::QueryResult {
    database
        .connection
        .query_one_raw(sea_orm::Statement::from_string(
            database.connection.get_database_backend(),
            statement,
        ))
        .await
        .unwrap()
        .unwrap()
}

async fn query_all(database: &Database, statement: &str) -> Vec<sea_orm::QueryResult> {
    database
        .connection
        .query_all_raw(sea_orm::Statement::from_string(
            database.connection.get_database_backend(),
            statement,
        ))
        .await
        .unwrap()
}

async fn applied_migration_count(database: &Database) -> usize {
    use sea_orm_migration::MigratorTrait;
    crate::migrations::Migrator::get_applied_migrations(&database.connection)
        .await
        .unwrap()
        .len()
}

async fn register_installation(database: &Database, name: &str) -> crate::model::OsuInstallation {
    database
        .osu_installations()
        .register(&marker(name), None)
        .await
        .unwrap()
        .into_installation()
}

async fn missing_settings_do_not_recreate_the_singleton(database: &Database) {
    let transaction = database.begin().await.unwrap();
    transaction
        .connection
        .execute_unprepared("DELETE FROM user_data WHERE id = 1")
        .await
        .unwrap();
    let settings = transaction.user_data();
    for error in [
        settings.get().await.unwrap_err(),
        settings.audio_settings().await.unwrap_err(),
        settings.audio_mods().await.unwrap_err(),
        settings
            .update_audio_mods(crate::model::AudioModsSettings::default())
            .await
            .unwrap_err(),
        settings
            .update_audio_settings(None, None)
            .await
            .unwrap_err(),
        settings
            .update_audio_settings(Some(true), Some(50))
            .await
            .unwrap_err(),
        settings.lock().await.unwrap_err(),
    ] {
        assert!(
            error.to_string().contains("Settings row is missing"),
            "{error:#}"
        );
    }
    assert!(
        crate::entities::user_data::Entity::find_by_id(1)
            .one(&transaction.connection)
            .await
            .unwrap()
            .is_none()
    );
    transaction.rollback().await.unwrap();
    assert_eq!(database.user_data().get().await.unwrap().id, 1);
    assert_eq!(
        database.user_data().audio_settings().await.unwrap(),
        crate::model::AudioSettings::default()
    );
}

/// Historical fixtures insert only the original columns, independently of current entities.
async fn insert_legacy_set(
    database: &Database,
    installation_id: i32,
    imported: &ImportedBeatmapSet,
) -> crate::model::BeatmapSet {
    let placeholders = crate::repositories::placeholders(3);
    let row = database
        .connection
        .query_one_raw(sea_orm::Statement::from_sql_and_values(
            database.connection.get_database_backend(),
            format!(
                "INSERT INTO beatmap_sets (installation_id,online_id,hash) VALUES ({placeholders}) RETURNING id"
            ),
            [
                installation_id.into(),
                imported.online_id.into(),
                imported.hash.clone().into(),
            ],
        ))
        .await
        .unwrap()
        .unwrap();
    crate::model::BeatmapSet {
        id: row.try_get("", "id").unwrap(),
        installation_id,
        online_id: imported.online_id,
        hash: imported.hash.clone(),
        ranked_at_ms: None,
        submitted_at_ms: None,
    }
}

async fn insert_legacy_audio(
    database: &Database,
    source: &SourceType,
) -> crate::model::AudioSource {
    let placeholders = crate::repositories::placeholders(2);
    let row = database
        .connection
        .query_one_raw(sea_orm::Statement::from_sql_and_values(
            database.connection.get_database_backend(),
            format!(
                "INSERT INTO audio_sources (kind,location) VALUES ({placeholders}) RETURNING id"
            ),
            [source.kind().into(), source.location().into()],
        ))
        .await
        .unwrap()
        .unwrap();
    crate::model::AudioSource {
        id: row.try_get("", "id").unwrap(),
        s_type: source.clone(),
        duration_ms: None,
    }
}

async fn insert_legacy_beatmap(
    database: &Database,
    set_id: i32,
    imported: &ImportedBeatmap,
    metadata_hash: Option<String>,
    audio_source_id: Option<i32>,
    background_path: Option<String>,
) -> anyhow::Result<crate::model::Beatmap> {
    let values: Vec<sea_orm::Value> = vec![
        set_id.into(),
        imported.difficulty_name.clone().into(),
        imported.bpm.into(),
        imported.hash.clone().into(),
        metadata_hash.clone().into(),
        audio_source_id.into(),
        background_path.clone().into(),
    ];
    let placeholders = crate::repositories::placeholders(values.len());
    let row = database
        .connection
        .query_one_raw(sea_orm::Statement::from_sql_and_values(
            database.connection.get_database_backend(),
            format!(
                "INSERT INTO beatmaps (beatmap_set_id,difficulty_name,bpm,hash,metadata_hash,audio_source_id,background_path) VALUES ({placeholders}) RETURNING id"
            ),
            values,
        ))
        .await?
        .unwrap();
    Ok(crate::model::Beatmap {
        stars: None,
        status: None,
        osu_last_played_at_ms: None,
        id: row.try_get("", "id")?,
        beatmap_set_id: set_id,
        difficulty_name: imported.difficulty_name.clone(),
        bpm: imported.bpm,
        hash: imported.hash.clone(),
        md5_hash: None,
        metadata_hash,
        audio_source_id,
        background_path,
    })
}

async fn assert_unrelated_table(database: &Database) {
    let rows = query_all(database, "SELECT id FROM unrelated_table").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].try_get::<i32>("", "id").unwrap(), 42);
}

/// Frozen v11 projection; current entities require the latest search columns.
async fn read_v11_beatmap(database: &Database, id: i32) -> Option<crate::model::Beatmap> {
    let row = database.connection.query_one_raw(sea_orm::Statement::from_string(
        database.connection.get_database_backend(),
        format!("SELECT id,beatmap_set_id,difficulty_name,bpm,hash,md5_hash,metadata_hash,audio_source_id,background_path FROM beatmaps WHERE id={id}"),
    )).await.unwrap()?;
    Some(crate::model::Beatmap {
        stars: None,
        status: None,
        osu_last_played_at_ms: None,
        id: row.try_get("", "id").unwrap(),
        beatmap_set_id: row.try_get("", "beatmap_set_id").unwrap(),
        difficulty_name: row.try_get("", "difficulty_name").unwrap(),
        bpm: row.try_get("", "bpm").unwrap(),
        hash: row.try_get("", "hash").unwrap(),
        md5_hash: row.try_get("", "md5_hash").unwrap(),
        metadata_hash: row.try_get("", "metadata_hash").unwrap(),
        audio_source_id: row.try_get("", "audio_source_id").unwrap(),
        background_path: row.try_get("", "background_path").unwrap(),
    })
}

fn marker(name: &str) -> OsuMarker {
    OsuMarker {
        kind: OsuKind::Lazer,
        root_path: format!("/test/{name}").into(),
        marker_path: format!("/test/{name}/client.realm").into(),
    }
}

fn metadata(title: &str) -> ImportedMetadata {
    ImportedMetadata {
        title: Some(title.to_owned()),
        title_unicode: Some("曲".to_owned()),
        artist: Some("Artist".to_owned()),
        artist_unicode: None,
        author: Some(RealmUser {
            online_id: Some(7),
            username: Some("Mapper".to_owned()),
            country_code: Some("JP".to_owned()),
        }),
        source: Some(String::new()),
        tags: None,
        user_tags: vec!["calm".to_owned(), "piano\nonly".to_owned()],
        preview_time: Some(1200),
        audio_file: Some("audio.mp3".to_owned()),
        background_file: Some("bg.jpg".to_owned()),
    }
}

fn snapshot(title: &str, path: &str) -> Vec<ImportedBeatmapSet> {
    vec![ImportedBeatmapSet {
        ranked_at_ms: None,
        submitted_at_ms: None,
        source: OsuKind::Lazer,
        online_id: Some(23),
        hash: Some(format!("set-{title}")),
        files: vec![RealmNamedFileUsage {
            filename: Some("audio.mp3".to_owned()),
            file: Some(RealmFile {
                hash: Some("file-hash".to_owned()),
                resolved_path: Some(path.into()),
            }),
        }],
        beatmaps: ["Easy", "Hard"]
            .into_iter()
            .map(|difficulty| ImportedBeatmap {
                stars: None,
                status: None,
                osu_last_played_at_ms: None,
                md5_hash: None,
                difficulty_name: Some(difficulty.to_owned()),
                bpm: Some(180.5),
                hash: Some(format!("beatmap-{difficulty}")),
                metadata: Some(metadata(title)),
            })
            .collect(),
    }]
}

async fn assert_counts(database: &Database, expected: [u64; 4]) {
    assert_eq!(
        beatmap_set::Entity::find()
            .count(&database.connection)
            .await
            .unwrap(),
        expected[0]
    );
    assert_eq!(
        beatmap::Entity::find()
            .count(&database.connection)
            .await
            .unwrap(),
        expected[1]
    );
    assert_eq!(
        beatmap_metadata::Entity::find()
            .count(&database.connection)
            .await
            .unwrap(),
        expected[2]
    );
    assert_eq!(
        audio_source::Entity::find()
            .count(&database.connection)
            .await
            .unwrap(),
        expected[3]
    );
}

async fn metadata_corruption_is_rejected(database: &Database) {
    let imported = metadata("Immutable");
    let stored = database
        .beatmap_metadata()
        .get_or_insert(&imported)
        .await
        .unwrap();
    beatmap_metadata::Entity::update_many()
        .col_expr(beatmap_metadata::Column::Title, Expr::value("Corrupted"))
        .filter(beatmap_metadata::Column::Hash.eq(&stored.hash))
        .exec(&database.connection)
        .await
        .unwrap();
    let error = database
        .beatmap_metadata()
        .get_or_insert(&imported)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("hash"));
    assert_eq!(
        database
            .beatmap_metadata()
            .get(&stored.hash)
            .await
            .unwrap()
            .unwrap()
            .title
            .as_deref(),
        Some("Corrupted")
    );
    database.beatmap_metadata().cleanup().await.unwrap();
    assert_counts(database, [0, 0, 0, 0]).await;
}

async fn repository_transaction_contracts(database: &Database) {
    let transaction = database.begin().await.unwrap();
    transaction.user_data().lock().await.unwrap();
    let installation = transaction
        .osu_installations()
        .register(&marker("transaction"), None)
        .await
        .unwrap()
        .into_installation();
    let imported = snapshot("Constraints", "/test/audio.mp3");
    let set = transaction
        .beatmap_sets()
        .insert(installation.id, &imported[0])
        .await
        .unwrap();
    let metadata = transaction
        .beatmap_metadata()
        .get_or_insert(&metadata("Constraints"))
        .await
        .unwrap();
    let audio = transaction
        .audio_sources()
        .get_or_insert(&SourceType::Local("/test/audio.mp3".into()))
        .await
        .unwrap();
    transaction
        .beatmaps()
        .insert(
            set.id,
            &imported[0].beatmaps[0],
            Some(metadata.hash.clone()),
            Some(audio.id),
            None,
        )
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    audio_duration_contract(database, &audio, set.id).await;
    assert!(
        beatmap_metadata::Entity::delete_by_id(metadata.hash)
            .exec(&database.connection)
            .await
            .is_err()
    );
    assert!(
        audio_source::Entity::delete_by_id(audio.id)
            .exec(&database.connection)
            .await
            .is_err()
    );
    let transaction = database.begin().await.unwrap();
    transaction
        .osu_installations()
        .delete(installation.id)
        .await
        .unwrap();
    transaction.rollback().await.unwrap();
    assert!(
        database
            .osu_installations()
            .get(installation.id)
            .await
            .unwrap()
            .is_some()
    );
    let transaction = database.begin().await.unwrap();
    transaction
        .osu_installations()
        .delete(installation.id)
        .await
        .unwrap();
    drop(transaction);
    assert!(
        database
            .osu_installations()
            .get(installation.id)
            .await
            .unwrap()
            .is_some()
    );
    database
        .osu_installations()
        .delete(installation.id)
        .await
        .unwrap();
    database.beatmap_metadata().cleanup().await.unwrap();
    database.audio_sources().cleanup().await.unwrap();
    assert_counts(database, [0, 0, 0, 0]).await;
}

async fn audio_duration_contract(
    database: &Database,
    audio: &crate::model::AudioSource,
    set_id: i32,
) {
    database
        .audio_sources()
        .set_duration(audio.id, Some(123_456))
        .await
        .unwrap();
    let reused = database
        .audio_sources()
        .get_or_insert(&audio.s_type)
        .await
        .unwrap();
    assert_eq!(reused.id, audio.id);
    assert_eq!(reused.duration_ms, Some(123_456));
    let listed = database
        .beatmap_sets()
        .all_with_audio_sources()
        .await
        .unwrap();
    let listed_set = listed
        .iter()
        .find(|listed| listed.beatmap_set.id == set_id)
        .unwrap();
    assert_eq!(listed_set.audio_sources[0], reused);
    let transaction = database.begin().await.unwrap();
    transaction
        .audio_sources()
        .set_duration(audio.id, None)
        .await
        .unwrap();
    assert_eq!(
        transaction
            .audio_sources()
            .get(audio.id)
            .await
            .unwrap()
            .unwrap()
            .duration_ms,
        None
    );
    transaction.rollback().await.unwrap();
    assert_eq!(
        database
            .audio_sources()
            .get(audio.id)
            .await
            .unwrap()
            .unwrap()
            .duration_ms,
        Some(123_456)
    );
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn background_migration_preserves_existing_rows() {
    use sea_orm_migration::MigratorTrait;
    let database = Database::connect(":memory:").await.unwrap();
    crate::migrations::Migrator::up(&database.connection, Some(1))
        .await
        .unwrap();
    sql(&database, "INSERT INTO osu_installations (kind, root_path, marker_path, enabled, user_data_id) VALUES ('lazer', '/osu', '/osu/client.realm', 1, 1)").await;
    sql(
        &database,
        "INSERT INTO beatmap_sets (installation_id) VALUES (1)",
    )
    .await;
    sql(
        &database,
        "INSERT INTO beatmaps (beatmap_set_id, difficulty_name) VALUES (1, 'Easy')",
    )
    .await;
    database.migrate().await.unwrap();
    let map = database.beatmaps().get(1).await.unwrap().unwrap();
    assert_eq!(map.difficulty_name.as_deref(), Some("Easy"));
    assert_eq!(map.background_path, None);
    database.migrate().await.unwrap();
    assert_eq!(database.beatmaps().get(1).await.unwrap(), Some(map));
}

async fn drop_application_tables(database: &Database) {
    for table in crate::migrations::APPLICATION_TABLES
        .iter()
        .copied()
        .chain(["seaql_migrations"])
    {
        sql(database, &format!("DROP TABLE IF EXISTS {table}")).await;
    }
}

async fn concurrent_schema_changes(database: &Database, url: &str) {
    use sea_orm_migration::MigratorTrait;
    let other = Database::connect(url).await.unwrap();
    for trial in 0..20 {
        // Exercise both empty databases and pending upgrades through independent pools.
        if trial % 2 == 1 {
            crate::migrations::Migrator::up(&database.connection, Some(1))
                .await
                .unwrap();
        }
        let (first, second) = tokio::join!(database.migrate(), other.migrate());
        first.unwrap();
        second.unwrap();
        assert_eq!(database.user_data().get().await.unwrap().id, 1);
        assert_eq!(applied_migration_count(database).await, 19);
        let (reset, migrate) = tokio::join!(database.reset(), other.migrate());
        reset.unwrap();
        migrate.unwrap();
        drop_application_tables(database).await;
    }
}

async fn native_path_migration(database: &Database) {
    use crate::entities::osu_installation;
    use sea_orm::{Set, sea_query::OnConflict};
    use sea_orm_migration::MigratorTrait;
    crate::migrations::Migrator::up(&database.connection, Some(2))
        .await
        .unwrap();
    // Include a literal JSON-shaped filename and a transient unique-key collision.
    let paths = [
        "/osu/曲",
        "\"/osu/曲\"",
        "{\"Unix\":[255]}",
        "C:\\osu\\client.realm",
    ];
    for path in paths {
        osu_installation::Entity::insert(osu_installation::ActiveModel {
            user_data_id: Set(1),
            kind: Set("lazer".into()),
            root_path: Set(path.into()),
            marker_path: Set(path.into()),
            enabled: Set(true),
            ..Default::default()
        })
        .on_conflict(OnConflict::new().do_nothing().to_owned())
        .exec(&database.connection)
        .await
        .unwrap();
    }
    database.migrate().await.unwrap();
    for (stored, original) in database
        .osu_installations()
        .all()
        .await
        .unwrap()
        .iter()
        .zip(paths)
    {
        assert_eq!(stored.root_path, std::path::Path::new(original));
        assert_eq!(stored.marker_path, std::path::Path::new(original));
        let duplicate = database
            .osu_installations()
            .register(
                &OsuMarker {
                    kind: OsuKind::Lazer,
                    root_path: original.into(),
                    marker_path: original.into(),
                },
                None,
            )
            .await
            .unwrap();
        assert!(!duplicate.was_created());
        assert_eq!(duplicate.installation().id, stored.id);
    }
    drop_application_tables(database).await;
}

async fn native_path_registration(database: &Database, other: &Database) {
    #[cfg(unix)]
    let roots = {
        use std::os::unix::ffi::OsStringExt;
        [
            std::ffi::OsString::from_vec(b"/osu/\xff".to_vec()),
            std::ffi::OsString::from_vec(b"/osu/\xfe".to_vec()),
        ]
    };
    #[cfg(windows)]
    let roots = {
        use std::os::windows::ffi::OsStringExt;
        [
            std::ffi::OsString::from_wide(&[67, 58, 92, 0xd800]),
            std::ffi::OsString::from_wide(&[67, 58, 92, 0xd801]),
        ]
    };
    assert_eq!(roots[0].to_string_lossy(), roots[1].to_string_lossy());
    let mut ids = Vec::new();
    for root in roots {
        let root = std::path::PathBuf::from(root);
        let marker = OsuMarker {
            kind: OsuKind::Lazer,
            marker_path: root.join("client.realm"),
            root_path: root,
        };
        let registered = database
            .osu_installations()
            .register(&marker, None)
            .await
            .unwrap();
        assert!(registered.was_created());
        let stored = other
            .osu_installations()
            .get(registered.installation().id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.root_path, marker.root_path);
        assert_eq!(stored.marker_path, marker.marker_path);
        let duplicate = other
            .osu_installations()
            .register(&marker, None)
            .await
            .unwrap();
        assert!(!duplicate.was_created());
        assert_eq!(duplicate.installation(), &stored);
        ids.push(stored.id);
    }
    assert_ne!(ids[0], ids[1]);
    for id in ids {
        database.osu_installations().delete(id).await.unwrap();
    }
}

async fn aggregate_grouping_and_cleanup(database: &Database) {
    let transaction = database.begin().await.unwrap();
    transaction.user_data().lock().await.unwrap();
    let installation = transaction
        .osu_installations()
        .register(&marker("groups"), None)
        .await
        .unwrap()
        .into_installation();
    let imported = &snapshot("Groups", "/audio")[0];
    let empty = transaction
        .beatmap_sets()
        .insert(installation.id, imported)
        .await
        .unwrap();
    let populated = transaction
        .beatmap_sets()
        .insert(installation.id, imported)
        .await
        .unwrap();
    let audio = transaction.audio_sources();
    let first = audio
        .get_or_insert(&SourceType::Local("/first".into()))
        .await
        .unwrap();
    let second = audio
        .get_or_insert(&SourceType::Local("/second".into()))
        .await
        .unwrap();
    let orphan = audio
        .get_or_insert(&SourceType::Local("/orphan".into()))
        .await
        .unwrap();
    let metadata = transaction.beatmap_metadata();
    let used = metadata
        .get_or_insert(&self::metadata("used"))
        .await
        .unwrap();
    let unused = metadata
        .get_or_insert(&self::metadata("unused"))
        .await
        .unwrap();
    for id in [Some(second.id), None, Some(first.id), Some(second.id)] {
        transaction
            .beatmaps()
            .insert(
                populated.id,
                &imported.beatmaps[0],
                id.map(|_| used.hash.clone()),
                id,
                None,
            )
            .await
            .unwrap();
    }
    metadata.cleanup().await.unwrap();
    audio.cleanup().await.unwrap();
    assert!(metadata.get(&used.hash).await.unwrap().is_some());
    assert!(metadata.get(&unused.hash).await.unwrap().is_none());
    assert!(audio.get(orphan.id).await.unwrap().is_none());
    let grouped = transaction
        .beatmap_sets()
        .all_with_audio_sources()
        .await
        .unwrap();
    assert_eq!(grouped.len(), 2);
    assert_eq!(grouped[0].beatmap_set, empty);
    assert!(grouped[0].beatmaps.is_empty());
    assert!(grouped[0].audio_sources.is_empty());
    assert_eq!(grouped[1].beatmap_set, populated);
    assert_eq!(grouped[1].beatmaps.len(), 4);
    assert_eq!(grouped[1].audio_sources, [first, second]);
    transaction.rollback().await.unwrap();
}

#[path = "tests/tag_migration.rs"]
mod tag_migration;

async fn tag_repository_contracts(database: &Database) {
    let repository = database.tags();
    assert_eq!(repository.get_or_insert("\u{2003}\t ").await.unwrap(), None);
    let rock = repository.get_or_insert(" Rock ").await.unwrap().unwrap();
    assert_eq!(rock.name, "rock");
    for name in ["ROCK", "rock", "\tRoCk\n"] {
        assert_eq!(
            repository.get_or_insert(name).await.unwrap(),
            Some(rock.clone())
        );
    }
    let transaction = database.begin().await.unwrap();
    let installation = transaction
        .osu_installations()
        .register(&marker("tag-constraints"), None)
        .await
        .unwrap()
        .into_installation();
    let imported = snapshot("Tags", "/audio/tags.mp3");
    let set = transaction
        .beatmap_sets()
        .insert(installation.id, &imported[0])
        .await
        .unwrap();
    transaction.tags().link(set.id, rock.id).await.unwrap();
    transaction.tags().link(set.id, rock.id).await.unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(
        repository.for_set(set.id).await.unwrap(),
        std::slice::from_ref(&rock)
    );
    for name in ["rocket", "ЁЖ", "a+b%_&?#", "quote'\\tail"] {
        let tag = repository.get_or_insert(name).await.unwrap().unwrap();
        repository.link(set.id, tag.id).await.unwrap();
    }
    for word in ["roc", "ёж", "%", "_", "a+b", "&?#", "'", "\\"] {
        assert_eq!(
            repository.matching_set_ids(word).await.unwrap(),
            [set.id],
            "{word}"
        );
    }
    for word in ["rock%", ".*", "' OR 1=1 --", "not-present"] {
        assert!(
            repository.matching_set_ids(word).await.unwrap().is_empty(),
            "{word}"
        );
    }
    assert!(repository.link(set.id, i32::MAX).await.is_err());
    assert!(repository.link(i32::MAX, rock.id).await.is_err());
    assert!(
        crate::entities::tag::Entity::delete_by_id(rock.id)
            .exec(&database.connection)
            .await
            .is_err()
    );
    repository.cleanup().await.unwrap();
    assert_eq!(repository.get(rock.id).await.unwrap(), Some(rock.clone()));
    database
        .osu_installations()
        .delete(installation.id)
        .await
        .unwrap();
    assert!(repository.for_set(set.id).await.unwrap().is_empty());
    repository.cleanup().await.unwrap();
    assert!(repository.all().await.unwrap().is_empty());
}

mod listening_history;
mod playlists;
mod queue;

mod audio_mods;
mod audio_settings;

mod collections;
mod migration_lifecycle;
mod model_projections;
