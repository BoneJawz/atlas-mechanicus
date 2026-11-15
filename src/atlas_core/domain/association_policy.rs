use super::{AssociationId, DailyTimeRange, Weekday};
use chrono::{Datelike, NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};

/// The hard scheduling rule applied to an association during a recurring window.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum AssociationWindowType {
    HardAllowed,
    HardForbidden,
}

/// Optional recurring scheduling rules for one association.
///
/// An empty allowed-window set means unrestricted by association policy. Any
/// forbidden windows still apply. Global unavailable periods are resolved
/// separately by `WeeklyAvailability`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AssociationPolicy {
    association_id: AssociationId,
    allowed_by_day: [Vec<DailyTimeRange>; 7],
    forbidden_by_day: [Vec<DailyTimeRange>; 7],
}

impl AssociationPolicy {
    pub fn new(association_id: AssociationId) -> Self {
        Self {
            association_id,
            allowed_by_day: std::array::from_fn(|_| Vec::new()),
            forbidden_by_day: std::array::from_fn(|_| Vec::new()),
        }
    }

    pub const fn association_id(&self) -> AssociationId {
        self.association_id
    }

    pub fn windows_on(&self, kind: AssociationWindowType, weekday: Weekday) -> &[DailyTimeRange] {
        match kind {
            AssociationWindowType::HardAllowed => &self.allowed_by_day[weekday.index()],
            AssociationWindowType::HardForbidden => &self.forbidden_by_day[weekday.index()],
        }
    }

    pub fn has_allowed_windows(&self) -> bool {
        self.allowed_by_day.iter().any(|day| !day.is_empty())
    }

    pub fn is_allowed(&self, weekday: Weekday, time: NaiveTime) -> bool {
        let allowed = self.windows_on(AssociationWindowType::HardAllowed, weekday);
        let forbidden = self.windows_on(AssociationWindowType::HardForbidden, weekday);
        (!self.has_allowed_windows() || allowed.iter().any(|range| range.contains(time)))
            && !forbidden.iter().any(|range| range.contains(time))
    }

    pub fn is_allowed_at(&self, date: NaiveDate, time: NaiveTime) -> bool {
        self.is_allowed(Weekday::from_chrono(date.weekday()), time)
    }

    pub fn add_window(
        &mut self,
        kind: AssociationWindowType,
        weekday: Weekday,
        start: NaiveTime,
        end: NaiveTime,
    ) -> Result<(), super::AvailabilityError> {
        let start = super::availability::minute_of_day(start)?;
        let end = super::availability::minute_of_day(end)?;
        if start == end {
            return Err(super::AvailabilityError::EmptyTimeRange);
        }
        let target = match kind {
            AssociationWindowType::HardAllowed => &mut self.allowed_by_day,
            AssociationWindowType::HardForbidden => &mut self.forbidden_by_day,
        };
        if start < end {
            super::availability::insert_normalized_range(&mut target[weekday.index()], start, end);
        } else {
            super::availability::insert_normalized_range(
                &mut target[weekday.index()],
                start,
                super::availability::MINUTES_PER_DAY,
            );
            if end > 0 {
                super::availability::insert_normalized_range(
                    &mut target[weekday.next().index()],
                    0,
                    end,
                );
            }
        }
        Ok(())
    }

    pub fn add_all_day(&mut self, kind: AssociationWindowType, weekday: Weekday) {
        let target = match kind {
            AssociationWindowType::HardAllowed => &mut self.allowed_by_day,
            AssociationWindowType::HardForbidden => &mut self.forbidden_by_day,
        };
        super::availability::insert_normalized_range(
            &mut target[weekday.index()],
            0,
            super::availability::MINUTES_PER_DAY,
        );
    }

    pub fn remove_window(
        &mut self,
        kind: AssociationWindowType,
        weekday: Weekday,
        index: usize,
    ) -> Option<DailyTimeRange> {
        let periods = match kind {
            AssociationWindowType::HardAllowed => &mut self.allowed_by_day[weekday.index()],
            AssociationWindowType::HardForbidden => &mut self.forbidden_by_day[weekday.index()],
        };
        (index < periods.len()).then(|| periods.remove(index))
    }

    pub(crate) fn validate(&self) -> Result<(), super::AvailabilityError> {
        for periods in self.allowed_by_day.iter().chain(&self.forbidden_by_day) {
            super::availability::validate_ranges(periods)?;
        }
        Ok(())
    }

    pub fn clear_windows(&mut self, kind: AssociationWindowType) {
        let periods = match kind {
            AssociationWindowType::HardAllowed => &mut self.allowed_by_day,
            AssociationWindowType::HardForbidden => &mut self.forbidden_by_day,
        };
        for day in periods {
            day.clear();
        }
    }

    pub(crate) fn from_legacy(
        association_id: AssociationId,
        allowed: [Vec<DailyTimeRange>; 7],
        forbidden: [Vec<DailyTimeRange>; 7],
    ) -> Self {
        let normalize = |days: [Vec<DailyTimeRange>; 7]| {
            days.map(|ranges| {
                ranges
                    .into_iter()
                    .map(|range| {
                        if range.start_minute() == 0 && range.end_minute() == 1439 {
                            DailyTimeRange::from_minutes(0, super::availability::MINUTES_PER_DAY)
                        } else {
                            range
                        }
                    })
                    .collect()
            })
        };
        Self {
            association_id,
            allowed_by_day: normalize(allowed),
            forbidden_by_day: normalize(forbidden),
        }
    }
}
