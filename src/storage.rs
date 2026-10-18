use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::task::RestoredTask;
use crate::domain::{
    AvailabilityError, CommitmentLevel, Deadline, DeadlineKind, Importance, Task, TaskError,
    TaskId, TaskStatus, Weekday, WeeklyAvailability,
};

const STORE_VERSION: u32 = 4;

/// A small JSON-backed task store. Its file can be copied to transfer tasks.
#[derive(Debug)]
pub struct TaskStore {
    path: PathBuf,
    tasks: Vec<Task>,
    weekly_availability: WeeklyAvailability,
}

impl TaskStore {
    /// Opens an existing store or starts an empty one at `path`.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if !path.exists() {
            return Ok(Self {
                path,
                tasks: Vec::new(),
                weekly_availability: WeeklyAvailability::default(),
            });
        }

        let file = File::open(&path)?;
        let value: serde_json::Value = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
        let version = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| invalid_data("Task store has no valid version."))?;

        let (tasks, weekly_availability) = match version {
            1 => {
                let legacy: LegacyStoreFile = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                let weekly_availability = WeeklyAvailability::default();
                let tasks = legacy
                    .tasks
                    .into_iter()
                    .map(|task| migrate_legacy_task(task, weekly_availability.time_zone()))
                    .collect::<io::Result<Vec<_>>>()?;
                (tasks, weekly_availability)
            }
            2 => {
                let previous: StoreFileV2 = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                let weekly_availability = WeeklyAvailability::default();
                let tasks = previous
                    .tasks
                    .into_iter()
                    .map(|task| migrate_v2_task(task, weekly_availability.time_zone()))
                    .collect::<io::Result<Vec<_>>>()?;
                (tasks, weekly_availability)
            }
            3 => {
                let previous: StoreFileV3 = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                let mut availability =
                    WeeklyAvailability::new(previous.weekly_availability.time_zone);
                for period in previous.weekly_availability.unavailable {
                    match (period.start, period.end) {
                        (None, None) => availability.add_all_day_off(period.weekday),
                        (Some(start), Some(end)) => availability
                            .add_unavailable_period(period.weekday, start, end)
                            .map_err(availability_error)?,
                        _ => return Err(invalid_data("Invalid legacy unavailable period.")),
                    }
                }
                let tasks = previous
                    .tasks
                    .into_iter()
                    .map(Task::try_from)
                    .collect::<io::Result<Vec<_>>>()?;
                (tasks, availability)
            }
            version if version == STORE_VERSION as u64 => {
                let current: StoreFileV4 = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                current
                    .weekly_availability
                    .validate()
                    .map_err(availability_error)?;
                let tasks = current
                    .tasks
                    .into_iter()
                    .map(Task::try_from)
                    .collect::<io::Result<Vec<_>>>()?;
                (tasks, current.weekly_availability)
            }
            other => {
                return Err(invalid_data(format!(
                "Unsupported task store version {other} (supported: 1, 2, 3, and {STORE_VERSION})."
            )))
            }
        };

        ensure_unique_ids(&tasks)?;
        Ok(Self {
            path,
            tasks,
            weekly_availability,
        })
    }

    /// Opens the default per-user data file, outside the project directory.
    pub fn open_default() -> io::Result<Self> {
        Self::open(Self::default_path()?)
    }

    pub fn default_path() -> io::Result<PathBuf> {
        let base = if let Some(path) = std::env::var_os("LOCALAPPDATA") {
            PathBuf::from(path)
        } else if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
            PathBuf::from(path)
        } else if let Some(path) = std::env::var_os("HOME") {
            PathBuf::from(path).join(".local").join("share")
        } else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Could not find a per-user data directory.",
            ));
        };

        Ok(base.join("AtlasMechanicus").join("tasks.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn tasks(&self) -> &[Task] {
        &self.tasks
    }

    /// Returns all stored tasks for display or further filtering by a caller.
    pub fn list_tasks(&self) -> &[Task] {
        &self.tasks
    }

    pub fn weekly_availability(&self) -> &WeeklyAvailability {
        &self.weekly_availability
    }

    /// Replaces the recurring weekly blocked-time rules and saves them.
    pub fn set_weekly_availability(&mut self, availability: WeeklyAvailability) -> io::Result<()> {
        availability.validate().map_err(availability_error)?;
        let previous = std::mem::replace(&mut self.weekly_availability, availability);
        if let Err(error) = self.save() {
            self.weekly_availability = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Finds one stored task by its stable identity.
    pub fn get_task(&self, id: TaskId) -> Option<&Task> {
        self.tasks.iter().find(|task| task.id() == id)
    }

    /// Adds a task and writes the updated store to disk.
    pub fn insert(&mut self, task: Task) -> io::Result<()> {
        if self.tasks.iter().any(|existing| existing.id() == task.id()) {
            return Err(invalid_data(format!(
                "A task with ID {} already exists.",
                task.id().as_uuid()
            )));
        }

        self.tasks.push(task);
        if let Err(error) = self.save() {
            self.tasks.pop();
            return Err(error);
        }
        Ok(())
    }

    /// Replaces an existing task with the same identity and persists the update.
    pub fn update(&mut self, task: Task) -> io::Result<()> {
        self.update_task(task)
    }

    /// Replaces an existing task with the same identity and persists the update.
    pub fn update_task(&mut self, task: Task) -> io::Result<()> {
        let index = self
            .tasks
            .iter()
            .position(|existing| existing.id() == task.id())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Task was not found."))?;
        let previous = std::mem::replace(&mut self.tasks[index], task);
        if let Err(error) = self.save() {
            self.tasks[index] = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Removes a task by ID, persists the change, and returns the removed task.
    pub fn remove_task(&mut self, id: TaskId) -> io::Result<Task> {
        let index = self
            .tasks
            .iter()
            .position(|task| task.id() == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Task was not found."))?;
        let removed = self.tasks.remove(index);
        if let Err(error) = self.save() {
            self.tasks.insert(index, removed);
            return Err(error);
        }
        Ok(removed)
    }

    fn save(&self) -> io::Result<()> {
        if let Some(parent) = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }

        let stored = StoreFileV4 {
            version: STORE_VERSION,
            tasks: self.tasks.iter().map(StoredTask::from).collect(),
            weekly_availability: self.weekly_availability.clone(),
        };
        let file = File::create(&self.path)?;
        serde_json::to_writer_pretty(&file, &stored)
            .map_err(|error| io::Error::other(format!("Could not save task store: {error}")))?;
        file.sync_all()
    }
}

#[derive(Deserialize, Serialize)]
struct StoreFileV4 {
    version: u32,
    tasks: Vec<StoredTask>,
    weekly_availability: WeeklyAvailability,
}

#[derive(Deserialize)]
struct StoreFileV3 {
    tasks: Vec<StoredTask>,
    weekly_availability: StoredWeeklyAvailabilityV3,
}

#[derive(Deserialize)]
struct StoredWeeklyAvailabilityV3 {
    time_zone: chrono_tz::Tz,
    unavailable: Vec<StoredUnavailablePeriodV3>,
}

#[derive(Deserialize)]
struct StoredUnavailablePeriodV3 {
    weekday: Weekday,
    start: Option<NaiveTime>,
    end: Option<NaiveTime>,
}

#[derive(Deserialize, Serialize)]
struct StoredTask {
    id: Uuid,
    title: String,
    description: Option<String>,
    status: TaskStatus,
    importance: u8,
    commitment: CommitmentLevel,
    deadline: Option<StoredDeadline>,
    estimated_duration_nanos: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Deserialize, Serialize)]
struct StoredDeadline {
    due_date: NaiveDate,
    kind: DeadlineKind,
}

#[derive(Deserialize)]
struct StoreFileV2 {
    tasks: Vec<StoredTaskV2>,
}

#[derive(Deserialize)]
struct StoredTaskV2 {
    id: Uuid,
    title: String,
    description: Option<String>,
    status: TaskStatus,
    importance: u8,
    commitment: CommitmentLevel,
    deadline: Option<StoredDeadlineV2>,
    estimated_duration_nanos: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct StoredDeadlineV2 {
    at: DateTime<Utc>,
    kind: DeadlineKind,
}

impl From<&Task> for StoredTask {
    fn from(task: &Task) -> Self {
        Self {
            id: task.id().as_uuid(),
            title: task.title().to_owned(),
            description: task.description().map(str::to_owned),
            status: task.status(),
            importance: task.importance().value(),
            commitment: task.commitment(),
            deadline: task.deadline().map(|deadline| StoredDeadline {
                due_date: deadline.due_date(),
                kind: deadline.kind(),
            }),
            estimated_duration_nanos: task
                .estimated_duration()
                .map(|duration| duration.as_nanos().to_string()),
            created_at: task.created_at().to_owned(),
            updated_at: task.updated_at().to_owned(),
        }
    }
}

impl TryFrom<StoredTask> for Task {
    type Error = io::Error;

    fn try_from(stored: StoredTask) -> Result<Self, Self::Error> {
        let importance = Importance::new(stored.importance)
            .map_err(|error| invalid_data(format_task_error(error)))?;
        let deadline = stored
            .deadline
            .map(|value| Deadline::new(value.due_date, value.kind));
        let estimated_duration = stored
            .estimated_duration_nanos
            .map(|value| parse_nanos(&value).and_then(nanos_to_duration))
            .transpose()?;

        Task::restore(RestoredTask {
            id: TaskId::from_uuid(stored.id),
            title: stored.title,
            description: stored.description,
            status: stored.status,
            importance,
            commitment: stored.commitment,
            deadline,
            estimated_duration,
            created_at: stored.created_at,
            updated_at: stored.updated_at,
        })
        .map_err(|error| invalid_data(format_task_error(error)))
    }
}

#[derive(Deserialize)]
struct LegacyStoreFile {
    tasks: Vec<LegacyStoredTask>,
}

#[derive(Deserialize)]
struct LegacyStoredTask {
    id: String,
    title: String,
    description: Option<String>,
    status: TaskStatus,
    importance: u8,
    deadline_type: LegacyDeadlineType,
    deadline_unix_nanos: Option<String>,
    estimated_duration_nanos: Option<String>,
    created_at_unix_nanos: String,
    updated_at_unix_nanos: String,
}

#[derive(Deserialize)]
enum LegacyDeadlineType {
    Hard,
    Soft,
    Optional,
}

fn migrate_legacy_task(legacy: LegacyStoredTask, time_zone: chrono_tz::Tz) -> io::Result<Task> {
    let old_id = legacy
        .id
        .parse::<u128>()
        .map_err(|_| invalid_data("Legacy task ID is invalid."))?;
    let importance = Importance::new(legacy.importance)
        .map_err(|error| invalid_data(format_task_error(error)))?;
    let (commitment, deadline_kind) = match legacy.deadline_type {
        LegacyDeadlineType::Hard => (CommitmentLevel::Required, Some(DeadlineKind::Hard)),
        LegacyDeadlineType::Soft => (CommitmentLevel::Required, Some(DeadlineKind::Soft)),
        LegacyDeadlineType::Optional => (CommitmentLevel::Optional, None),
    };
    let deadline = match (deadline_kind, legacy.deadline_unix_nanos) {
        (Some(kind), Some(value)) => Some(Deadline::new(
            parse_legacy_time(&value)?
                .with_timezone(&time_zone)
                .date_naive(),
            kind,
        )),
        (Some(_), None) => return Err(invalid_data("Legacy required deadline is missing.")),
        (None, Some(_)) => {
            return Err(invalid_data(
                "Legacy optional task unexpectedly has a deadline.",
            ))
        }
        (None, None) => None,
    };
    let estimated_duration = legacy
        .estimated_duration_nanos
        .map(|value| parse_nanos(&value).and_then(nanos_to_duration))
        .transpose()?;

    Task::restore(RestoredTask {
        id: TaskId::from_uuid(Uuid::from_u128(old_id)),
        title: legacy.title,
        description: legacy.description,
        status: legacy.status,
        importance,
        commitment,
        deadline,
        estimated_duration,
        created_at: parse_legacy_time(&legacy.created_at_unix_nanos)?,
        updated_at: parse_legacy_time(&legacy.updated_at_unix_nanos)?,
    })
    .map_err(|error| invalid_data(format_task_error(error)))
}

fn migrate_v2_task(previous: StoredTaskV2, time_zone: chrono_tz::Tz) -> io::Result<Task> {
    let importance = Importance::new(previous.importance)
        .map_err(|error| invalid_data(format_task_error(error)))?;
    let deadline = previous
        .deadline
        .map(|value| Deadline::new(value.at.with_timezone(&time_zone).date_naive(), value.kind));
    let estimated_duration = previous
        .estimated_duration_nanos
        .map(|value| parse_nanos(&value).and_then(nanos_to_duration))
        .transpose()?;

    Task::restore(RestoredTask {
        id: TaskId::from_uuid(previous.id),
        title: previous.title,
        description: previous.description,
        status: previous.status,
        importance,
        commitment: previous.commitment,
        deadline,
        estimated_duration,
        created_at: previous.created_at,
        updated_at: previous.updated_at,
    })
    .map_err(|error| invalid_data(format_task_error(error)))
}

fn parse_legacy_time(value: &str) -> io::Result<DateTime<Utc>> {
    let nanos = parse_nanos(value)?;
    let seconds = i64::try_from(nanos / 1_000_000_000)
        .map_err(|_| invalid_data("Legacy timestamp is out of range."))?;
    let subsec_nanos = (nanos % 1_000_000_000) as u32;
    DateTime::from_timestamp(seconds, subsec_nanos)
        .ok_or_else(|| invalid_data("Legacy timestamp is out of range."))
}

fn parse_nanos(value: &str) -> io::Result<u128> {
    value
        .parse()
        .map_err(|_| invalid_data("Stored nanosecond value is invalid."))
}

fn nanos_to_duration(nanos: u128) -> io::Result<Duration> {
    let seconds = u64::try_from(nanos / 1_000_000_000)
        .map_err(|_| invalid_data("Estimated duration is too large to load."))?;
    let subsec_nanos = (nanos % 1_000_000_000) as u32;
    Ok(Duration::new(seconds, subsec_nanos))
}

fn ensure_unique_ids(tasks: &[Task]) -> io::Result<()> {
    let mut ids = std::collections::HashSet::with_capacity(tasks.len());
    if tasks.iter().any(|task| !ids.insert(task.id())) {
        return Err(invalid_data("Task store contains duplicate task IDs."));
    }
    Ok(())
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn format_task_error(error: TaskError) -> String {
    format!("Invalid task in stored data: {error}")
}

fn availability_error(error: AvailabilityError) -> io::Error {
    invalid_data(format!("Invalid weekly availability: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Weekday;

    fn test_path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "atlas-mechanicus-test-{}-{}.json",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ))
    }

    #[test]
    fn stores_and_reloads_tasks() {
        let path = test_path();
        let mut store = TaskStore::open(&path).unwrap();
        let mut task = Task::new("Prepare presentation").unwrap();
        task.set_importance(4).unwrap();
        task.set_commitment(CommitmentLevel::Optional);
        task.set_deadline(Some(Deadline::new(
            Utc::now().date_naive(),
            DeadlineKind::Soft,
        )));
        task.set_estimated_duration(Some(Duration::from_secs(90 * 60)))
            .unwrap();
        store.insert(task.clone()).unwrap();
        let mut availability = WeeklyAvailability::default();
        availability.add_all_day_off(Weekday::Sunday);
        store.set_weekly_availability(availability.clone()).unwrap();

        let loaded = TaskStore::open(&path).unwrap();
        assert_eq!(loaded.tasks(), &[task]);
        assert_eq!(loaded.weekly_availability(), &availability);

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn lists_updates_and_removes_tasks_persistently() {
        let path = test_path();
        let mut store = TaskStore::open(&path).unwrap();
        let original = Task::new("Initial title").unwrap();
        let removable = Task::new("Remove this task").unwrap();
        let original_id = original.id();
        let removable_id = removable.id();
        store.insert(original).unwrap();
        store.insert(removable).unwrap();

        assert_eq!(store.list_tasks().len(), 2);
        let mut changed = store.get_task(original_id).unwrap().clone();
        changed.set_title("Updated title").unwrap();
        store.update_task(changed).unwrap();

        let removed = store.remove_task(removable_id).unwrap();
        assert_eq!(removed.title(), "Remove this task");
        assert!(store.get_task(removable_id).is_none());

        let reloaded = TaskStore::open(&path).unwrap();
        assert_eq!(reloaded.list_tasks().len(), 1);
        assert_eq!(
            reloaded.get_task(original_id).unwrap().title(),
            "Updated title"
        );
        assert!(reloaded.get_task(removable_id).is_none());

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn migrates_the_previous_numeric_id_and_deadline_format() {
        let path = test_path();
        let old_time = "1000000000000000000";
        let json = format!(
            r#"{{"version":1,"tasks":[{{"id":"42","title":"Old task","description":null,"status":"Pending","importance":3,"deadline_type":"Soft","deadline_unix_nanos":"{old_time}","estimated_duration_nanos":null,"created_at_unix_nanos":"{old_time}","updated_at_unix_nanos":"{old_time}"}}]}}"#
        );
        fs::write(&path, json).unwrap();

        let store = TaskStore::open(&path).unwrap();
        let task = &store.tasks()[0];
        assert_eq!(task.id().as_uuid(), Uuid::from_u128(42));
        assert_eq!(task.commitment(), CommitmentLevel::Required);
        assert_eq!(task.deadline().unwrap().kind(), DeadlineKind::Soft);

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn migrates_timestamp_deadlines_to_local_calendar_dates() {
        let path = test_path();
        let json = r#"{
            "version": 2,
            "tasks": [{
                "id": "00000000-0000-0000-0000-00000000002a",
                "title": "Old format task",
                "description": null,
                "status": "Pending",
                "importance": 3,
                "commitment": "Required",
                "deadline": {"at": "2026-10-18T02:00:00Z", "kind": "Hard"},
                "estimated_duration_nanos": null,
                "created_at": "2026-10-17T12:00:00Z",
                "updated_at": "2026-10-17T12:00:00Z"
            }]
        }"#;
        fs::write(&path, json).unwrap();

        let store = TaskStore::open(&path).unwrap();
        assert_eq!(
            store.tasks()[0].deadline().unwrap().due_date(),
            NaiveDate::from_ymd_opt(2026, 10, 17).unwrap()
        );

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn migrates_v3_overnight_availability_to_daily_ranges() {
        let path = test_path();
        let json = r#"{
            "version": 3,
            "tasks": [],
            "weekly_availability": {
                "time_zone": "America/Indianapolis",
                "unavailable": [
                    {"weekday": "Monday", "start": "17:00:00", "end": "08:00:00"},
                    {"weekday": "Monday", "start": "18:00:00", "end": "20:00:00"}
                ]
            }
        }"#;
        fs::write(&path, json).unwrap();

        let store = TaskStore::open(&path).unwrap();
        let monday = store.weekly_availability().unavailable_on(Weekday::Monday);
        let tuesday = store.weekly_availability().unavailable_on(Weekday::Tuesday);
        assert_eq!(monday.len(), 1);
        assert_eq!(monday[0].start_time().format("%H:%M").to_string(), "17:00");
        assert_eq!(monday[0].end_time().format("%H:%M").to_string(), "23:59");
        assert_eq!(tuesday.len(), 1);
        assert_eq!(tuesday[0].start_time().format("%H:%M").to_string(), "00:00");
        assert_eq!(tuesday[0].end_time().format("%H:%M").to_string(), "08:00");

        fs::remove_file(path).unwrap();
    }
}
