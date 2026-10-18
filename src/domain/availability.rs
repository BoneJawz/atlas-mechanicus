use chrono::{Datelike, NaiveDate, NaiveTime, Weekday as ChronoWeekday};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::fmt;

pub const DEFAULT_TIME_ZONE: &str = "America/Indianapolis";
const LAST_MINUTE_OF_DAY: u16 = 1439;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    pub const fn next(self) -> Self {
        match self {
            Self::Monday => Self::Tuesday,
            Self::Tuesday => Self::Wednesday,
            Self::Wednesday => Self::Thursday,
            Self::Thursday => Self::Friday,
            Self::Friday => Self::Saturday,
            Self::Saturday => Self::Sunday,
            Self::Sunday => Self::Monday,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Monday => 0,
            Self::Tuesday => 1,
            Self::Wednesday => 2,
            Self::Thursday => 3,
            Self::Friday => 4,
            Self::Saturday => 5,
            Self::Sunday => 6,
        }
    }

    fn from_chrono(day: ChronoWeekday) -> Self {
        match day {
            ChronoWeekday::Mon => Self::Monday,
            ChronoWeekday::Tue => Self::Tuesday,
            ChronoWeekday::Wed => Self::Wednesday,
            ChronoWeekday::Thu => Self::Thursday,
            ChronoWeekday::Fri => Self::Friday,
            ChronoWeekday::Sat => Self::Saturday,
            ChronoWeekday::Sun => Self::Sunday,
        }
    }
}

/// A normalized, inclusive minute range within a single calendar day.
/// Minutes are numbered from 00:00 (0) through 23:59 (1439).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DailyTimeRange {
    start_minute: u16,
    end_minute: u16,
}

impl DailyTimeRange {
    pub const fn start_minute(self) -> u16 {
        self.start_minute
    }

    pub const fn end_minute(self) -> u16 {
        self.end_minute
    }

    pub fn contains(&self, time: NaiveTime) -> bool {
        let minute = (time.hour() * 60 + time.minute()) as u16;
        (self.start_minute..=self.end_minute).contains(&minute)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct WeeklyAvailability {
    time_zone: Tz,
    unavailable_by_day: [Vec<DailyTimeRange>; 7],
}

impl WeeklyAvailability {
    pub fn new(time_zone: Tz) -> Self {
        Self {
            time_zone,
            unavailable_by_day: std::array::from_fn(|_| Vec::new()),
        }
    }

    pub const fn time_zone(&self) -> Tz {
        self.time_zone
    }

    pub fn set_time_zone(&mut self, time_zone: Tz) {
        self.time_zone = time_zone;
    }

    pub fn unavailable_on(&self, weekday: Weekday) -> &[DailyTimeRange] {
        &self.unavailable_by_day[weekday.index()]
    }

    /// Adds a local-time range. If the end is earlier than the start, the
    /// range crosses midnight and is split across the two calendar days.
    /// Ranges are kept sorted and overlapping or adjacent ranges are merged.
    pub fn add_unavailable_period(
        &mut self,
        weekday: Weekday,
        start: NaiveTime,
        end: NaiveTime,
    ) -> Result<(), AvailabilityError> {
        let start = minute_of_day(start)?;
        let end = minute_of_day(end)?;
        if start == end {
            return Err(AvailabilityError::EmptyTimeRange);
        }

        if start < end {
            self.insert_daily_range(weekday, start, end);
        } else {
            self.insert_daily_range(weekday, start, LAST_MINUTE_OF_DAY);
            self.insert_daily_range(weekday.next(), 0, end);
        }
        Ok(())
    }

    pub fn add_all_day_off(&mut self, weekday: Weekday) {
        self.insert_daily_range(weekday, 0, LAST_MINUTE_OF_DAY);
    }

    /// Removes one normalized interval from a day, by its zero-based index.
    pub fn remove_unavailable_period(
        &mut self,
        weekday: Weekday,
        index: usize,
    ) -> Option<DailyTimeRange> {
        let periods = &mut self.unavailable_by_day[weekday.index()];
        (index < periods.len()).then(|| periods.remove(index))
    }

    /// Checks a local wall-clock point against the weekly unavailable ranges.
    pub fn is_unavailable(&self, date: NaiveDate, time: NaiveTime) -> bool {
        let weekday = Weekday::from_chrono(date.weekday());
        self.unavailable_on(weekday)
            .iter()
            .any(|range| range.contains(time))
    }

    pub(crate) fn validate(&self) -> Result<(), AvailabilityError> {
        for periods in &self.unavailable_by_day {
            for (index, period) in periods.iter().enumerate() {
                if period.start_minute > period.end_minute || period.end_minute > LAST_MINUTE_OF_DAY
                {
                    return Err(AvailabilityError::InvalidStoredRange);
                }
                if index > 0
                    && periods[index - 1].end_minute.saturating_add(1) >= period.start_minute
                {
                    return Err(AvailabilityError::InvalidStoredRange);
                }
            }
        }
        Ok(())
    }

    fn insert_daily_range(&mut self, weekday: Weekday, start_minute: u16, end_minute: u16) {
        let periods = &mut self.unavailable_by_day[weekday.index()];
        periods.push(DailyTimeRange {
            start_minute,
            end_minute,
        });
        periods.sort_unstable_by_key(|range| range.start_minute);

        let mut merged: Vec<DailyTimeRange> = Vec::with_capacity(periods.len());
        for range in periods.drain(..) {
            if let Some(last) = merged.last_mut() {
                if range.start_minute <= last.end_minute.saturating_add(1) {
                    last.end_minute = last.end_minute.max(range.end_minute);
                    continue;
                }
            }
            merged.push(range);
        }
        *periods = merged;
    }
}

impl Default for WeeklyAvailability {
    fn default() -> Self {
        let time_zone = DEFAULT_TIME_ZONE
            .parse::<Tz>()
            .expect("the configured default time zone must be valid");
        Self::new(time_zone)
    }
}

fn minute_of_day(time: NaiveTime) -> Result<u16, AvailabilityError> {
    if time.second() != 0 || time.nanosecond() != 0 {
        return Err(AvailabilityError::TimeMustUseWholeMinutes);
    }
    Ok((time.hour() * 60 + time.minute()) as u16)
}

fn time_from_minute(minute: u16) -> NaiveTime {
    NaiveTime::from_hms_opt(u32::from(minute / 60), u32::from(minute % 60), 0)
        .expect("validated minute of day is in range")
}

impl DailyTimeRange {
    pub fn start_time(self) -> NaiveTime {
        time_from_minute(self.start_minute)
    }

    pub fn end_time(self) -> NaiveTime {
        time_from_minute(self.end_minute)
    }
}

use chrono::Timelike;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AvailabilityError {
    EmptyTimeRange,
    TimeMustUseWholeMinutes,
    InvalidStoredRange,
}

impl fmt::Display for AvailabilityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTimeRange => formatter.write_str("start and end times must differ"),
            Self::TimeMustUseWholeMinutes => {
                formatter.write_str("unavailable times must use whole minutes")
            }
            Self::InvalidStoredRange => formatter.write_str("stored daily time range is invalid"),
        }
    }
}

