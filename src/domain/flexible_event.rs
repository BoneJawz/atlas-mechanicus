use super::AssociationId;
use chrono::{DateTime, Timelike, Utc};
use std::fmt;
use std::time::Duration;
use uuid::Uuid;

const SLOT_SECONDS: u64 = 30 * 60;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FlexibleEventId(Uuid);

impl FlexibleEventId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
    pub const fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
    pub const fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl Default for FlexibleEventId {
    fn default() -> Self {
        Self::new()
    }
}

/// A date-specific event that must fit inside its entered time window.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlexibleEvent {
    id: FlexibleEventId,
    title: String,
    window_start: DateTime<Utc>,
    window_end: DateTime<Utc>,
    duration: Duration,
    association_id: Option<AssociationId>,
}

impl FlexibleEvent {
    pub fn new(
        title: impl Into<String>,
        window_start: DateTime<Utc>,
        window_end: DateTime<Utc>,
        duration: Duration,
        association_id: Option<AssociationId>,
    ) -> Result<Self, FlexibleEventError> {
        let title = title.into().trim().to_owned();
        if title.is_empty() {
            return Err(FlexibleEventError::EmptyTitle);
        }
        if window_start >= window_end {
            return Err(FlexibleEventError::InvalidWindow);
        }
        if window_start.second() != 0
            || window_start.nanosecond() != 0
            || window_end.second() != 0
            || window_end.nanosecond() != 0
        {
            return Err(FlexibleEventError::TimesMustUseWholeMinutes);
        }
        if duration.is_zero()
            || !duration.as_secs().is_multiple_of(SLOT_SECONDS)
            || duration.subsec_nanos() != 0
        {
            return Err(FlexibleEventError::DurationMustUseThirtyMinuteIncrements);
        }
        Ok(Self {
            id: FlexibleEventId::new(),
            title,
            window_start,
            window_end,
            duration,
            association_id,
        })
    }

    pub(crate) fn restore(
        id: FlexibleEventId,
        title: String,
        window_start: DateTime<Utc>,
        window_end: DateTime<Utc>,
        duration: Duration,
        association_id: Option<AssociationId>,
    ) -> Result<Self, FlexibleEventError> {
        let mut event = Self::new(title, window_start, window_end, duration, association_id)?;
        event.id = id;
        Ok(event)
    }

    pub const fn id(&self) -> FlexibleEventId {
        self.id
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub const fn window_start(&self) -> DateTime<Utc> {
        self.window_start
    }
    pub const fn window_end(&self) -> DateTime<Utc> {
        self.window_end
    }
    pub const fn duration(&self) -> Duration {
        self.duration
    }
    pub const fn association_id(&self) -> Option<AssociationId> {
        self.association_id
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlexibleEventError {
    EmptyTitle,
    InvalidWindow,
    TimesMustUseWholeMinutes,
    DurationMustUseThirtyMinuteIncrements,
}

impl fmt::Display for FlexibleEventError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTitle => f.write_str("flexible event title cannot be empty"),
            Self::InvalidWindow => f.write_str("flexible event window end must be after its start"),
            Self::TimesMustUseWholeMinutes => {
                f.write_str("flexible event window must use whole minutes")
            }
            Self::DurationMustUseThirtyMinuteIncrements => {
                f.write_str("flexible event duration must be a positive multiple of 30 minutes")
            }
        }
    }
}

impl std::error::Error for FlexibleEventError {}
