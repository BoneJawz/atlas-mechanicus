use super::{AssociationId, ProjectId};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TaskId(Uuid);

impl TaskId {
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

impl Default for TaskId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum CommitmentLevel {
    Required,
    Optional,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum DeadlineKind {
    Hard,
    Soft,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Deadline {
    due_date: NaiveDate,
    kind: DeadlineKind,
}

impl Deadline {
    pub fn new(due_date: NaiveDate, kind: DeadlineKind) -> Self {
        Self { due_date, kind }
    }

    pub const fn due_date(&self) -> NaiveDate {
        self.due_date
    }

    pub const fn kind(&self) -> DeadlineKind {
        self.kind
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Importance(u8);

impl Importance {
    pub const DEFAULT: Self = Self(3);

    pub fn new(value: u8) -> Result<Self, TaskError> {
        if (1..=5).contains(&value) {
            Ok(Self(value))
        } else {
            Err(TaskError::InvalidImportance(value))
        }
    }

    pub const fn value(self) -> u8 {
        self.0
    }
}

impl Default for Importance {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TaskError {
    EmptyTitle,
    InvalidImportance(u8),
    ZeroEstimatedDuration,
}

impl fmt::Display for TaskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTitle => formatter.write_str("task title cannot be empty"),
            Self::InvalidImportance(value) => {
                write!(
                    formatter,
                    "importance must be between 1 and 5; received {value}"
                )
            }
            Self::ZeroEstimatedDuration => {
                formatter.write_str("estimated duration must be greater than zero")
            }
        }
    }
}

impl std::error::Error for TaskError {}

/// Shared description of work. Scheduling and agent recommendations live elsewhere.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Task {
    id: TaskId,
    title: String,
    description: Option<String>,
    status: TaskStatus,
    importance: Importance,
    commitment: CommitmentLevel,
    deadline: Option<Deadline>,
    estimated_duration: Option<Duration>,
    association_id: Option<AssociationId>,
    project_id: Option<ProjectId>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

pub(crate) struct RestoredTask {
    pub id: TaskId,
    pub title: String,
    pub description: Option<String>,
    pub status: TaskStatus,
    pub importance: Importance,
    pub commitment: CommitmentLevel,
    pub deadline: Option<Deadline>,
    pub estimated_duration: Option<Duration>,
    pub association_id: Option<AssociationId>,
    pub project_id: Option<ProjectId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Task {
    /// Creates a task from only a title, using quick-capture defaults.
    pub fn new(title: impl Into<String>) -> Result<Self, TaskError> {
        let title = normalize_title(title.into())?;
        let now = Utc::now();
        Ok(Self {
            id: TaskId::new(),
            title,
            description: None,
            status: TaskStatus::Pending,
            importance: Importance::DEFAULT,
            commitment: CommitmentLevel::Required,
            deadline: None,
            estimated_duration: None,
            association_id: None,
            project_id: None,
            created_at: now,
            updated_at: now,
        })
    }

    pub(crate) fn restore(restored: RestoredTask) -> Result<Self, TaskError> {
        let title = normalize_title(restored.title)?;
        if restored
            .estimated_duration
            .is_some_and(|duration| duration.is_zero())
        {
            return Err(TaskError::ZeroEstimatedDuration);
        }

        let description = normalize_description(restored.description);
        Ok(Self {
            id: restored.id,
            title,
            description,
            status: restored.status,
            importance: restored.importance,
            commitment: restored.commitment,
            deadline: restored.deadline,
            estimated_duration: restored.estimated_duration,
            association_id: restored.association_id,
            project_id: restored.project_id,
            created_at: restored.created_at,
            updated_at: restored.updated_at,
        })
    }

    pub fn id(&self) -> TaskId {
        self.id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub const fn status(&self) -> TaskStatus {
        self.status
    }

    pub const fn importance(&self) -> Importance {
        self.importance
    }

    pub const fn commitment(&self) -> CommitmentLevel {
        self.commitment
    }

    pub fn deadline(&self) -> Option<&Deadline> {
        self.deadline.as_ref()
    }

    pub const fn estimated_duration(&self) -> Option<Duration> {
        self.estimated_duration
    }

    pub const fn association_id(&self) -> Option<AssociationId> {
        self.association_id
    }
    pub const fn project_id(&self) -> Option<ProjectId> {
        self.project_id
    }
    pub fn set_project_id(&mut self, project_id: Option<ProjectId>) {
        self.project_id = project_id;
        self.touch();
    }

    pub fn created_at(&self) -> &DateTime<Utc> {
        &self.created_at
    }

    pub fn updated_at(&self) -> &DateTime<Utc> {
        &self.updated_at
    }

    pub fn set_title(&mut self, title: impl Into<String>) -> Result<(), TaskError> {
        self.title = normalize_title(title.into())?;
        self.touch();
        Ok(())
    }

    pub fn set_description(&mut self, description: Option<String>) {
        self.description = normalize_description(description);
        self.touch();
    }

    pub fn set_status(&mut self, status: TaskStatus) {
        self.status = status;
        self.touch();
    }

    pub fn set_importance(&mut self, importance: u8) -> Result<(), TaskError> {
        self.importance = Importance::new(importance)?;
        self.touch();
        Ok(())
    }

    pub fn set_commitment(&mut self, commitment: CommitmentLevel) {
        self.commitment = commitment;
        self.touch();
    }

    pub fn set_deadline(&mut self, deadline: Option<Deadline>) {
        self.deadline = deadline;
        self.touch();
    }

    pub fn set_estimated_duration(&mut self, duration: Option<Duration>) -> Result<(), TaskError> {
        if duration.is_some_and(|value| value.is_zero()) {
            return Err(TaskError::ZeroEstimatedDuration);
        }
        self.estimated_duration = duration;
        self.touch();
        Ok(())
    }

    pub fn set_association_id(&mut self, association_id: Option<AssociationId>) {
        self.association_id = association_id;
        self.touch();
    }

    fn touch(&mut self) {
        self.updated_at = Utc::now();
    }
}

fn normalize_title(title: String) -> Result<String, TaskError> {
    let title = title.trim().to_owned();
    if title.is_empty() {
        Err(TaskError::EmptyTitle)
    } else {
        Ok(title)
    }
}

fn normalize_description(description: Option<String>) -> Option<String> {
    description.and_then(|value| {
        let trimmed = value.trim().to_owned();
        (!trimmed.is_empty()).then_some(trimmed)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_capture_generates_identity_and_defaults() {
        let task = Task::new("  Write report  ").unwrap();

        assert_eq!(task.title(), "Write report");
        assert_eq!(task.status(), TaskStatus::Pending);
        assert_eq!(task.importance().value(), 3);
        assert_eq!(task.commitment(), CommitmentLevel::Required);
        assert_eq!(task.deadline(), None);
        assert_eq!(task.estimated_duration(), None);
        assert!(!task.id().as_uuid().is_nil());
        assert_eq!(task.created_at(), task.updated_at());
    }

    #[test]
    fn rejects_blank_title_and_invalid_importance() {
        assert_eq!(Task::new("  ").unwrap_err(), TaskError::EmptyTitle);
        assert_eq!(Importance::new(0), Err(TaskError::InvalidImportance(0)));
        assert_eq!(Importance::new(6), Err(TaskError::InvalidImportance(6)));
    }

    #[test]
    fn updates_preserve_identity_and_creation_time() {
        let mut task = Task::new("Write report").unwrap();
        let id = task.id();
        let created_at = task.created_at().to_owned();

        task.set_title("  Submit report ").unwrap();
        task.set_importance(5).unwrap();
        task.set_status(TaskStatus::InProgress);

        assert_eq!(task.id(), id);
        assert_eq!(task.created_at(), &created_at);
        assert_eq!(task.title(), "Submit report");
        assert_eq!(task.importance().value(), 5);
        assert_eq!(task.status(), TaskStatus::InProgress);
        assert!(task.updated_at() >= &created_at);
        assert_eq!(task.set_title(" "), Err(TaskError::EmptyTitle));
        assert_eq!(task.set_importance(9), Err(TaskError::InvalidImportance(9)));
    }

    #[test]
    fn accepts_past_deadlines_and_rejects_zero_duration() {
        let mut task = Task::new("Review notes").unwrap();
        let past = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap();
        task.set_deadline(Some(Deadline::new(past, DeadlineKind::Hard)));
        assert_eq!(task.deadline().unwrap().kind(), DeadlineKind::Hard);
        assert_eq!(
            task.set_estimated_duration(Some(Duration::ZERO)),
            Err(TaskError::ZeroEstimatedDuration)
        );
    }
}
