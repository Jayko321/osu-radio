use crate::{entities::audio_volume, model::SourceType};
use anyhow::Result;
use sea_orm::{EntityTrait, Set, sea_query::OnConflict};
use std::collections::HashMap;

pub struct AudioVolumeRepository<'a> {
    pub(crate) connection: sea_orm::DatabaseExecutor<'a>,
}
impl AudioVolumeRepository<'_> {
    pub async fn set(&self, source: &SourceType, percent: u8) -> Result<()> {
        anyhow::ensure!(percent <= 100, "Volume must be between 0 and 100");
        audio_volume::Entity::insert(audio_volume::ActiveModel {
            audio_kind: Set(source.kind().to_owned()),
            source_location: Set(source.location().to_owned()),
            volume_percent: Set(i32::from(percent)),
        })
        .on_conflict(
            OnConflict::columns([
                audio_volume::Column::AudioKind,
                audio_volume::Column::SourceLocation,
            ])
            .update_column(audio_volume::Column::VolumePercent)
            .to_owned(),
        )
        .exec_without_returning(&self.connection)
        .await?;
        Ok(())
    }

    pub async fn delete(&self, source: &SourceType) -> Result<()> {
        audio_volume::Entity::delete_by_id((
            source.kind().to_owned(),
            source.location().to_owned(),
        ))
        .exec(&self.connection)
        .await?;
        Ok(())
    }

    pub async fn for_sources(
        &self,
        sources: &[SourceType],
    ) -> Result<HashMap<(String, String), u8>> {
        super::query_for_sources::<audio_volume::Entity, _>(
            &self.connection,
            audio_volume::Column::AudioKind,
            audio_volume::Column::SourceLocation,
            sources,
            |row| {
                Ok((
                    (row.audio_kind, row.source_location),
                    u8::try_from(row.volume_percent)?,
                ))
            },
        )
        .await
    }

    pub async fn for_audio_sources(&self, ids: &[i32]) -> Result<HashMap<i32, u8>> {
        super::query_for_audio_sources(
            &self.connection,
            "audio_volume",
            "t.volume_percent",
            ids,
            |row| {
                let percent: i32 = row.try_get("", "volume_percent")?;
                Ok(u8::try_from(percent)?)
            },
        )
        .await
    }
}
