use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::domain::task::RestoredTask;
use crate::domain::{DeadlineType, Importance, Task, TaskError, TaskId, TaskStatus};

const STORE_VERSION: u32 = 1;

/// A small JSON-backed task store. The file is portable and can be copied to
/// another machine to transfer tasks.
#[derive(Debug)]
pub struct TaskStore {
    path: PathBuf,
    tasks: Vec<Task>,
    next_id: u128,
}

impl TaskStore {
    /// Opens an existing store or starts an empty one at `path`.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if !path.exists() {
            return Ok(Self {
                path,
                tasks: Vec::new(),
                next_id: 1,
            });
        }

        let file = File::open(&path)?;
        let stored: StoreFile = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
        if stored.version != STORE_VERSION {
            return Err(invalid_data(format!(
                "Unsupported task store version {} (expected {STORE_VERSION}).",
                stored.version
            )));
        }

        let tasks = stored
            .tasks
            .into_iter()
            .map(Task::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        let next_id = tasks
            .iter()
            .map(|task| task.id().value())
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| invalid_data("Task ID space is exhausted."))?;

        Ok(Self {
            path,
            tasks,
            next_id,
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

    pub fn next_id(&self) -> TaskId {
        TaskId::new(self.next_id)
    }

    /// Adds a task and writes the updated store to disk.
    pub fn insert(&mut self, task: Task) -> io::Result<()> {
        if self.tasks.iter().any(|existing| existing.id() == task.id()) {
            return Err(invalid_data(format!(
                "A task with ID {} already exists.",
                task.id().value()
            )));
        }

        let next_id = task
            .id()
            .value()
            .max(self.next_id.saturating_sub(1))
            .checked_add(1)
            .ok_or_else(|| invalid_data("Task ID space is exhausted."))?;
        self.tasks.push(task);
        let previous_next_id = self.next_id;
        self.next_id = next_id;

        if let Err(error) = self.save() {
            self.tasks.pop();
            self.next_id = previous_next_id;
            return Err(error);
        }

        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        if let Some(parent) = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }

        let stored = StoreFile {
            version: STORE_VERSION,
            tasks: self
                .tasks
                .iter()
                .map(StoredTask::try_from)
                .collect::<io::Result<Vec<_>>>()?,
        };
        let file = File::create(&self.path)?;
        serde_json::to_writer_pretty(&file, &stored)
            .map_err(|error| io::Error::other(format!("Could not save task store: {error}")))?;
        file.sync_all()
    }
}

#[derive(Deserialize, Serialize)]
struct StoreFile {
    version: u32,
    tasks: Vec<StoredTask>,
}

#[derive(Deserialize, Serialize)]
struct StoredTask {
    id: String,
    title: String,
    description: Option<String>,
    status: TaskStatus,
    importance: u8,
    deadline_type: DeadlineType,
    deadline_unix_nanos: Option<String>,
    estimated_duration_nanos: Option<String>,
    created_at_unix_nanos: String,
    updated_at_unix_nanos: String,
}

impl TryFrom<&Task> for StoredTask {
    type Error = io::Error;

    fn try_from(task: &Task) -> Result<Self, Self::Error> {
        Ok(Self {
            id: task.id().value().to_string(),
            title: task.title().to_owned(),
            description: task.description().map(str::to_owned),
            status: task.status(),
            importance: task.importance().value(),
            deadline_type: task.deadline_type(),
            deadline_unix_nanos: task.deadline().map(time_to_unix_nanos).transpose()?,
            estimated_duration_nanos: task
                .estimated_duration()
                .map(duration_to_nanos)
                .transpose()?,
            created_at_unix_nanos: time_to_unix_nanos(task.created_at())?,
            updated_at_unix_nanos: time_to_unix_nanos(task.updated_at())?,
        })
    }
}

impl TryFrom<StoredTask> for Task {
    type Error = io::Error;

    fn try_from(stored: StoredTask) -> Result<Self, Self::Error> {
        let id = stored
            .id
            .parse::<u128>()
            .map_err(|_| invalid_data("Task ID is not a valid unsigned integer."))?;
        let importance = Importance::try_from(stored.importance)
            .map_err(|error| invalid_data(format_task_error(error)))?;
        let deadline = stored
            .deadline_unix_nanos
            .map(|value| parse_nanos(&value).and_then(unix_nanos_to_time))
            .transpose()?;
        let estimated_duration = stored
            .estimated_duration_nanos
            .map(|value| parse_nanos(&value).and_then(nanos_to_duration))
            .transpose()?;
        let created_at = unix_nanos_to_time(parse_nanos(&stored.created_at_unix_nanos)?)?;
        let updated_at = unix_nanos_to_time(parse_nanos(&stored.updated_at_unix_nanos)?)?;

        Task::restore(RestoredTask {
            id: TaskId::new(id),
            title: stored.title,
            description: stored.description,
            status: stored.status,
            importance,
            deadline_type: stored.deadline_type,
            deadline,
            estimated_duration,
            created_at,
            updated_at,
        })
        .map_err(|error| invalid_data(format_task_error(error)))
    }
}

fn time_to_unix_nanos(time: SystemTime) -> io::Result<String> {
    let nanos = time
        .duration_since(UNIX_EPOCH)
        .map_err(|_| invalid_data("Task timestamps before 1970 are unsupported."))?
        .as_nanos();
    Ok(nanos.to_string())
}

fn duration_to_nanos(duration: Duration) -> io::Result<String> {
    Ok(duration.as_nanos().to_string())
}

fn parse_nanos(value: &str) -> io::Result<u128> {
    value
        .parse()
        .map_err(|_| invalid_data("Stored nanosecond value is invalid."))
}

fn unix_nanos_to_time(nanos: u128) -> io::Result<SystemTime> {
    let seconds = u64::try_from(nanos / 1_000_000_000)
        .map_err(|_| invalid_data("Task timestamp is out of range."))?;
    let subsec_nanos = (nanos % 1_000_000_000) as u32;
    UNIX_EPOCH
        .checked_add(Duration::new(seconds, subsec_nanos))
        .ok_or_else(|| invalid_data("Task timestamp is out of range."))
}

fn nanos_to_duration(nanos: u128) -> io::Result<Duration> {
    let seconds = u64::try_from(nanos / 1_000_000_000)
        .map_err(|_| invalid_data("Estimated duration is too large to load."))?;
    let subsec_nanos = (nanos % 1_000_000_000) as u32;
    Ok(Duration::new(seconds, subsec_nanos))
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn format_task_error(error: TaskError) -> String {
    format!("Invalid task in stored data: {error:?}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "atlas-mechanicus-test-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn stores_and_reloads_tasks() {
        let path = test_path();
        let mut store = TaskStore::open(&path).unwrap();
        let task = Task::new(
            store.next_id(),
            "Prepare presentation",
            DeadlineType::Optional,
            None,
        )
        .unwrap()
        .with_importance(Importance::High)
        .with_estimated_duration(Duration::from_secs(90 * 60))
        .unwrap();
        store.insert(task.clone()).unwrap();

        let loaded = TaskStore::open(&path).unwrap();
        assert_eq!(loaded.tasks(), &[task]);
        assert_eq!(loaded.next_id().value(), 2);

        fs::remove_file(path).unwrap();
    }
}
