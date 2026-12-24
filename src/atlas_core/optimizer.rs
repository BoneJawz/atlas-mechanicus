//! Deterministic weekly task selection and placement.
//!
//! This module is independent of persistence and the terminal interface. It
//! receives an immutable planning snapshot and returns a schedule proposal.

use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone,
    Timelike, Utc,
};
use chrono_tz::Tz;
use std::time::Duration;

use super::domain::{
    AssociationId, AssociationPolicy, DeadlineKind, FixedEvent, FlexibleEvent, FlexibleEventId,
    Project, ProjectId, QuotaId, Task, TaskId, TaskStatus, WeeklyAvailability, WorkQuota,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct WeeklyOptimizer;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduledTask {
    task_id: TaskId,
    title: String,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduledFlexibleEvent {
    event_id: FlexibleEventId,
    title: String,
    association_id: Option<AssociationId>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
}

impl ScheduledFlexibleEvent {
    pub const fn event_id(&self) -> FlexibleEventId {
        self.event_id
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
pub enum FlexibleEventUnscheduledReason {
    NoAvailableSlotInWindow,
    LeftOutToMaximizeFlexibleEvents,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnscheduledFlexibleEvent {
    event_id: FlexibleEventId,
    title: String,
    reason: FlexibleEventUnscheduledReason,
}

impl UnscheduledFlexibleEvent {
    pub const fn event_id(&self) -> FlexibleEventId {
        self.event_id
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub const fn reason(&self) -> FlexibleEventUnscheduledReason {
        self.reason
    }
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
    ProjectTimeLimit,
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
    fixed_events: Vec<FixedEvent>,
    scheduled_flexible_events: Vec<ScheduledFlexibleEvent>,
    unscheduled_flexible_events: Vec<UnscheduledFlexibleEvent>,
    quota_progress: Vec<QuotaProgress>,
    project_progress: Vec<ProjectProgress>,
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
    pub fn fixed_events(&self) -> &[FixedEvent] {
        &self.fixed_events
    }
    pub fn scheduled_flexible_events(&self) -> &[ScheduledFlexibleEvent] {
        &self.scheduled_flexible_events
    }
    pub fn unscheduled_flexible_events(&self) -> &[UnscheduledFlexibleEvent] {
        &self.unscheduled_flexible_events
    }
    pub fn quota_progress(&self) -> &[QuotaProgress] {
        &self.quota_progress
    }
    pub fn project_progress(&self) -> &[ProjectProgress] {
        &self.project_progress
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectProgress {
    pub project_id: ProjectId,
    pub project_name: String,
    pub usable_association_time: Duration,
    pub limit: Option<Duration>,
    pub scheduled_time: Duration,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuotaProgress {
    quota_id: QuotaId,
    quota_name: String,
    association_id: AssociationId,
    target: Duration,
    event_time: Duration,
    scheduled_task_time: Duration,
}

impl QuotaProgress {
    pub const fn quota_id(&self) -> QuotaId {
        self.quota_id
    }
    pub fn quota_name(&self) -> &str {
        &self.quota_name
    }
    pub const fn association_id(&self) -> AssociationId {
        self.association_id
    }
    pub const fn target(&self) -> Duration {
        self.target
    }
    pub const fn event_time(&self) -> Duration {
        self.event_time
    }
    pub const fn scheduled_task_time(&self) -> Duration {
        self.scheduled_task_time
    }
    pub fn total(&self) -> Duration {
        self.event_time + self.scheduled_task_time
    }
    pub fn remaining(&self) -> Duration {
        self.target.saturating_sub(self.total())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OptimizerError {
    WeekMustStartOnMonday,
    InvalidLocalWeekBoundary,
    OverlappingFixedEvents,
    InvalidProjectLinks,
}

impl std::fmt::Display for OptimizerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WeekMustStartOnMonday => f.write_str("the planning week must start on Monday"),
            Self::InvalidLocalWeekBoundary => {
                f.write_str("could not resolve a local week boundary in the configured time zone")
            }
            Self::OverlappingFixedEvents => {
                f.write_str("fixed events overlap within the planning week")
            }
            Self::InvalidProjectLinks => {
                f.write_str("task projects must exist and use the task's association")
            }
        }
    }
}

impl std::error::Error for OptimizerError {}

#[derive(Clone)]
struct Candidate<'a> {
    kind: CandidateKind<'a>,
    duration_minutes: i64,
    hard_deadline_offset: Option<i64>,
    windows: Vec<(i64, i64)>,
    possible_starts: Option<Vec<i64>>,
    project_index: Option<usize>,
}

#[derive(Clone, Copy)]
enum CandidateKind<'a> {
    Task(&'a Task),
    FlexibleEvent(&'a FlexibleEvent),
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
    best_score: (usize, usize),
    project_limits: Vec<Option<i64>>,
    project_used: Vec<i64>,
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
        self.optimize_with_events(tasks, availability, week_start, &[])
    }

    /// Optimizes tasks around exact fixed-event reservations. Fixed events
    /// associated with a quota also contribute their duration to that quota.
    pub fn optimize_with_events(
        &self,
        tasks: &[Task],
        availability: &WeeklyAvailability,
        week_start: NaiveDate,
        fixed_events: &[FixedEvent],
    ) -> Result<WeeklyPlan, OptimizerError> {
        self.optimize_with_planning_inputs(tasks, availability, week_start, fixed_events, &[])
    }

    pub fn optimize_with_planning_inputs(
        &self,
        tasks: &[Task],
        availability: &WeeklyAvailability,
        week_start: NaiveDate,
        fixed_events: &[FixedEvent],
        quotas: &[WorkQuota],
    ) -> Result<WeeklyPlan, OptimizerError> {
        self.optimize_with_policies_and_quotas(
            tasks,
            availability,
            week_start,
            fixed_events,
            &[],
            quotas,
        )
    }

    pub fn optimize_with_policies_and_quotas(
        &self,
        tasks: &[Task],
        availability: &WeeklyAvailability,
        week_start: NaiveDate,
        fixed_events: &[FixedEvent],
        policies: &[AssociationPolicy],
        quotas: &[WorkQuota],
    ) -> Result<WeeklyPlan, OptimizerError> {
        self.optimize_with_flexible_events_and_quotas(
            tasks,
            availability,
            week_start,
            fixed_events,
            &[],
            policies,
            quotas,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn optimize_with_flexible_events_and_quotas(
        &self,
        tasks: &[Task],
        availability: &WeeklyAvailability,
        week_start: NaiveDate,
        fixed_events: &[FixedEvent],
        flexible_events: &[FlexibleEvent],
        policies: &[AssociationPolicy],
        quotas: &[WorkQuota],
    ) -> Result<WeeklyPlan, OptimizerError> {
        self.optimize_with_projects(
            tasks,
            availability,
            week_start,
            fixed_events,
            flexible_events,
            policies,
            quotas,
            &[],
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn optimize_with_projects(
        &self,
        tasks: &[Task],
        availability: &WeeklyAvailability,
        week_start: NaiveDate,
        fixed_events: &[FixedEvent],
        flexible_events: &[FlexibleEvent],
        policies: &[AssociationPolicy],
        quotas: &[WorkQuota],
        projects: &[Project],
    ) -> Result<WeeklyPlan, OptimizerError> {
        if week_start.weekday() != chrono::Weekday::Mon {
            return Err(OptimizerError::WeekMustStartOnMonday);
        }

        let zone = availability.time_zone();
        let week_end = week_start + ChronoDuration::days(7);
        let start_utc = local_boundary(zone, week_start.and_time(NaiveTime::MIN))?;
        let end_utc = local_boundary(zone, week_end.and_time(NaiveTime::MIN))?;
        let total_minutes = (end_utc - start_utc).num_minutes();
        validate_fixed_events(fixed_events, start_utc, end_utc)?;
        let mut project_ids = std::collections::HashSet::new();
        if projects
            .iter()
            .any(|project| !project_ids.insert(project.id()))
            || tasks.iter().any(|task| {
                task.project_id().is_some_and(|id| {
                    !projects.iter().any(|project| {
                        project.id() == id
                            && Some(project.association_id()) == task.association_id()
                    })
                })
            })
        {
            return Err(OptimizerError::InvalidProjectLinks);
        }
        let mut project_progress =
            project_allowances(availability, week_start, fixed_events, policies, projects)?;
        let mut unscheduled = Vec::new();
        let mut candidates = Vec::new();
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
                    let policy = task.association_id().and_then(|id| {
                        policies.iter().find(|policy| policy.association_id() == id)
                    });
                    let free_windows = resolve_candidate_windows(
                        start_utc,
                        total_minutes,
                        zone,
                        availability,
                        policy,
                        fixed_events,
                    );
                    if free_windows.is_empty() {
                        unscheduled.push(outcome(
                            task,
                            UnscheduledReason::CannotFitWithinWeekAndHardDeadline,
                        ));
                        continue;
                    }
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
                        kind: CandidateKind::Task(task),
                        duration_minutes,
                        hard_deadline_offset,
                        windows: free_windows,
                        possible_starts: None,
                        project_index: task
                            .project_id()
                            .and_then(|id| projects.iter().position(|project| project.id() == id)),
                    });
                }
            }
        }

        for event in flexible_events {
            let policy = event
                .association_id()
                .and_then(|id| policies.iter().find(|policy| policy.association_id() == id));
            let free_windows = resolve_candidate_windows(
                start_utc,
                total_minutes,
                zone,
                availability,
                policy,
                fixed_events,
            );
            let event_window_start = (event.window_start() - start_utc).num_minutes();
            let event_window_end = (event.window_end() - start_utc).num_minutes();
            let duration_minutes = event.duration().as_secs().div_ceil(60) as i64;
            let possible_starts = flexible_event_starts(
                start_utc,
                zone,
                &free_windows,
                event_window_start,
                event_window_end,
                duration_minutes,
            );
            candidates.push(Candidate {
                kind: CandidateKind::FlexibleEvent(event),
                duration_minutes,
                hard_deadline_offset: None,
                windows: free_windows,
                possible_starts: Some(possible_starts),
                project_index: None,
            });
        }

        // Task priority remains stable; event input order provides deterministic ties.
        candidates.sort_by(|left, right| match (&left.kind, &right.kind) {
            (CandidateKind::Task(left), CandidateKind::Task(right)) => {
                compare_priority(left, right)
            }
            (CandidateKind::Task(_), CandidateKind::FlexibleEvent(_)) => std::cmp::Ordering::Less,
            (CandidateKind::FlexibleEvent(_), CandidateKind::Task(_)) => {
                std::cmp::Ordering::Greater
            }
            _ => std::cmp::Ordering::Equal,
        });
        let mut search = Search {
            best: Vec::new(),
            current: Vec::new(),
            used: vec![false; candidates.len()],
            best_score: (0, 0),
            project_limits: project_progress
                .iter()
                .map(|project| project.limit.map(|limit| limit.as_secs() as i64 / 60))
                .collect(),
            project_used: vec![0; projects.len()],
        };
        search_candidates(&candidates, 0, &mut search);

        let mut scheduled = Vec::new();
        let mut scheduled_flexible_events = Vec::new();
        let mut unscheduled_flexible_events = Vec::new();
        for placement in &search.best {
            let start = start_utc + ChronoDuration::minutes(placement.start);
            let end = start_utc + ChronoDuration::minutes(placement.end);
            match candidates[placement.candidate_index].kind {
                CandidateKind::Task(task) => scheduled.push(ScheduledTask {
                    task_id: task.id(),
                    title: task.title().to_owned(),
                    start,
                    end,
                }),
                CandidateKind::FlexibleEvent(event) => {
                    scheduled_flexible_events.push(ScheduledFlexibleEvent {
                        event_id: event.id(),
                        title: event.title().to_owned(),
                        association_id: event.association_id(),
                        start,
                        end,
                    })
                }
            }
        }
        scheduled.sort_by_key(|item| item.start);
        scheduled_flexible_events.sort_by_key(|item| item.start);

        for (index, candidate) in candidates.iter().enumerate() {
            if search.best.iter().any(|item| item.candidate_index == index) {
                continue;
            }
            match candidate.kind {
                CandidateKind::Task(task) => {
                    let reason = if !can_fit(candidate, 0) {
                        UnscheduledReason::CannotFitWithinWeekAndHardDeadline
                    } else if candidate.project_index.is_some_and(|index| {
                        search.project_limits[index].is_some_and(|limit| {
                            let used: i64 = search
                                .best
                                .iter()
                                .filter(|placement| {
                                    candidates[placement.candidate_index].project_index
                                        == Some(index)
                                })
                                .map(|placement| {
                                    candidates[placement.candidate_index].duration_minutes
                                })
                                .sum();
                            used + candidate.duration_minutes > limit
                        })
                    }) {
                        UnscheduledReason::ProjectTimeLimit
                    } else {
                        UnscheduledReason::LeftOutToMaximizeTaskCount
                    };
                    unscheduled.push(outcome(task, reason));
                }
                CandidateKind::FlexibleEvent(event) => {
                    let reason = if candidate
                        .possible_starts
                        .as_ref()
                        .is_some_and(|starts| !starts.is_empty())
                    {
                        FlexibleEventUnscheduledReason::LeftOutToMaximizeFlexibleEvents
                    } else {
                        FlexibleEventUnscheduledReason::NoAvailableSlotInWindow
                    };
                    unscheduled_flexible_events.push(UnscheduledFlexibleEvent {
                        event_id: event.id(),
                        title: event.title().to_owned(),
                        reason,
                    });
                }
            }
        }

        let quota_progress = build_quota_progress(
            quotas,
            &candidates,
            &search.best,
            fixed_events,
            &scheduled_flexible_events,
            start_utc,
            end_utc,
        );
        for placement in &search.best {
            let candidate = &candidates[placement.candidate_index];
            if let Some(index) = candidate.project_index {
                project_progress[index].scheduled_time +=
                    Duration::from_secs(candidate.duration_minutes as u64 * 60);
            }
        }
        Ok(WeeklyPlan {
            week_start,
            time_zone: zone,
            scheduled,
            unscheduled,
            scheduled_flexible_events,
            unscheduled_flexible_events,
            fixed_events: fixed_events
                .iter()
                .filter(|event| event.start() < end_utc && event.end() > start_utc)
                .cloned()
                .collect(),
            quota_progress,
            project_progress,
        })
    }
}

fn compare_priority(left: &Task, right: &Task) -> std::cmp::Ordering {
    left.created_at()
        .cmp(right.created_at())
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

/// Resolves global availability, optional association policy, and fixed events
/// into usable intervals before the branch-and-bound search begins.
fn resolve_candidate_windows(
    start: DateTime<Utc>,
    total_minutes: i64,
    zone: Tz,
    availability: &WeeklyAvailability,
    policy: Option<&AssociationPolicy>,
    fixed_events: &[FixedEvent],
) -> Vec<(i64, i64)> {
    let mut windows = Vec::new();
    let mut open_at = None;
    for minute in 0..total_minutes {
        let local = (start + ChronoDuration::minutes(minute)).with_timezone(&zone);
        let instant = start + ChronoDuration::minutes(minute);
        let reserved = fixed_events
            .iter()
            .any(|event| event.start() <= instant && instant < event.end());
        let available = !reserved
            && !availability.is_unavailable(local.date_naive(), local.time())
            && policy.is_none_or(|policy| policy.is_allowed_at(local.date_naive(), local.time()));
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

/// Caps are computed from usable association minutes before flexible events or
/// tasks are placed. Fixed events and global/association exclusions are removed.
pub fn project_allowances(
    availability: &WeeklyAvailability,
    week_start: NaiveDate,
    fixed_events: &[FixedEvent],
    policies: &[AssociationPolicy],
    projects: &[Project],
) -> Result<Vec<ProjectProgress>, OptimizerError> {
    if week_start.weekday() != chrono::Weekday::Mon {
        return Err(OptimizerError::WeekMustStartOnMonday);
    }
    let zone = availability.time_zone();
    let start = local_boundary(zone, week_start.and_time(NaiveTime::MIN))?;
    let end = local_boundary(
        zone,
        (week_start + ChronoDuration::days(7)).and_time(NaiveTime::MIN),
    )?;
    validate_fixed_events(fixed_events, start, end)?;
    let mut usable_by_association = std::collections::HashMap::new();
    Ok(projects
        .iter()
        .map(|project| {
            let minutes = *usable_by_association
                .entry(project.association_id())
                .or_insert_with(|| {
                    let policy = policies
                        .iter()
                        .find(|policy| policy.association_id() == project.association_id());
                    resolve_candidate_windows(
                        start,
                        (end - start).num_minutes(),
                        zone,
                        availability,
                        policy,
                        fixed_events,
                    )
                    .iter()
                    .map(|(start, end)| end - start)
                    .sum::<i64>() as u64
                });
            ProjectProgress {
                project_id: project.id(),
                project_name: project.name().to_owned(),
                usable_association_time: Duration::from_secs(minutes * 60),
                limit: project
                    .weekly_limit_percent()
                    .map(|percent| Duration::from_secs((minutes * percent as u64 / 100) * 60)),
                scheduled_time: Duration::ZERO,
            }
        })
        .collect())
}

fn validate_fixed_events(
    events: &[FixedEvent],
    week_start: DateTime<Utc>,
    week_end: DateTime<Utc>,
) -> Result<(), OptimizerError> {
    let mut intervals = events
        .iter()
        .filter_map(|event| {
            let start = event.start().max(week_start);
            let end = event.end().min(week_end);
            (start < end).then_some((start, end))
        })
        .collect::<Vec<_>>();
    intervals.sort_unstable_by_key(|interval| interval.0);
    if intervals.windows(2).any(|pair| pair[1].0 < pair[0].1) {
        return Err(OptimizerError::OverlappingFixedEvents);
    }
    Ok(())
}

fn build_quota_progress(
    quotas: &[WorkQuota],
    candidates: &[Candidate<'_>],
    placements: &[Placement],
    events: &[FixedEvent],
    flexible_events: &[ScheduledFlexibleEvent],
    week_start: DateTime<Utc>,
    week_end: DateTime<Utc>,
) -> Vec<QuotaProgress> {
    let mut event_time = std::collections::HashMap::<AssociationId, Duration>::new();
    for event in events {
        let Some(association_id) = event.association_id() else {
            continue;
        };
        let start = event.start().max(week_start);
        let end = event.end().min(week_end);
        if start < end {
            *event_time.entry(association_id).or_default() +=
                Duration::from_secs((end - start).num_seconds() as u64);
        }
    }
    for event in flexible_events {
        if let Some(association_id) = event.association_id {
            *event_time.entry(association_id).or_default() +=
                Duration::from_secs((event.end - event.start).num_seconds() as u64);
        }
    }
    let mut task_time = std::collections::HashMap::<AssociationId, Duration>::new();
    for placement in placements {
        if let CandidateKind::Task(task) = candidates[placement.candidate_index].kind {
            if let Some(association_id) = task.association_id() {
                *task_time.entry(association_id).or_default() +=
                    task.estimated_duration().unwrap_or_default();
            }
        }
    }
    quotas
        .iter()
        .map(|quota| {
            let association_id = quota.association_id();
            QuotaProgress {
                quota_id: quota.id(),
                quota_name: quota.name().to_owned(),
                association_id,
                target: quota.target(),
                event_time: event_time.get(&association_id).copied().unwrap_or_default(),
                scheduled_task_time: task_time.get(&association_id).copied().unwrap_or_default(),
            }
        })
        .collect()
}

fn can_fit(candidate: &Candidate<'_>, after: i64) -> bool {
    candidate.windows.iter().any(|&(start, end)| {
        let start = start.max(after);
        start + candidate.duration_minutes <= end
            && candidate
                .hard_deadline_offset
                .is_none_or(|deadline| start + candidate.duration_minutes <= deadline)
    })
}

fn earliest_placement(candidate: &Candidate<'_>, after: i64) -> Option<(i64, i64)> {
    candidate
        .windows
        .iter()
        .find_map(|&(window_start, window_end)| {
            let start = window_start.max(after);
            let end = start + candidate.duration_minutes;
            (end <= window_end
                && candidate
                    .hard_deadline_offset
                    .is_none_or(|deadline| end <= deadline))
            .then_some((start, end))
        })
}

fn search_candidates(candidates: &[Candidate<'_>], cursor: i64, search: &mut Search) {
    let current_score = search.current.iter().fold((0, 0), |mut score, placement| {
        match candidates[placement.candidate_index].kind {
            CandidateKind::FlexibleEvent(_) => score.0 += 1,
            CandidateKind::Task(_) => score.1 += 1,
        }
        score
    });
    if current_score > search.best_score {
        search.best_score = current_score;
        search.best.clone_from(&search.current);
    }
    let mut remaining_events = 0;
    let mut remaining_tasks = 0;
    let mut project_durations = vec![Vec::new(); search.project_limits.len()];
    for (index, candidate) in candidates.iter().enumerate() {
        if search.used[index] {
            continue;
        }
        match candidate.kind {
            CandidateKind::FlexibleEvent(_) => remaining_events += 1,
            CandidateKind::Task(_) => {
                if let Some(project) = candidate
                    .project_index
                    .filter(|index| search.project_limits[*index].is_some())
                {
                    project_durations[project].push(candidate.duration_minutes);
                } else {
                    remaining_tasks += 1;
                }
            }
        }
    }
    for (index, durations) in project_durations.iter_mut().enumerate() {
        let Some(limit) = search.project_limits[index] else {
            continue;
        };
        let mut remaining = limit - search.project_used[index];
        durations.sort_unstable();
        for duration in durations {
            if *duration > remaining {
                break;
            }
            remaining -= *duration;
            remaining_tasks += 1;
        }
    }
    let upper_bound = (
        current_score.0 + remaining_events,
        current_score.1 + remaining_tasks,
    );
    if upper_bound <= search.best_score {
        return;
    }

    for index in 0..candidates.len() {
        if search.used[index] {
            continue;
        }
        let candidate = &candidates[index];
        if candidate.project_index.is_some_and(|index| {
            search.project_limits[index].is_some_and(|limit| {
                search.project_used[index] + candidate.duration_minutes > limit
            })
        }) {
            continue;
        }
        let placements = if let Some(starts) = &candidate.possible_starts {
            starts
                .iter()
                .copied()
                .filter(|start| *start >= cursor)
                .map(|start| (start, start + candidate.duration_minutes))
                .collect::<Vec<_>>()
        } else {
            earliest_placement(candidate, cursor).into_iter().collect()
        };
        for (start, end) in placements {
            search.used[index] = true;
            if let Some(project) = candidate.project_index {
                search.project_used[project] += candidate.duration_minutes;
            }
            search.current.push(Placement {
                candidate_index: index,
                start,
                end,
            });
            search_candidates(candidates, end, search);
            search.current.pop();
            search.used[index] = false;
            if let Some(project) = candidate.project_index {
                search.project_used[project] -= candidate.duration_minutes;
            }
        }
    }
}

fn flexible_event_starts(
    week_start: DateTime<Utc>,
    zone: Tz,
    available_windows: &[(i64, i64)],
    requested_start: i64,
    requested_end: i64,
    duration: i64,
) -> Vec<i64> {
    let mut starts = Vec::new();
    for &(available_start, available_end) in available_windows {
        let first = available_start.max(requested_start);
        let last_exclusive = available_end.min(requested_end) - duration + 1;
        for offset in first..last_exclusive {
            let local = (week_start + ChronoDuration::minutes(offset)).with_timezone(&zone);
            if local.minute().is_multiple_of(30) && local.second() == 0 {
                starts.push(offset);
            }
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        ActivityAssociation, AssociationWindowType, Deadline, FixedEvent, Importance, Weekday,
        WorkQuota,
    };
    use chrono::TimeZone;

    fn test_association_id() -> AssociationId {
        AssociationId::from_uuid(uuid::Uuid::from_u128(1))
    }

    fn test_availability() -> WeeklyAvailability {
        WeeklyAvailability::default()
    }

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
        task.set_association_id(Some(test_association_id()));
        task
    }

    fn dated_task(id: u128, day: u32) -> Task {
        let created_at = Utc.with_ymd_and_hms(2026, 10, day, 9, 0, 0).unwrap();
        Task::restore(crate::atlas_core::domain::task::RestoredTask {
            id: TaskId::from_uuid(uuid::Uuid::from_u128(id)),
            title: format!("Task {id}"),
            description: None,
            status: TaskStatus::Pending,
            importance: Default::default(),
            commitment: crate::atlas_core::domain::CommitmentLevel::Required,
            deadline: None,
            estimated_duration: Some(Duration::from_secs(1800)),
            association_id: Some(test_association_id()),
            project_id: None,
            created_at,
            updated_at: created_at,
        })
        .unwrap()
    }

    fn workweek_policy() -> AssociationPolicy {
        let mut policy = AssociationPolicy::new(test_association_id());
        for day in Weekday::ALL.into_iter().take(5) {
            policy
                .add_window(
                    crate::atlas_core::domain::AssociationWindowType::HardAllowed,
                    day,
                    time(9, 0),
                    time(17, 0),
                )
                .unwrap();
        }
        policy
    }

    #[test]
    fn project_cap_schedules_oldest_40_of_42_half_hour_tasks_in_40_hour_week() {
        let mut project = Project::new("Research", test_association_id()).unwrap();
        project.set_weekly_limit_percent(Some(50)).unwrap();
        let tasks: Vec<_> = (1..=42)
            .rev()
            .map(|id| {
                let mut task = dated_task(id, 1);
                task.set_project_id(Some(project.id()));
                task
            })
            .collect();
        let plan = WeeklyOptimizer
            .optimize_with_projects(
                &tasks,
                &test_availability(),
                monday(),
                &[],
                &[],
                &[workweek_policy()],
                &[],
                &[project.clone()],
            )
            .unwrap();
        assert_eq!(plan.scheduled_count(), 40);
        assert_eq!(
            plan.project_progress()[0].usable_association_time,
            Duration::from_secs(40 * 3600)
        );
        assert_eq!(
            plan.project_progress()[0].limit,
            Some(Duration::from_secs(20 * 3600))
        );
        assert_eq!(
            plan.project_progress()[0].scheduled_time,
            Duration::from_secs(20 * 3600)
        );
        assert!(plan
            .unscheduled()
            .iter()
            .all(|task| task.reason() == UnscheduledReason::ProjectTimeLimit));
        assert_eq!(
            plan.scheduled()
                .iter()
                .map(|task| task.task_id().as_uuid().as_u128())
                .collect::<Vec<_>>(),
            (1..=40).collect::<Vec<_>>()
        );
        project.set_weekly_limit_percent(None).unwrap();
        let plan = WeeklyOptimizer
            .optimize_with_projects(
                &tasks,
                &test_availability(),
                monday(),
                &[],
                &[],
                &[workweek_policy()],
                &[],
                &[project.clone()],
            )
            .unwrap();
        assert_eq!(plan.scheduled_count(), 42);
        project.set_weekly_limit_percent(Some(0)).unwrap();
        let plan = WeeklyOptimizer
            .optimize_with_projects(
                &tasks,
                &test_availability(),
                monday(),
                &[],
                &[],
                &[workweek_policy()],
                &[],
                &[project],
            )
            .unwrap();
        assert_eq!(plan.scheduled_count(), 0);
        assert!(plan
            .unscheduled()
            .iter()
            .all(|task| task.reason() == UnscheduledReason::ProjectTimeLimit));
    }

    #[test]
    fn project_percent_denominator_subtracts_unavailable_forbidden_and_fixed_time() {
        use crate::atlas_core::domain::AssociationWindowType;
        let mut availability = WeeklyAvailability::new(chrono_tz::UTC);
        availability
            .add_unavailable_period(Weekday::Monday, time(9, 0), time(10, 0))
            .unwrap();
        let mut policy = workweek_policy();
        policy
            .add_window(
                AssociationWindowType::HardForbidden,
                Weekday::Tuesday,
                time(9, 0),
                time(10, 0),
            )
            .unwrap();
        let start =
            Utc.from_utc_datetime(&(monday() + ChronoDuration::days(2)).and_time(time(9, 0)));
        let event =
            FixedEvent::new("Meeting", start, start + ChronoDuration::hours(2), None).unwrap();
        let mut project = Project::new("Research", test_association_id()).unwrap();
        project.set_weekly_limit_percent(Some(50)).unwrap();
        let budget =
            project_allowances(&availability, monday(), &[event], &[policy], &[project]).unwrap();
        assert_eq!(
            budget[0].usable_association_time,
            Duration::from_secs(36 * 3600)
        );
        assert_eq!(budget[0].limit, Some(Duration::from_secs(18 * 3600)));
    }

    #[test]
    fn project_cap_does_not_restrict_other_projects_or_ungrouped_tasks() {
        let mut capped = Project::new("Capped", test_association_id()).unwrap();
        capped.set_weekly_limit_percent(Some(0)).unwrap();
        let free = Project::new("Free", test_association_id()).unwrap();
        let mut first = dated_task(1, 1);
        first.set_project_id(Some(capped.id()));
        let mut second = dated_task(2, 1);
        second.set_project_id(Some(free.id()));
        let third = dated_task(3, 1);
        let plan = WeeklyOptimizer
            .optimize_with_projects(
                &[first, second, third],
                &test_availability(),
                monday(),
                &[],
                &[],
                &[workweek_policy()],
                &[],
                &[capped, free],
            )
            .unwrap();
        assert_eq!(plan.scheduled_count(), 2);
        assert_eq!(
            plan.unscheduled()[0].reason(),
            UnscheduledReason::ProjectTimeLimit
        );
    }

    #[test]
    fn equal_priority_tasks_schedule_oldest_first_even_with_larger_uuid() {
        let older = dated_task(100, 1);
        let newer = dated_task(1, 2);
        let expected = vec![older.id(), newer.id()];
        let plan = WeeklyOptimizer
            .optimize(&[newer, older], &test_availability(), monday())
            .unwrap();
        assert_eq!(
            plan.scheduled()
                .iter()
                .map(|task| task.task_id())
                .collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn identical_creation_times_use_uuid_for_deterministic_order() {
        let lower = dated_task(1, 1);
        let higher = dated_task(100, 1);
        let expected = vec![lower.id(), higher.id()];
        let plan = WeeklyOptimizer
            .optimize(&[higher, lower], &test_availability(), monday())
            .unwrap();
        assert_eq!(
            plan.scheduled()
                .iter()
                .map(|task| task.task_id())
                .collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn creation_order_ignores_importance_and_deadline_priority() {
        let mut older = dated_task(1, 1);
        let mut newer = dated_task(100, 2);
        newer.set_importance(5).unwrap();
        assert!(compare_priority(&older, &newer).is_lt());
        older.set_deadline(Some(Deadline::new(
            monday() + ChronoDuration::days(1),
            DeadlineKind::Hard,
        )));
        assert!(compare_priority(&older, &newer).is_lt());
        newer.set_deadline(Some(Deadline::new(monday(), DeadlineKind::Hard)));
        assert!(compare_priority(&older, &newer).is_lt());
    }

    #[test]
    fn chooses_more_short_tasks_over_one_long_task() {
        let mut availability = test_availability();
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
        let mut availability = test_availability();
        availability.add_all_day_off(Weekday::Tuesday);
        let due_monday = task("Hard", 60, Some((monday, DeadlineKind::Hard)));
        let soft_monday = task("Soft", 60, Some((monday, DeadlineKind::Soft)));
        let plan = WeeklyOptimizer
            .optimize(&[due_monday, soft_monday], &availability, monday)
            .unwrap();
        assert_eq!(plan.scheduled_count(), 2);
    }

    #[test]
    fn starts_task_at_the_unavailable_interval_end() {
        let mut availability = test_availability();
        availability
            .add_unavailable_period(Weekday::Monday, time(0, 0), time(8, 0))
            .unwrap();
        let plan = WeeklyOptimizer
            .optimize(&[task("Morning task", 30, None)], &availability, monday())
            .unwrap();

        let local_start = plan.scheduled()[0]
            .start()
            .with_timezone(&availability.time_zone());
        assert_eq!(local_start.time(), time(8, 0));
    }

    #[test]
    fn fixed_work_event_blocks_time_and_credits_quota_once() {
        let week = monday();
        let mut availability = WeeklyAvailability::default();
        for day in Weekday::ALL {
            availability.add_all_day_off(day);
        }
        availability.remove_unavailable_period(Weekday::Wednesday, 0);
        availability
            .add_unavailable_period(Weekday::Wednesday, time(0, 0), time(9, 0))
            .unwrap();
        let zone = availability.time_zone();
        let meeting_date = week + ChronoDuration::days(2);
        let meeting_start = zone
            .from_local_datetime(&meeting_date.and_time(time(9, 0)))
            .single()
            .unwrap()
            .with_timezone(&Utc);
        let meeting_end = zone
            .from_local_datetime(&meeting_date.and_time(time(10, 30)))
            .single()
            .unwrap()
            .with_timezone(&Utc);
        let association = ActivityAssociation::new("Work").unwrap();
        let association_id = association.id();
        let quota = WorkQuota::new(
            "Weekly work",
            association_id,
            Duration::from_secs(30 * 3600),
        )
        .unwrap();
        let mut work = task("Work session", 30, None);
        work.set_association_id(Some(association_id));
        let meeting = FixedEvent::new(
            "In-person work meeting",
            meeting_start,
            meeting_end,
            Some(association_id),
        )
        .unwrap();

        let plan = WeeklyOptimizer
            .optimize_with_planning_inputs(
                &[work],
                &availability,
                week,
                &[meeting],
                std::slice::from_ref(&quota),
            )
            .unwrap();
        let session_start = plan.scheduled()[0].start().with_timezone(&zone);

        assert_eq!(session_start.time(), time(10, 30));
        assert_eq!(plan.quota_progress().len(), 1);
        assert_eq!(
            plan.quota_progress()[0].event_time(),
            Duration::from_secs(90 * 60)
        );
        assert_eq!(
            plan.quota_progress()[0].scheduled_task_time(),
            Duration::from_secs(30 * 60)
        );
        assert_eq!(
            plan.quota_progress()[0].total(),
            Duration::from_secs(2 * 3600)
        );
        assert_eq!(
            plan.quota_progress()[0].remaining(),
            Duration::from_secs(28 * 3600)
        );
        assert_eq!(plan.fixed_events().len(), 1);
    }

    #[test]
    fn category_event_blocks_time_without_adding_quota_credit() {
        let week = monday();
        let availability = test_availability();
        let zone = availability.time_zone();
        let local_start = week.and_hms_opt(9, 0, 0).unwrap();
        let start = zone
            .from_local_datetime(&local_start)
            .single()
            .unwrap()
            .with_timezone(&Utc);
        let end = start + ChronoDuration::minutes(60);
        let event_association = ActivityAssociation::new("Class").unwrap();
        let work_association = ActivityAssociation::new("Work").unwrap();
        let quota = WorkQuota::new(
            "Weekly work",
            work_association.id(),
            Duration::from_secs(30 * 3600),
        )
        .unwrap();
        let event = FixedEvent::new("Class", start, end, Some(event_association.id())).unwrap();
        let plan = WeeklyOptimizer
            .optimize_with_planning_inputs(&[], &availability, week, &[event], &[quota])
            .unwrap();
        assert_eq!(plan.quota_progress()[0].event_time(), Duration::ZERO);
        assert_eq!(plan.fixed_events().len(), 1);
    }

    #[test]
    fn reports_overlapping_fixed_events_as_infeasible() {
        let week = monday();
        let start = Utc.with_ymd_and_hms(2026, 10, 19, 13, 0, 0).unwrap();
        let first =
            FixedEvent::new("First", start, start + ChronoDuration::minutes(60), None).unwrap();
        let second = FixedEvent::new(
            "Second",
            start + ChronoDuration::minutes(30),
            start + ChronoDuration::minutes(90),
            None,
        )
        .unwrap();
        assert_eq!(
            WeeklyOptimizer.optimize_with_events(
                &[],
                &WeeklyAvailability::default(),
                week,
                &[first, second]
            ),
            Err(OptimizerError::OverlappingFixedEvents)
        );
    }

    #[test]
    fn reports_individually_infeasible_and_missing_estimate_tasks() {
        let mut availability = test_availability();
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
    fn optional_association_policy_restricts_time_but_absence_is_unrestricted() {
        let week = monday();
        let association = ActivityAssociation::new("Research").unwrap();
        let association_id = association.id();
        let availability = WeeklyAvailability::default();
        let mut policy = AssociationPolicy::new(association_id);
        policy
            .add_window(
                AssociationWindowType::HardAllowed,
                Weekday::Monday,
                time(9, 0),
                time(12, 0),
            )
            .unwrap();
        policy
            .add_window(
                AssociationWindowType::HardForbidden,
                Weekday::Monday,
                time(10, 0),
                time(11, 0),
            )
            .unwrap();
        let mut one_hour = task("One hour", 60, None);
        one_hour.set_association_id(Some(association_id));
        let mut two_hours = task("Two hours", 120, None);
        two_hours.set_association_id(Some(association_id));
        let mut unassociated = task("Unassociated", 30, None);
        unassociated.set_association_id(None);
        let plan = WeeklyOptimizer
            .optimize_with_policies_and_quotas(
                &[one_hour, two_hours, unassociated],
                &availability,
                week,
                &[],
                &[policy],
                &[],
            )
            .unwrap();

        assert_eq!(plan.scheduled_count(), 2);
        assert!(plan
            .scheduled()
            .iter()
            .any(|item| item.title() == "One hour"));
        assert!(plan
            .scheduled()
            .iter()
            .any(|item| item.title() == "Unassociated"));
        assert!(plan.unscheduled().iter().any(|item| {
            item.title() == "Two hours"
                && item.reason() == UnscheduledReason::CannotFitWithinWeekAndHardDeadline
        }));
    }

    #[test]
    fn fixed_event_blocks_tasks_in_other_associations_too() {
        let week = monday();
        let work = ActivityAssociation::new("Work").unwrap();
        let personal = ActivityAssociation::new("Personal").unwrap();
        let mut availability = WeeklyAvailability::default();
        availability
            .add_unavailable_period(Weekday::Monday, time(0, 0), time(9, 0))
            .unwrap();
        availability
            .add_unavailable_period(Weekday::Monday, time(12, 0), time(23, 59))
            .unwrap();
        let zone = availability.time_zone();
        let date_time = week.and_time(time(9, 0));
        let start = zone
            .from_local_datetime(&date_time)
            .single()
            .unwrap()
            .with_timezone(&Utc);
        let event = FixedEvent::new(
            "Personal appointment",
            start,
            start + ChronoDuration::hours(1),
            Some(personal.id()),
        )
        .unwrap();
        let mut task = task("Work task", 60, None);
        task.set_association_id(Some(work.id()));

        let plan = WeeklyOptimizer
            .optimize_with_events(&[task], &availability, week, &[event])
            .unwrap();
        assert_eq!(
            plan.scheduled()[0].start().with_timezone(&zone).time(),
            time(10, 0)
        );
    }

    #[test]
    fn rejects_non_monday_horizon() {
        let tuesday = monday() + ChronoDuration::days(1);
        assert_eq!(
            WeeklyOptimizer.optimize(&[], &test_availability(), tuesday),
            Err(OptimizerError::WeekMustStartOnMonday)
        );
    }
}
