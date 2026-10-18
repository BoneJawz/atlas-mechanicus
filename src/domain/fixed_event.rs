use super::AssociationId;
use chrono::{DateTime, Timelike, Utc};
use std::fmt;

/// A date-specific reservation with an exact UTC interval.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixedEvent {
    title: String,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    association_id: Option<AssociationId>,
}

impl FixedEvent {
    pub fn new(
        title: impl Into<String>,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        association_id: Option<AssociationId>,
    ) -> Result<Self, FixedEventError> {
        let title = title.into().trim().to_owned();
        if title.is_empty() {
            return Err(FixedEventError::EmptyTitle);
        }
        if start >= end {
            return Err(FixedEventError::InvalidInterval);
        }
        if !is_minute_aligned(start) || !is_minute_aligned(end) {
            return Err(FixedEventError::TimesMustUseWholeMinutes);
        }
        Ok(Self {
            title,
            start,
            end,
            association_id,
        })
    }

    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn start(&self) -> DateTime<Utc> {
        self.start
    }
    pub fn end(&self) -> DateTime<Utc> {
        self.end
    }
    pub const fn association_id(&self) -> Option<AssociationId> {
        self.association_id
    }
}

fn is_minute_aligned(value: DateTime<Utc>) -> bool {
    value.second() == 0 && value.nanosecond() == 0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FixedEventError {
    EmptyTitle,
    InvalidInterval,
    TimesMustUseWholeMinutes,
}

impl fmt::Display for FixedEventError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTitle => f.write_str("fixed event title cannot be empty"),
            Self::InvalidInterval => f.write_str("fixed event end must be after its start"),
            Self::TimesMustUseWholeMinutes => {
                f.write_str("fixed event times must use whole minutes")
            }
        }
    }
}

impl std::error::Error for FixedEventError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::AssociationId;
    use chrono::TimeZone;

    #[test]
    fn validates_interval_and_association() {
        let start = Utc.with_ymd_and_hms(2026, 10, 21, 9, 0, 0).unwrap();
        let end = Utc.with_ymd_and_hms(2026, 10, 21, 10, 30, 0).unwrap();
        let association_id = AssociationId::new();
        let event = FixedEvent::new("Work meeting", start, end, Some(association_id)).unwrap();
        assert_eq!(event.title(), "Work meeting");
        assert_eq!(event.end() - event.start(), chrono::Duration::minutes(90));
        assert_eq!(
            FixedEvent::new("bad", end, start, None).unwrap_err(),
            FixedEventError::InvalidInterval
        );
    }
}
