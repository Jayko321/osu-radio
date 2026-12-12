use crate::{
    entities::audio_mods,
    model::{AudioModsProfile, SourceType},
};
use anyhow::Result;
use sea_orm::{EntityTrait, Set, sea_query::OnConflict};
use std::collections::HashMap;

pub struct AudioModsRepository<'a> {
    pub(crate) connection: sea_orm::DatabaseExecutor<'a>,
}
impl AudioModsRepository<'_> {
    pub async fn set(&self, source: &SourceType, profile: AudioModsProfile) -> Result<()> {
        anyhow::ensure!(profile.is_valid(), "Invalid audio mods profile");
        audio_mods::Entity::insert(audio_mods::ActiveModel {
            audio_kind: Set(source.kind().to_owned()),
            source_location: Set(source.location().to_owned()),
            mode: Set(profile.mode.as_str().to_owned()),
            speed_percent: Set(i32::from(profile.speed_percent)),
            adjust_pitch: Set(profile.adjust_pitch),
        })
        .on_conflict(
            OnConflict::columns([
                audio_mods::Column::AudioKind,
                audio_mods::Column::SourceLocation,
            ])
            .update_columns([
                audio_mods::Column::Mode,
                audio_mods::Column::SpeedPercent,
                audio_mods::Column::AdjustPitch,
            ])
            .to_owned(),
        )
        .exec_without_returning(&self.connection)
        .await?;
        Ok(())
    }

    pub async fn delete(&self, source: &SourceType) -> Result<()> {
        audio_mods::Entity::delete_by_id((source.kind().to_owned(), source.location().to_owned()))
            .exec(&self.connection)
            .await?;
        Ok(())
    }

    pub async fn for_sources(
        &self,
        sources: &[SourceType],
    ) -> Result<HashMap<(String, String), AudioModsProfile>> {
        super::query_for_sources::<audio_mods::Entity, _>(
            &self.connection,
            audio_mods::Column::AudioKind,
            audio_mods::Column::SourceLocation,
            sources,
            |row| {
                let profile = decode_profile(&row.mode, row.speed_percent, row.adjust_pitch)?;
                Ok(((row.audio_kind, row.source_location), profile))
            },
        )
        .await
    }

    pub async fn for_audio_sources(&self, ids: &[i32]) -> Result<HashMap<i32, AudioModsProfile>> {
        super::query_for_audio_sources(
            &self.connection,
            "audio_mods",
            "t.mode, t.speed_percent, t.adjust_pitch",
            ids,
            |row| {
                decode_profile(
                    &row.try_get::<String>("", "mode")?,
                    row.try_get("", "speed_percent")?,
                    row.try_get("", "adjust_pitch")?,
                )
            },
        )
        .await
    }
}

pub(crate) fn decode_profile(
    mode: &str,
    speed_percent: i32,
    adjust_pitch: bool,
) -> Result<AudioModsProfile> {
    let profile = AudioModsProfile {
        mode: mode.parse()?,
        speed_percent: u16::try_from(speed_percent)?,
        adjust_pitch,
    };
    anyhow::ensure!(profile.is_valid(), "Invalid stored audio mods profile");
    Ok(profile)
}
