//! Deterministic weekly task selection and placement.
//!
//! This module is independent of persistence and the terminal interface. It
//! receives an immutable planning snapshot and returns a schedule proposal.

use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone,
    Utc,
};
use chrono_tz::Tz;
use std::time::Duration;

use crate::domain::{DeadlineKind, Task, TaskId, TaskStatus, WeeklyAvailability};

#[derive(Clone, Copy, Debug, Default)]
pub struct WeeklyOptimizer;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduledTask {
    task_id: TaskId,
    title: String,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
}

impl ScheduledTask {
    pub const fn task_id(&self) -> TaskId {
        self.task_id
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
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnscheduledReason {
    NoEstimate,
    AlreadyCompleted,
    Cancelled,
    CannotFitWithinWeekAndHardDeadline,
    LeftOutToMaximizeTaskCount,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnscheduledTask {
    task_id: TaskId,
    title: String,
    reason: UnscheduledReason,
}

impl UnscheduledTask {
    pub const fn task_id(&self) -> TaskId {
        self.task_id
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub const fn reason(&self) -> UnscheduledReason {
        self.reason
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WeeklyPlan {
    week_start: NaiveDate,
    time_zone: Tz,
    scheduled: Vec<ScheduledTask>,
    unscheduled: Vec<UnscheduledTask>,
}

impl WeeklyPlan {
    pub const fn week_start(&self) -> NaiveDate {
        self.week_start
    }
    pub const fn time_zone(&self) -> Tz {
        self.time_zone
    }
    pub fn scheduled(&self) -> &[ScheduledTask] {
        &self.scheduled
    }
    pub fn unscheduled(&self) -> &[UnscheduledTask] {
        &self.unscheduled
    }
    pub fn scheduled_count(&self) -> usize {
        self.scheduled.len()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OptimizerError {
    WeekMustStartOnMonday,
    InvalidLocalWeekBoundary,
}

impl std::fmt::Display for OptimizerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WeekMustStartOnMonday => f.write_str("the planning week must start on Monday"),
            Self::InvalidLocalWeekBoundary => {
                f.write_str("could not resolve a local week boundary in the configured time zone")
            }
        }
    }
}

impl std::error::Error for OptimizerError {}

#[derive(Clone)]
struct Candidate<'a> {
    task: &'a Task,
    duration_minutes: i64,
    hard_deadline_offset: Option<i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Placement {
    candidate_index: usize,
    start: i64,
    end: i64,
}

#[derive(Default)]
struct Search {
    best: Vec<Placement>,
    current: Vec<Placement>,
    used: Vec<bool>,
}

impl WeeklyOptimizer {
    /// Finds a maximum-cardinality schedule for the Monday-through-Sunday
    /// week beginning at `week_start`.
    pub fn optimize(
        &self,
        tasks: &[Task],
        availability: &WeeklyAvailability,
        week_start: NaiveDate,
    ) -> Result<WeeklyPlan, OptimizerError> {
        if week_start.weekday() != chrono::Weekday::Mon {
            return Err(OptimizerError::WeekMustStartOnMonday);
        }

        let zone = availability.time_zone();
        let week_end = week_start + ChronoDuration::days(7);
        let start_utc = local_boundary(zone, week_start.and_time(NaiveTime::MIN))?;
        let end_utc = local_boundary(zone, week_end.and_time(NaiveTime::MIN))?;
        let total_minutes = (end_utc - start_utc).num_minutes();
        let free_windows = build_free_windows(start_utc, total_minutes, zone, availability);

        let mut candidates = Vec::new();
        let mut unscheduled = Vec::new();
        for task in tasks {
            match task.status() {
                TaskStatus::Completed => {
                    unscheduled.push(outcome(task, UnscheduledReason::AlreadyCompleted))
                }
                TaskStatus::Cancelled => {
                    unscheduled.push(outcome(task, UnscheduledReason::Cancelled))
                }
                TaskStatus::Pending | TaskStatus::InProgress => {
                    let Some(duration) = task.estimated_duration() else {
                        unscheduled.push(outcome(task, UnscheduledReason::NoEstimate));
                        continue;
                    };
                    let duration_minutes = ceil_duration_minutes(duration);
                    let hard_deadline_offset = task.deadline().and_then(|deadline| {
                        (deadline.kind() == DeadlineKind::Hard).then(|| {
                            if deadline.due_date() < week_start {
                                0
                            } else if deadline.due_date() >= week_end {
                                total_minutes
                            } else {
                                local_boundary(
                                    zone,
                                    (deadline.due_date() + ChronoDuration::days(1))
                                        .and_time(NaiveTime::MIN),
                                )
                                .map(|boundary| (boundary - start_utc).num_minutes())
                                .unwrap_or(0)
                            }
                        })
                    });
                    candidates.push(Candidate {
                        task,
                        duration_minutes,
                        hard_deadline_offset,
                    });
                }
            }
        }

        // Stable priority ordering also supplies deterministic tie-breaking.
        candidates.sort_by(|left, right| compare_priority(left.task, right.task));
        let mut search = Search {
            best: Vec::new(),
            current: Vec::new(),
            used: vec![false; candidates.len()],
        };
        search_candidates(&candidates, &free_windows, 0, &mut search);

        let mut scheduled = search
            .best
            .iter()
            .map(|placement| {
                let task = candidates[placement.candidate_index].task;
                ScheduledTask {
                    task_id: task.id(),
                    title: task.title().to_owned(),
                    start: start_utc + ChronoDuration::minutes(placement.start),
                    end: start_utc + ChronoDuration::minutes(placement.end),
                }
            })
            .collect::<Vec<_>>();
        scheduled.sort_by_key(|item| item.start);

        for (index, candidate) in candidates.iter().enumerate() {
            if search.best.iter().any(|item| item.candidate_index == index) {
                continue;
            }
            let reason = if can_fit(candidate, &free_windows, 0) {
                UnscheduledReason::LeftOutToMaximizeTaskCount
            } else {
                UnscheduledReason::CannotFitWithinWeekAndHardDeadline
            };
            unscheduled.push(outcome(candidate.task, reason));
        }

        Ok(WeeklyPlan {
            week_start,
            time_zone: zone,
            scheduled,
            unscheduled,
        })
    }
}

fn compare_priority(left: &Task, right: &Task) -> std::cmp::Ordering {
    let left_deadline = left.deadline();
    let right_deadline = right.deadline();
    let left_is_hard = left_deadline.is_some_and(|d| d.kind() == DeadlineKind::Hard);
    let right_is_hard = right_deadline.is_some_and(|d| d.kind() == DeadlineKind::Hard);
    right_is_hard
        .cmp(&left_is_hard)
        .then_with(|| {
            left_deadline
                .map(|d| d.due_date())
                .cmp(&right_deadline.map(|d| d.due_date()))
        })
        .then_with(|| right.importance().value().cmp(&left.importance().value()))
        .then_with(|| left.id().as_uuid().cmp(&right.id().as_uuid()))
}

fn ceil_duration_minutes(duration: Duration) -> i64 {
    duration.as_nanos().div_ceil(60_000_000_000).max(1) as i64
}

fn outcome(task: &Task, reason: UnscheduledReason) -> UnscheduledTask {
    UnscheduledTask {
        task_id: task.id(),
        title: task.title().to_owned(),
        reason,
    }
}

fn local_boundary(zone: Tz, local: NaiveDateTime) -> Result<DateTime<Utc>, OptimizerError> {
    // Midnight transitions are rare, but a gap/overlap is possible in IANA
    // zones. Choose the earliest occurrence, or the first valid minute after a gap.
    for offset in 0..=180 {
        let candidate = local + ChronoDuration::minutes(offset);
        match zone.from_local_datetime(&candidate) {
            chrono::LocalResult::Single(value) => return Ok(value.with_timezone(&Utc)),
            chrono::LocalResult::Ambiguous(first, second) => {
                return Ok(first.min(second).with_timezone(&Utc));
            }
            chrono::LocalResult::None => {}
        }
    }
    Err(OptimizerError::InvalidLocalWeekBoundary)
}

fn build_free_windows(
    start: DateTime<Utc>,
    total_minutes: i64,
    zone: Tz,
    availability: &WeeklyAvailability,
) -> Vec<(i64, i64)> {
    let mut windows = Vec::new();
    let mut open_at = None;
    for minute in 0..total_minutes {
        let local = (start + ChronoDuration::minutes(minute)).with_timezone(&zone);
        let available = !availability.is_unavailable(local.date_naive(), local.time());
        match (open_at, available) {
            (None, true) => open_at = Some(minute),
            (Some(begin), false) => {
                windows.push((begin, minute));
                open_at = None;
            }
            _ => {}
        }
    }
    if let Some(begin) = open_at {
        windows.push((begin, total_minutes));
    }
    windows
}

fn can_fit(candidate: &Candidate<'_>, windows: &[(i64, i64)], after: i64) -> bool {
    windows.iter().any(|&(start, end)| {
        let start = start.max(after);
        start + candidate.duration_minutes <= end
            && candidate
                .hard_deadline_offset
                .is_none_or(|deadline| start + candidate.duration_minutes <= deadline)
    })
}

fn earliest_placement(
    candidate: &Candidate<'_>,
    windows: &[(i64, i64)],
    after: i64,
) -> Option<(i64, i64)> {
    windows.iter().find_map(|&(window_start, window_end)| {
        let start = window_start.max(after);
        let end = start + candidate.duration_minutes;
        (end <= window_end
            && candidate
                .hard_deadline_offset
                .is_none_or(|deadline| end <= deadline))
        .then_some((start, end))
    })
}

fn search_candidates(
    candidates: &[Candidate<'_>],
    windows: &[(i64, i64)],
    cursor: i64,
    search: &mut Search,
) {
    if search.current.len() > search.best.len() {
        search.best.clone_from(&search.current);
    }
    let remaining = search.used.iter().filter(|used| !**used).count();
    if search.current.len() + remaining <= search.best.len() {
        return;
    }

    for index in 0..candidates.len() {
        if search.used[index] {
            continue;
        }
        let Some((start, end)) = earliest_placement(&candidates[index], windows, cursor) else {
            continue;
        };
        search.used[index] = true;
        search.current.push(Placement {
            candidate_index: index,
            start,
            end,
        });
        search_candidates(candidates, windows, end, search);
        search.current.pop();
        search.used[index] = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Deadline, Importance, Weekday};

    fn monday() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, 19).unwrap()
    }
    fn time(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).unwrap()
    }
    fn task(title: &str, minutes: u64, due: Option<(NaiveDate, DeadlineKind)>) -> Task {
        let mut task = Task::new(title).unwrap();
        task.set_estimated_duration(Some(Duration::from_secs(minutes * 60)))
            .unwrap();
        if let Some((date, kind)) = due {
            task.set_deadline(Some(Deadline::new(date, kind)));
        }
        task
    }

    #[test]
    fn chooses_more_short_tasks_over_one_long_task() {
        let mut availability = WeeklyAvailability::default();
        for day in Weekday::ALL.into_iter().skip(1) {
            availability.add_all_day_off(day);
        }
        availability
            .add_unavailable_period(Weekday::Monday, time(1, 0), time(23, 59))
            .unwrap();
        let tasks = vec![
            task("Long", 60, None),
            task("Short A", 30, None),
            task("Short B", 30, None),
        ];
        let plan = WeeklyOptimizer
            .optimize(&tasks, &availability, monday())
            .unwrap();
        assert_eq!(plan.scheduled_count(), 2);
        assert_eq!(plan.unscheduled().len(), 1);
        assert_eq!(
            plan.unscheduled()[0].reason(),
            UnscheduledReason::LeftOutToMaximizeTaskCount
        );
    }

    #[test]
    fn hard_deadlines_limit_placement_but_soft_deadlines_do_not() {
        let monday = monday();
        let mut availability = WeeklyAvailability::default();
        availability.add_all_day_off(Weekday::Tuesday);
        let due_monday = task("Hard", 60, Some((monday, DeadlineKind::Hard)));
        let soft_monday = task("Soft", 60, Some((monday, DeadlineKind::Soft)));
        let plan = WeeklyOptimizer
            .optimize(&[due_monday, soft_monday], &availability, monday)
            .unwrap();
        assert_eq!(plan.scheduled_count(), 2);
    }

    #[test]
    fn reports_individually_infeasible_and_missing_estimate_tasks() {
        let mut availability = WeeklyAvailability::default();
        for day in Weekday::ALL {
            availability.add_all_day_off(day);
        }
        let impossible = task("No time", 20, None);
        let mut missing = Task::new("No estimate").unwrap();
        missing.set_importance(Importance::DEFAULT.value()).unwrap();
        let plan = WeeklyOptimizer
            .optimize(&[impossible, missing], &availability, monday())
            .unwrap();
        assert_eq!(plan.scheduled_count(), 0);
        assert!(plan
            .unscheduled()
            .iter()
            .any(|t| t.reason() == UnscheduledReason::CannotFitWithinWeekAndHardDeadline));
        assert!(plan
            .unscheduled()
            .iter()
            .any(|t| t.reason() == UnscheduledReason::NoEstimate));
    }

    #[test]
    fn rejects_non_monday_horizon() {
        let tuesday = monday() + ChronoDuration::days(1);
        assert_eq!(
            WeeklyOptimizer.optimize(&[], &WeeklyAvailability::default(), tuesday),
            Err(OptimizerError::WeekMustStartOnMonday)
        );
    }
}
