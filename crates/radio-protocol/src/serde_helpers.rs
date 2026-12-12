use serde::{Deserialize, Deserializer};

/// Distinguishes an absent JSON field from one explicitly supplied
/// (including `null` for `Option<Option<T>>`, or rejecting `null` for `Option<T>`).
pub fn deserialize_present<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Requires a nullable JSON field to be explicitly present (either a value or `null`).
pub fn required_nullable<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// Deserializes an integer volume percentage in `0..=100`.
pub fn volume_percent<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    let percent = u8::deserialize(deserializer)?;
    if percent > 100 {
        return Err(serde::de::Error::custom("Volume exceeds 100%"));
    }
    Ok(percent)
}

/// Deserializes an optional integer volume percentage in `0..=100`.
pub fn optional_volume_percent<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u8>, D::Error> {
    let percent = Option::<u8>::deserialize(deserializer)?;
    if percent.is_some_and(|value| value > 100) {
        return Err(serde::de::Error::custom("Volume exceeds 100%"));
    }
    Ok(percent)
}
