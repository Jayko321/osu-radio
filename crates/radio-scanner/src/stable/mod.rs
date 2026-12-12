//! Read-only native import of the osu!stable database and background references.

mod media;
mod reader;
#[cfg(test)]
mod tests;

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use radio_core::{
    OsuKind,
    import_types::{
        ImportedBeatmapSet, ImportedCollection, ImportedSnapshot, RealmFile, RealmNamedFileUsage,
    },
};

/// Import a complete stable snapshot. Audio and artwork remain source references.
pub async fn import_from_stable_db(db_path: &Path) -> Result<Vec<ImportedBeatmapSet>> {
    Ok(import_snapshot_from_stable_db(db_path).await?.beatmap_sets)
}

pub async fn import_snapshot_from_stable_db(db_path: &Path) -> Result<ImportedSnapshot> {
    let db_path = db_path.to_path_buf();
    tokio::task::spawn_blocking(move || import(&db_path))
        .await
        .context("stable database import task failed")?
}

pub(crate) async fn count_beatmaps(db_path: &Path) -> Result<usize> {
    let db_path = db_path.to_path_buf();
    tokio::task::spawn_blocking(move || count(&db_path))
        .await
        .context("stable database count task failed")?
}

fn load_database(db_path: &Path) -> Result<(PathBuf, Vec<u8>, PathBuf)> {
    let db_path = std::path::absolute(db_path)
        .with_context(|| format!("failed to resolve `{}`", db_path.display()))?;
    let bytes = fs::read(&db_path)
        .with_context(|| format!("failed to read stable database `{}`", db_path.display()))?;
    let installation = db_path
        .parent()
        .context("database path has no parent")?
        .to_path_buf();
    Ok((db_path, bytes, installation))
}

fn read_collections(installation: &Path) -> Result<Vec<ImportedCollection>> {
    let collection_path = installation.join("collection.db");
    match fs::read(&collection_path) {
        Ok(bytes) => reader::decode_collections(&bytes, &collection_path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => {
            Err(error).with_context(|| format!("failed to read `{}`", collection_path.display()))
        }
    }
}

fn normalize_record_paths(
    record: &mut reader::Record,
    db_path: &Path,
    songs: &Path,
    warn_artwork: bool,
) -> Result<PathBuf> {
    let (index, offset) = (record.index, record.offset);
    let context = || {
        format!(
            "{}: record {index}, byte offset {offset}",
            db_path.display()
        )
    };
    let folder = media::relative_path(&record.folder).with_context(context)?;
    let directory = songs.join(folder);
    let osu_file = media::relative_path(&record.osu_file).with_context(context)?;
    let metadata = record
        .beatmap
        .metadata
        .as_mut()
        .context("missing stable metadata")?;
    if let Some(audio) = &mut metadata.audio_file {
        *audio = media::relative_path(audio).with_context(context)?;
    }
    match media::background(&directory.join(osu_file)) {
        Ok(Some(background)) => {
            metadata.background_file =
                Some(media::relative_path(&background).with_context(context)?);
        }
        Err(error) if warn_artwork => eprintln!("{}: artwork unavailable: {error:#}", context()),
        Ok(None) | Err(_) => {}
    }
    Ok(directory)
}

fn count(db_path: &Path) -> Result<usize> {
    let (db_path, bytes, installation) = load_database(db_path)?;
    let songs = media::songs_directory(&installation)?;
    let count = reader::decode_with(&bytes, &db_path, |count: &mut usize, mut record| {
        normalize_record_paths(&mut record, &db_path, &songs, false)?;
        *count = count.checked_add(1).context("beatmap count overflow")?;
        Ok(())
    })?;
    read_collections(&installation)?;
    Ok(count)
}

struct Group {
    set: ImportedBeatmapSet,
    filenames: HashSet<String>,
}

fn import(db_path: &Path) -> Result<ImportedSnapshot> {
    let (db_path, bytes, installation) = load_database(db_path)?;
    let records = reader::decode(&bytes, &db_path)?;
    let collections = read_collections(&installation)?;
    let songs = media::songs_directory(&installation)?;
    let mut indexes = HashMap::<PathBuf, usize>::new();
    let mut groups = Vec::<Group>::new();
    for mut record in records {
        let directory = normalize_record_paths(&mut record, &db_path, &songs, true)?;
        let index = *indexes.entry(directory.clone()).or_insert_with(|| {
            let index = groups.len();
            groups.push(Group {
                set: ImportedBeatmapSet {
                    ranked_at_ms: None,
                    submitted_at_ms: None,
                    source: OsuKind::Stable,
                    online_id: record.online_id,
                    hash: None,
                    files: Vec::new(),
                    beatmaps: Vec::new(),
                },
                filenames: HashSet::new(),
            });
            index
        });
        let group = groups
            .get_mut(index)
            .context("missing stable folder group")?;
        if group.set.online_id != record.online_id {
            group.set.online_id = None;
        }
        if let Some(metadata) = &record.beatmap.metadata {
            if let Some(audio) = metadata.audio_file.as_deref() {
                add_file(group, &directory, audio);
            }
            if let Some(background) = metadata.background_file.as_deref() {
                add_file(group, &directory, background);
            }
        }
        group.set.beatmaps.push(record.beatmap);
    }
    Ok(ImportedSnapshot {
        beatmap_sets: groups.into_iter().map(|group| group.set).collect(),
        collections,
    })
}

fn add_file(group: &mut Group, directory: &Path, filename: &str) {
    if group.filenames.insert(filename.to_owned()) {
        group.set.files.push(RealmNamedFileUsage {
            filename: Some(filename.to_owned()),
            file: Some(RealmFile {
                hash: None,
                resolved_path: Some(directory.join(filename)),
            }),
        });
    }
}
