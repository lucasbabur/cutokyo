//! Portable timestamp value.

use std::fmt::{Display, Formatter};

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{ContractError, ErrorCode, Result};

/// An RFC 3339 timestamp preserved in its input representation.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct Timestamp(String);

impl Timestamp {
    /// Parses a timestamp and rejects non-RFC-3339 values at the boundary.
    ///
    /// # Errors
    ///
    /// Returns an invalid-input error when the value is not valid RFC 3339.
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        OffsetDateTime::parse(&value, &Rfc3339).map_err(|_| {
            ContractError::new(ErrorCode::InvalidInput, "timestamp must be valid RFC 3339")
                .at_field("timestamp", "RFC 3339", "redacted invalid timestamp")
        })?;
        Ok(Self(value))
    }

    /// Returns the original RFC 3339 representation.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns this instant as a Unix timestamp for ordering and interval checks.
    ///
    /// This cannot fail because construction and deserialization validate RFC 3339.
    #[must_use]
    pub fn unix_timestamp(&self) -> i64 {
        OffsetDateTime::parse(&self.0, &Rfc3339)
            .map_or(i64::MIN, time::OffsetDateTime::unix_timestamp)
    }

    /// Returns this instant in Unix nanoseconds, keeping sub-second precision
    /// for ordering events that share a second.
    #[must_use]
    pub fn unix_timestamp_nanos(&self) -> i128 {
        OffsetDateTime::parse(&self.0, &Rfc3339)
            .map_or(i128::MIN, time::OffsetDateTime::unix_timestamp_nanos)
    }

    /// Creates a canonical UTC timestamp from a Unix timestamp.
    ///
    /// # Errors
    ///
    /// Returns invalid input if the timestamp is outside the supported date range.
    pub fn from_unix_timestamp(value: i64) -> Result<Self> {
        let timestamp =
            OffsetDateTime::from_unix_timestamp(value).map_err(|_| {
                ContractError::new(ErrorCode::InvalidInput, "Unix timestamp is out of range")
                    .at_field("timestamp", "supported Unix timestamp", "out of range")
            })?;
        let formatted = timestamp
            .format(&Rfc3339)
            .map_err(|_| ContractError::new(ErrorCode::Internal, "timestamp formatting failed"))?;
        Ok(Self(formatted))
    }

    /// Creates a canonical UTC timestamp from Unix milliseconds, so events that
    /// share a second keep the order they happened in.
    ///
    /// # Errors
    ///
    /// Returns invalid input if the timestamp is outside the supported date range.
    pub fn from_unix_timestamp_millis(value: i64) -> Result<Self> {
        let timestamp = OffsetDateTime::from_unix_timestamp_nanos(i128::from(value) * 1_000_000)
            .map_err(|_| {
                ContractError::new(ErrorCode::InvalidInput, "Unix timestamp is out of range")
                    .at_field("timestamp", "supported Unix timestamp", "out of range")
            })?;
        let formatted = timestamp
            .format(&Rfc3339)
            .map_err(|_| ContractError::new(ErrorCode::Internal, "timestamp formatting failed"))?;
        Ok(Self(formatted))
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::parse(value).map_err(D::Error::custom)
    }
}

impl Display for Timestamp {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Timestamp;

    #[test]
    fn timestamp_requires_rfc3339() {
        assert!(Timestamp::parse("2026-09-19T10:00:00Z").is_ok());
        assert!(Timestamp::parse("yesterday").is_err());
        assert!(serde_json::from_str::<Timestamp>(r#""yesterday""#).is_err());
    }

    #[test]
    fn millisecond_timestamps_order_within_a_second() -> crate::Result<()> {
        let first = Timestamp::from_unix_timestamp_millis(1_796_956_557_120)?;
        let second = Timestamp::from_unix_timestamp_millis(1_796_956_557_567)?;
        assert_eq!(first.unix_timestamp(), second.unix_timestamp());
        assert!(first.unix_timestamp_nanos() < second.unix_timestamp_nanos());
        assert_eq!(second.as_str(), "2026-12-11T02:35:57.567Z");
        Ok(())
    }
}