impl std::error::Error for AvailabilityError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).unwrap()
    }

    fn range(start: u32, end: u32) -> (u16, u16) {
        let start = at(start / 60, start % 60);
        let end = at(end / 60, end % 60);
        (minute_of_day(start).unwrap(), minute_of_day(end).unwrap())
    }

    #[test]
    fn splits_overnight_periods_into_normalized_daily_ranges() {
        let mut availability = WeeklyAvailability::default();
        availability
            .add_unavailable_period(Weekday::Monday, at(17, 0), at(8, 0))
            .unwrap();

        assert_eq!(
            availability
                .unavailable_on(Weekday::Monday)
                .iter()
                .map(|range| (range.start_minute(), range.end_minute()))
                .collect::<Vec<_>>(),
            vec![range(17 * 60, 23 * 60 + 59)]
        );
        assert_eq!(
            availability
                .unavailable_on(Weekday::Tuesday)
                .iter()
                .map(|range| (range.start_minute(), range.end_minute()))
                .collect::<Vec<_>>(),
            vec![range(0, 8 * 60)]
        );
    }

    #[test]
    fn merges_overlapping_or_adjacent_periods() {
        let mut availability = WeeklyAvailability::default();
        availability
            .add_unavailable_period(Weekday::Monday, at(17, 0), at(20, 0))
            .unwrap();
        availability
            .add_unavailable_period(Weekday::Monday, at(19, 0), at(23, 59))
            .unwrap();
        availability
            .add_unavailable_period(Weekday::Monday, at(8, 0), at(9, 0))
            .unwrap();
        availability
            .add_unavailable_period(Weekday::Monday, at(9, 1), at(10, 0))
            .unwrap();

        let ranges = availability
            .unavailable_on(Weekday::Monday)
            .iter()
            .map(|range| (range.start_minute(), range.end_minute()))
            .collect::<Vec<_>>();
        assert_eq!(
            ranges,
            vec![range(8 * 60, 10 * 60), range(17 * 60, 23 * 60 + 59)]
        );
    }

    #[test]
    fn all_day_block_and_time_lookup_work_at_minute_resolution() {
        let mut availability = WeeklyAvailability::default();
        availability.add_all_day_off(Weekday::Saturday);
        let tuesday = NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
        let saturday = NaiveDate::from_ymd_opt(2026, 10, 24).unwrap();
        assert!(availability.is_unavailable(saturday, at(23, 59)));
        assert!(!availability.is_unavailable(tuesday, at(23, 59)));
    }
}
