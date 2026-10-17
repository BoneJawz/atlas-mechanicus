use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

/// A stable task identifier supplied by the caller.
///
/// ID generation is left to the application or persistence layer so the domain
/// model does not need an external random-number dependency.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TaskId(u128);

impl TaskId {
    pub const fn new(value: u128) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u128 {
        self.0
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
pub enum DeadlineType {
    Hard,
    Soft,
    Optional,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[repr(u8)]
pub enum Importance {
    VeryLow = 1,
    Low = 2,
    Normal = 3,
    High = 4,
    Critical = 5,
}

impl Importance {
    pub const fn value(self) -> u8 {
        self as u8
    }
}

impl TryFrom<u8> for Importance {
    type Error = TaskError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::VeryLow),
            2 => Ok(Self::Low),
            3 => Ok(Self::Normal),
            4 => Ok(Self::High),
            5 => Ok(Self::Critical),
            _ => Err(TaskError::InvalidImportance(value)),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TaskError {
    EmptyTitle,
    InvalidImportance(u8),
    DeadlineRequired(DeadlineType),
    DeadlineNotAllowed(DeadlineType),
    ZeroEstimatedDuration,
}

/// A unit of work with basic domain validation and no scheduling behavior.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Task {
    id: TaskId,
    title: String,
    description: Option<String>,
    status: TaskStatus,
    importance: Importance,
    deadline_type: DeadlineType,
    deadline: Option<SystemTime>,
    estimated_duration: Option<Duration>,
    created_at: SystemTime,
    updated_at: SystemTime,
}

pub(crate) struct RestoredTask {
    pub id: TaskId,
    pub title: String,
    pub description: Option<String>,
    pub status: TaskStatus,
    pub importance: Importance,
    pub deadline_type: DeadlineType,
    pub deadline: Option<SystemTime>,
    pub estimated_duration: Option<Duration>,
    pub created_at: SystemTime,
    pub updated_at: SystemTime,
}

impl Task {
    pub fn new(
        id: TaskId,
        title: impl Into<String>,
        deadline_type: DeadlineType,
        deadline: Option<SystemTime>,
    ) -> Result<Self, TaskError> {
        let title = title.into().trim().to_owned();
        if title.is_empty() {
            return Err(TaskError::EmptyTitle);
        }
        validate_deadline(deadline_type, deadline)?;

        let now = SystemTime::now();
        Ok(Self {
            id,
            title,
            description: None,
            status: TaskStatus::Pending,
            importance: Importance::Normal,
            deadline_type,
            deadline,
            estimated_duration: None,
            created_at: now,
            updated_at: now,
        })
    }

    pub(crate) fn restore(restored: RestoredTask) -> Result<Self, TaskError> {
        let title = restored.title.trim().to_owned();
        if title.is_empty() {
            return Err(TaskError::EmptyTitle);
        }
        validate_deadline(restored.deadline_type, restored.deadline)?;
        if restored
            .estimated_duration
            .is_some_and(|duration| duration.is_zero())
        {
            return Err(TaskError::ZeroEstimatedDuration);
        }

        let description = restored.description.and_then(|value| {
            let trimmed = value.trim().to_owned();
            (!trimmed.is_empty()).then_some(trimmed)
        });

        Ok(Self {
            id: restored.id,
            title,
            description,
            status: restored.status,
            importance: restored.importance,
            deadline_type: restored.deadline_type,
            deadline: restored.deadline,
            estimated_duration: restored.estimated_duration,
            created_at: restored.created_at,
            updated_at: restored.updated_at,
        })
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.set_description(Some(description.into()));
        self
    }

    pub fn with_importance(mut self, importance: Importance) -> Self {
        self.importance = importance;
        self.touch();
        self
    }

    pub fn with_estimated_duration(mut self, duration: Duration) -> Result<Self, TaskError> {
        self.set_estimated_duration(Some(duration))?;
        Ok(self)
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

    pub fn status(&self) -> TaskStatus {
        self.status
    }

    pub fn importance(&self) -> Importance {
        self.importance
    }

    pub fn deadline_type(&self) -> DeadlineType {
        self.deadline_type
    }

    pub fn deadline(&self) -> Option<SystemTime> {
        self.deadline
    }

    pub fn estimated_duration(&self) -> Option<Duration> {
        self.estimated_duration
    }

    pub fn created_at(&self) -> SystemTime {
        self.created_at
    }

    pub fn updated_at(&self) -> SystemTime {
        self.updated_at
    }

    pub fn set_title(&mut self, title: impl Into<String>) -> Result<(), TaskError> {
        let title = title.into().trim().to_owned();
        if title.is_empty() {
            return Err(TaskError::EmptyTitle);
        }
        self.title = title;
        self.touch();
        Ok(())
    }

    pub fn set_description(&mut self, description: Option<String>) {
        self.description = description.and_then(|value| {
            let trimmed = value.trim().to_owned();
            (!trimmed.is_empty()).then_some(trimmed)
        });
        self.touch();
    }

    pub fn set_status(&mut self, status: TaskStatus) {
        self.status = status;
        self.touch();
    }

    pub fn set_importance(&mut self, importance: Importance) {
        self.importance = importance;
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

    fn touch(&mut self) {
        self.updated_at = SystemTime::now();
    }
}

fn validate_deadline(
    deadline_type: DeadlineType,
    deadline: Option<SystemTime>,
) -> Result<(), TaskError> {
    match (deadline_type, deadline) {
        (DeadlineType::Hard | DeadlineType::Soft, None) => {
            Err(TaskError::DeadlineRequired(deadline_type))
        }
        (DeadlineType::Optional, Some(_)) => Err(TaskError::DeadlineNotAllowed(deadline_type)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(deadline_type: DeadlineType, deadline: Option<SystemTime>) -> Result<Task, TaskError> {
        Task::new(TaskId::new(1), "  Write report  ", deadline_type, deadline)
    }

    #[test]
    fn trims_title_and_applies_defaults() {
        let task = task(DeadlineType::Optional, None).unwrap();

        assert_eq!(task.title(), "Write report");
        assert_eq!(task.status(), TaskStatus::Pending);
        assert_eq!(task.importance(), Importance::Normal);
        assert_eq!(task.deadline(), None);
        assert_eq!(task.created_at(), task.updated_at());
    }

    #[test]
    fn rejects_blank_title() {
        assert_eq!(
            Task::new(TaskId::new(1), "  ", DeadlineType::Optional, None).unwrap_err(),
            TaskError::EmptyTitle
        );
    }

    #[test]
    fn validates_deadline_combinations() {
        assert_eq!(
            task(DeadlineType::Hard, None).unwrap_err(),
            TaskError::DeadlineRequired(DeadlineType::Hard)
        );
        assert_eq!(
            task(DeadlineType::Soft, None).unwrap_err(),
            TaskError::DeadlineRequired(DeadlineType::Soft)
        );
        assert_eq!(
            task(DeadlineType::Optional, Some(SystemTime::now())).unwrap_err(),
            TaskError::DeadlineNotAllowed(DeadlineType::Optional)
        );
    }

    #[test]
    fn rejects_zero_estimated_duration() {
        let error = task(DeadlineType::Optional, None)
            .unwrap()
            .with_estimated_duration(Duration::ZERO)
            .unwrap_err();

        assert_eq!(error, TaskError::ZeroEstimatedDuration);
    }
}
