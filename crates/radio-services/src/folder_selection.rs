//! Read-only previews and atomic registration/import for folder selection.
use crate::{OsuInstallationService, RegisterFolderError, RegisteredInstallation, UserDataService};
use radio_core::{
    OsuKind, OsuMarker,
    import_types::{ImportedBeatmapSet, ImportedCollection, ImportedSnapshot},
};
pub use radio_scanner::discovery::{DiscoveryDepth, DiscoveryOptions};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub struct FolderCandidate {
    pub marker: OsuMarker,
    pub registered_id: Option<i32>,
}

/// Owns the scanner stream: dropping the HTTP body also cancels its walk.
pub struct FolderDiscovery {
    discovery: radio_scanner::discovery::Discovery,
    registered: HashMap<PathBuf, i32>,
}
impl FolderDiscovery {
    pub async fn next(&mut self) -> Option<FolderCandidate> {
        let mut marker = self.discovery.next().await?;
        marker.marker_path = resolved_path(&marker.marker_path);
        marker.root_path = marker.marker_path.parent()?.to_path_buf();
        Some(FolderCandidate {
            registered_id: self.registered.get(&marker.marker_path).copied(),
            marker,
        })
    }
}

pub(crate) fn resolved_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl OsuInstallationService<'_> {
    pub async fn discover_folders(
        &self,
        options: DiscoveryOptions,
    ) -> anyhow::Result<FolderDiscovery> {
        let registered = self
            .all()
            .await?
            .into_iter()
            .map(|folder| (resolved_path(&folder.marker_path), folder.id))
            .collect();
        Ok(FolderDiscovery {
            discovery: radio_scanner::discovery::discover(options),
            registered,
        })
    }

    pub async fn folder_metadata(
        &self,
        marker_path: PathBuf,
    ) -> Result<usize, RegisterFolderError> {
        let marker = resolve_marker(&marker_path)?;
        let count = radio_scanner::count_beatmaps(marker)
            .await
            .map_err(RegisterFolderError::Failed)?;
        Ok(count)
    }

    pub async fn import_folder(
        &self,
        marker_path: PathBuf,
    ) -> Result<RegisteredInstallation, RegisterFolderError> {
        let marker = resolve_marker(&marker_path)?;
        // An already registered source must not be read or have its snapshot replaced.
        if let Some(folder) = self
            .all()
            .await
            .map_err(RegisterFolderError::Failed)?
            .into_iter()
            .find(|folder| resolved_path(&folder.marker_path) == marker.marker_path)
        {
            return Ok(RegisteredInstallation::AlreadyRegistered(folder));
        }
        let snapshot = radio_scanner::import_snapshot(marker.clone())
            .await
            .map_err(RegisterFolderError::Failed)?;
        self.register_imported_snapshot(&marker, &snapshot)
            .await
            .map_err(RegisterFolderError::Failed)
    }

    /// Source reading precedes this transaction; registration and its snapshot commit together.
    pub async fn register_snapshot(
        &self,
        marker: &OsuMarker,
        imported: &[ImportedBeatmapSet],
    ) -> anyhow::Result<RegisteredInstallation> {
        self.register_snapshot_parts(marker, imported, &[]).await
    }

    pub async fn register_imported_snapshot(
        &self,
        marker: &OsuMarker,
        imported: &ImportedSnapshot,
    ) -> anyhow::Result<RegisteredInstallation> {
        self.register_snapshot_parts(marker, &imported.beatmap_sets, &imported.collections)
            .await
    }

    async fn register_snapshot_parts(
        &self,
        marker: &OsuMarker,
        beatmap_sets: &[ImportedBeatmapSet],
        collections: &[ImportedCollection],
    ) -> anyhow::Result<RegisteredInstallation> {
        let durations = crate::osu_installation::prepare_durations(beatmap_sets).await?;
        let transaction = self.database.begin().await?;
        UserDataService::lock(transaction.user_data()).await?;
        // Repeat identity matching under the writer lock for concurrent imports and legacy aliases.
        let target = resolved_path(&marker.marker_path);
        let existing = transaction
            .osu_installations()
            .all()
            .await?
            .into_iter()
            .find(|folder| resolved_path(&folder.marker_path) == target);
        let registered = if let Some(folder) = existing {
            RegisteredInstallation::AlreadyRegistered(folder)
        } else {
            transaction
                .osu_installations()
                .register(marker, None)
                .await?
        };
        let result = if registered.was_created() {
            let id = registered.installation().id;
            Self::replace_snapshot_parts_in(
                &transaction,
                id,
                beatmap_sets,
                collections,
                &durations,
            )
            .await?;
            let folder = transaction
                .osu_installations()
                .get(id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("Imported installation disappeared"))?;
            RegisteredInstallation::Created(folder)
        } else {
            registered
        };
        transaction.commit().await?;
        Ok(result)
    }
    /// Read the complete source first; recheck its persisted identity before any replacement.
    pub async fn reimport_folder(
        &self,
        id: i32,
    ) -> Result<Option<crate::model::OsuInstallation>, RegisterFolderError> {
        let Some(folder) = self.get(id).await.map_err(RegisterFolderError::Failed)? else {
            return Ok(None);
        };
        let marker = resolve_marker(&folder.marker_path)?;
        let snapshot = radio_scanner::import_snapshot(marker.clone())
            .await
            .map_err(RegisterFolderError::Failed)?;
        self.reimport_snapshot(id, &marker, &snapshot)
            .await
            .map_err(RegisterFolderError::Failed)
    }

    pub(super) async fn reimport_snapshot(
        &self,
        id: i32,
        marker: &OsuMarker,
        imported: &ImportedSnapshot,
    ) -> anyhow::Result<Option<crate::model::OsuInstallation>> {
        let durations = crate::osu_installation::prepare_durations(&imported.beatmap_sets).await?;
        let transaction = self.database.begin().await?;
        UserDataService::lock(transaction.user_data()).await?;
        let Some(folder) = transaction.osu_installations().get(id).await? else {
            return Ok(None);
        };
        anyhow::ensure!(
            folder.kind == marker.kind && resolved_path(&folder.marker_path) == marker.marker_path,
            "Registered source changed during import"
        );
        Self::replace_imported_snapshot_in(&transaction, id, imported, &durations).await?;
        let folder = transaction.osu_installations().get(id).await?;
        transaction.commit().await?;
        Ok(folder)
    }
}

fn resolve_marker(path: &Path) -> Result<OsuMarker, RegisterFolderError> {
    if !path.is_absolute() {
        return Err(RegisterFolderError::RelativePath(path.to_path_buf()));
    }
    let marker_path = std::fs::canonicalize(path)
        .map_err(|_| RegisterFolderError::NotAnOsuFolder(path.to_path_buf()))?;
    let kind = match marker_path.file_name().and_then(|name| name.to_str()) {
        Some("osu!.db") => OsuKind::Stable,
        Some("client.realm") => OsuKind::Lazer,
        _ => return Err(RegisterFolderError::NotAnOsuFolder(path.to_path_buf())),
    };
    if !marker_path.is_file() {
        return Err(RegisterFolderError::NotAnOsuFolder(path.to_path_buf()));
    }
    let root_path = marker_path
        .parent()
        .ok_or_else(|| RegisterFolderError::NotAnOsuFolder(path.to_path_buf()))?
        .to_path_buf();
    Ok(OsuMarker {
        kind,
        root_path,
        marker_path,
    })
}
