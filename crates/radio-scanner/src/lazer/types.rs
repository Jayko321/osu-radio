use std::path::PathBuf;

use anyhow::{Context, Result};
use radio_core::{
    OsuKind,
    import_types::{
        BeatmapMetadata, BeatmapStatus, ImportedBeatmap, ImportedBeatmapSet, ImportedCollection,
        RealmFile, RealmNamedFileUsage, RealmUser,
    },
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
enum LazerSource {
    Lazer,
}

#[derive(Debug, Deserialize)]
struct LazerBeatmapSetRecord {
    source: LazerSource,
    online_id: Option<i32>,
    hash: Option<String>,
    ranked_at_ms: Option<i64>,
    submitted_at_ms: Option<i64>,
    #[serde(default)]
    files: Vec<LazerRealmNamedFileUsage>,
    beatmaps: Vec<LazerBeatmapRecord>,
}

#[derive(Debug, Deserialize)]
struct LazerBeatmapRecord {
    osu_last_played_at_ms: Option<i64>,
    stars: Option<f64>,
    status: Option<i32>,
    md5_hash: Option<String>,
    difficulty_name: Option<String>,
    bpm: Option<f64>,
    hash: Option<String>,
    metadata: Option<LazerBeatmapMetadata>,
}

#[derive(Debug, Deserialize)]
struct LazerBeatmapMetadata {
    title: Option<String>,
    title_unicode: Option<String>,
    artist: Option<String>,
    artist_unicode: Option<String>,
    author: Option<LazerRealmUser>,
    source: Option<String>,
    tags: Option<String>,
    #[serde(default)]
    user_tags: Vec<String>,
    preview_time: Option<i32>,
    audio_file: Option<String>,
    background_file: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LazerRealmNamedFileUsage {
    filename: Option<String>,
    file: Option<LazerRealmFile>,
}

#[derive(Debug, Deserialize)]
struct LazerRealmFile {
    hash: Option<String>,
    resolved_path: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct LazerRealmUser {
    online_id: Option<i32>,
    username: Option<String>,
    country_code: Option<String>,
}

#[cfg(test)]
pub(crate) fn parse_lazer_beatmap_set_line(line: &str) -> Result<ImportedBeatmapSet> {
    let record: LazerBeatmapSetRecord =
        serde_json::from_str(line).context("failed to parse osu!lazer beatmap set JSON")?;
    record.try_into()
}

#[derive(Deserialize)]
struct LazerCollectionRecord {
    id: String,
    name: String,
    beatmap_md5_hashes: Vec<String>,
}

pub(crate) enum LazerRecord {
    BeatmapSet(ImportedBeatmapSet),
    Collection(ImportedCollection),
}

pub(crate) fn parse_lazer_line(line: &str) -> Result<LazerRecord> {
    let value: serde_json::Value =
        serde_json::from_str(line).context("invalid Realm helper JSON")?;
    match value.get("type") {
        None => {
            let record: LazerBeatmapSetRecord = serde_json::from_value(value)
                .context("failed to parse osu!lazer beatmap set JSON")?;
            Ok(LazerRecord::BeatmapSet(record.try_into()?))
        }
        Some(serde_json::Value::String(kind)) if kind == "collection" => {
            let record: LazerCollectionRecord =
                serde_json::from_value(value).context("invalid osu!lazer collection JSON")?;
            let id = record.id;
            anyhow::ensure!(
                id.len() == 36
                    && id.bytes().enumerate().all(|(index, byte)| {
                        if matches!(index, 8 | 13 | 18 | 23) {
                            byte == b'-'
                        } else {
                            byte.is_ascii_hexdigit()
                        }
                    }),
                "invalid osu!lazer collection Guid"
            );
            Ok(LazerRecord::Collection(ImportedCollection {
                source_id: id.to_ascii_lowercase(),
                name: record.name,
                beatmap_md5_hashes: record
                    .beatmap_md5_hashes
                    .iter()
                    .map(|hash| crate::normalize_md5(hash))
                    .collect::<Result<_>>()?,
            }))
        }
        _ => anyhow::bail!("unknown Realm helper record type"),
    }
}

impl TryFrom<LazerBeatmapSetRecord> for ImportedBeatmapSet {
    type Error = anyhow::Error;

    fn try_from(record: LazerBeatmapSetRecord) -> Result<Self> {
        let LazerBeatmapSetRecord {
            source,
            online_id,
            hash,
            ranked_at_ms,
            submitted_at_ms,
            files,
            beatmaps,
        } = record;

        Ok(Self {
            source: match source {
                LazerSource::Lazer => OsuKind::Lazer,
            },
            online_id,
            hash,
            ranked_at_ms,
            submitted_at_ms,
            files: files.into_iter().map(Into::into).collect(),
            beatmaps: beatmaps
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_>>()?,
        })
    }
}

#[allow(clippy::float_cmp)] // -1 is the exact source sentinel.
impl TryFrom<LazerBeatmapRecord> for ImportedBeatmap {
    type Error = anyhow::Error;

    fn try_from(record: LazerBeatmapRecord) -> Result<Self> {
        Ok(Self {
            osu_last_played_at_ms: record.osu_last_played_at_ms,
            stars: record.stars.filter(|&stars| stars != -1.0),
            status: match record.status {
                Some(-4) => Some(BeatmapStatus::LocallyModified),
                Some(-2) => Some(BeatmapStatus::Graveyard),
                Some(-1) => Some(BeatmapStatus::Wip),
                Some(0) => Some(BeatmapStatus::Pending),
                Some(1) => Some(BeatmapStatus::Ranked),
                Some(2) => Some(BeatmapStatus::Approved),
                Some(3) => Some(BeatmapStatus::Qualified),
                Some(4) => Some(BeatmapStatus::Loved),
                _ => None,
            },
            difficulty_name: record.difficulty_name,
            md5_hash: record
                .md5_hash
                .as_deref()
                .map(crate::normalize_md5)
                .transpose()?,
            bpm: record.bpm,
            hash: record.hash,
            metadata: record.metadata.map(Into::into),
        })
    }
}

impl From<LazerBeatmapMetadata> for BeatmapMetadata {
    fn from(metadata: LazerBeatmapMetadata) -> Self {
        Self {
            title: metadata.title,
            title_unicode: metadata.title_unicode,
            artist: metadata.artist,
            artist_unicode: metadata.artist_unicode,
            author: metadata.author.map(Into::into),
            source: metadata.source,
            tags: metadata.tags,
            user_tags: metadata.user_tags,
            preview_time: metadata.preview_time,
            audio_file: metadata.audio_file,
            background_file: metadata.background_file,
        }
    }
}

impl From<LazerRealmNamedFileUsage> for RealmNamedFileUsage {
    fn from(usage: LazerRealmNamedFileUsage) -> Self {
        Self {
            filename: usage.filename,
            file: usage.file.map(Into::into),
        }
    }
}

impl From<LazerRealmFile> for RealmFile {
    fn from(file: LazerRealmFile) -> Self {
        Self {
            hash: file.hash,
            resolved_path: file.resolved_path,
        }
    }
}

impl From<LazerRealmUser> for RealmUser {
    fn from(user: LazerRealmUser) -> Self {
        Self {
            online_id: user.online_id,
            username: user.username,
            country_code: user.country_code,
        }
    }
}
