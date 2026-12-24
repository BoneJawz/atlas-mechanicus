use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::domain::task::RestoredTask;
use super::domain::{
    ActivityAssociation, AssociationError, AssociationId, AssociationPolicy, AvailabilityError,
    CommitmentLevel, DailyTimeRange, Deadline, DeadlineKind, FixedEvent, FixedEventError,
    FlexibleEvent, FlexibleEventError, FlexibleEventId, Importance, Project, ProjectId, QuotaId,
    Task, TaskError, TaskId, TaskStatus, Weekday, WeeklyAvailability, WorkQuota,
};

const STORE_VERSION: u32 = 10;

/// A small JSON-backed task store. Its file can be copied to transfer tasks.
#[derive(Debug)]
pub struct TaskStore {
    path: PathBuf,
    tasks: Vec<Task>,
    weekly_availability: WeeklyAvailability,
    association_policies: Vec<AssociationPolicy>,
    fixed_events: Vec<FixedEvent>,
    flexible_events: Vec<FlexibleEvent>,
    associations: Vec<ActivityAssociation>,
    quotas: Vec<WorkQuota>,
    projects: Vec<Project>,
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
                association_policies: Vec::new(),
                fixed_events: Vec::new(),
                flexible_events: Vec::new(),
                associations: Vec::new(),
                quotas: Vec::new(),
                projects: Vec::new(),
            });
        }

        let file = File::open(&path)?;
        let value: serde_json::Value = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
        let version = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| invalid_data("Task store has no valid version."))?;

        let projects = if version == 10 {
            let stored: Vec<StoredProject> = serde_json::from_value(
                value
                    .get("projects")
                    .cloned()
                    .ok_or_else(|| invalid_data("Task store has no projects list."))?,
            )
            .map_err(|error| invalid_data(error.to_string()))?;
            stored
                .into_iter()
                .map(TryInto::try_into)
                .collect::<io::Result<Vec<_>>>()?
        } else {
            Vec::new()
        };
        let (tasks, mut weekly_availability, fixed_events, associations, quotas, association_policies, flexible_events) = match version {
            1 => {
                let legacy: LegacyStoreFile = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                let weekly_availability = WeeklyAvailability::default();
                let tasks = legacy
                    .tasks
                    .into_iter()
                    .map(|task| migrate_legacy_task(task, weekly_availability.time_zone()))
                    .collect::<io::Result<Vec<_>>>()?;
                (tasks, weekly_availability, Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new())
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
                (tasks, weekly_availability, Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new())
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
                (tasks, availability, Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new())
            }
            4 => {
                let previous: StoreFileV4 = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                previous.weekly_availability.validate().map_err(availability_error)?;
                let tasks = previous.tasks.into_iter().map(Task::try_from).collect::<io::Result<Vec<_>>>()?;
                (tasks, previous.weekly_availability, Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new())
            }
            5 => {
                let previous: StoreFileV5 = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                previous.weekly_availability.validate().map_err(availability_error)?;
                let tasks = previous.tasks.into_iter().map(Task::try_from).collect::<io::Result<Vec<_>>>()?;
                let mut associations = Vec::new();
                let fixed_events = previous.fixed_events.into_iter().map(|event| {
                    let name = event.association.as_ref().map(|association| match association {
                        StoredEventAssociationV5::WorkQuota(value) | StoredEventAssociationV5::ActivityCategory(value) => value.clone(),
                    });
                    let association_id = name.map(|name| association_for_legacy_name(name, &mut associations)).transpose()?;
                    FixedEvent::new(event.title, event.start, event.end, association_id).map_err(fixed_event_error)
                }).collect::<io::Result<Vec<_>>>()?;
                (tasks, previous.weekly_availability, fixed_events, associations, Vec::new(), Vec::new(), Vec::new())
            }
            6 => {
                let previous: StoreFileV6 = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                previous
                    .weekly_availability
                    .validate()
                    .map_err(availability_error)?;
                let tasks = previous
                    .tasks
                    .into_iter()
                    .map(Task::try_from)
                    .collect::<io::Result<Vec<_>>>()?;
                let fixed_events = previous.fixed_events.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                let associations = previous.associations.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                let quotas = previous.quotas.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                validate_associations(&tasks, &fixed_events, &associations, &quotas)?;
                (tasks, previous.weekly_availability, fixed_events, associations, quotas, Vec::new(), Vec::new())
            }
            7 => {
                let previous: StoreFileV7 = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                let (weekly_availability, legacy_rules) = previous.weekly_availability.into_parts();
                weekly_availability.validate().map_err(availability_error)?;
                let tasks = previous.tasks.into_iter().map(Task::try_from).collect::<io::Result<Vec<_>>>()?;
                let fixed_events = previous.fixed_events.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                let associations = previous.associations.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                let quotas = previous.quotas.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                validate_associations(&tasks, &fixed_events, &associations, &quotas)?;
                let policies = legacy_rules.into_iter().map(|legacy| {
                    AssociationPolicy::from_legacy(
                        legacy.association_id,
                        legacy.windows_by_day,
                        legacy.hard_off_by_day,
                    )
                }).collect::<Vec<_>>();
                validate_policies(&policies, &associations)?;
                (tasks, weekly_availability, fixed_events, associations, quotas, policies, Vec::new())
            }
            8 => {
                let current: StoreFileV8 = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                current.weekly_availability.validate().map_err(availability_error)?;
                let tasks = current.tasks.into_iter().map(Task::try_from).collect::<io::Result<Vec<_>>>()?;
                let fixed_events = current.fixed_events.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                let associations = current.associations.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                let quotas = current.quotas.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                validate_associations(&tasks, &fixed_events, &associations, &quotas)?;
                validate_policies(&current.association_policies, &associations)?;
                (tasks, current.weekly_availability, fixed_events, associations, quotas, current.association_policies, Vec::new())
            }
            version if version == STORE_VERSION as u64 || version == 9 => {
                let current: StoreFileV10 = serde_json::from_value(value)
                    .map_err(|error| invalid_data(format!("Could not read task store: {error}")))?;
                current.weekly_availability.validate().map_err(availability_error)?;
                let tasks = current.tasks.into_iter().map(Task::try_from).collect::<io::Result<Vec<_>>>()?;
                let fixed_events = current.fixed_events.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                let flexible_events = current.flexible_events.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                let associations = current.associations.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                let quotas = current.quotas.into_iter().map(TryInto::try_into).collect::<io::Result<Vec<_>>>()?;
                validate_associations(&tasks, &fixed_events, &associations, &quotas)?;
                validate_flexible_event_associations(&flexible_events, &associations)?;
                validate_policies(&current.association_policies, &associations)?;
                (tasks, current.weekly_availability, fixed_events, associations, quotas, current.association_policies, flexible_events)
            }
            other => {
                return Err(invalid_data(format!(
                "Unsupported task store version {other} (supported versions: 1 through {STORE_VERSION})."
            )))
            }
        };
        weekly_availability.normalize_legacy_ranges();
        for policy in &association_policies {
            policy.validate().map_err(availability_error)?;
        }

        ensure_unique_ids(&tasks)?;
        validate_projects(&projects, &tasks, &associations)?;
        Ok(Self {
            path,
            tasks,
            weekly_availability,
            association_policies,
            fixed_events,
            flexible_events,
            associations,
            quotas,
            projects,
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

    pub fn association_policies(&self) -> &[AssociationPolicy] {
        &self.association_policies
    }

    pub fn association_policy(&self, id: AssociationId) -> Option<&AssociationPolicy> {
        self.association_policies
            .iter()
            .find(|policy| policy.association_id() == id)
    }

    pub fn fixed_events(&self) -> &[FixedEvent] {
        &self.fixed_events
    }

    pub fn flexible_events(&self) -> &[FlexibleEvent] {
        &self.flexible_events
    }

    pub fn associations(&self) -> &[ActivityAssociation] {
        &self.associations
    }
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    pub fn insert_project(&mut self, project: Project) -> io::Result<()> {
        let mut next = self.projects.clone();
        next.push(project);
        self.save_projects(next)
    }
    pub fn update_project(&mut self, project: Project) -> io::Result<()> {
        let mut next = self.projects.clone();
        let index = next
            .iter()
            .position(|item| item.id() == project.id())
            .ok_or_else(|| invalid_data("Project was not found."))?;
        next[index] = project;
        self.save_projects(next)
    }
    fn save_projects(&mut self, projects: Vec<Project>) -> io::Result<()> {
        validate_projects(&projects, &self.tasks, &self.associations)?;
        let previous = std::mem::replace(&mut self.projects, projects);
        if let Err(error) = self.save() {
            self.projects = previous;
            return Err(error);
        }
        Ok(())
    }
    pub fn quotas(&self) -> &[WorkQuota] {
        &self.quotas
    }

    pub fn insert_association(&mut self, association: ActivityAssociation) -> io::Result<()> {
        if self
            .associations
            .iter()
            .any(|item| item.name().eq_ignore_ascii_case(association.name()))
        {
            return Err(invalid_data(
                "An association with that name already exists.",
            ));
        }
        self.associations.push(association);
        if let Err(error) = self.save() {
            self.associations.pop();
            return Err(error);
        }
        Ok(())
    }

    pub fn remove_association(&mut self, index: usize) -> io::Result<ActivityAssociation> {
        if index >= self.associations.len() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Association was not found.",
            ));
        }
        let id = self.associations[index].id();
        if self
            .tasks
            .iter()
            .any(|task| task.association_id() == Some(id))
            || self
                .fixed_events
                .iter()
                .any(|event| event.association_id() == Some(id))
            || self
                .flexible_events
                .iter()
                .any(|event| event.association_id() == Some(id))
            || self.quotas.iter().any(|quota| quota.association_id() == id)
            || self
                .projects
                .iter()
                .any(|project| project.association_id() == id)
        {
            return Err(invalid_data(
                "This association is in use. Remove its task, event, or quota links first.",
            ));
        }
        let removed = self.associations.remove(index);
        let previous_policy = self
            .association_policies
            .iter()
            .position(|policy| policy.association_id() == id)
            .map(|position| (position, self.association_policies.remove(position)));
        if let Err(error) = self.save() {
            self.associations.insert(index, removed);
            if let Some((position, policy)) = previous_policy {
                self.association_policies.insert(position, policy);
            }
            return Err(error);
        }
        Ok(removed)
    }

    pub fn insert_quota(&mut self, quota: WorkQuota) -> io::Result<()> {
        if !self
            .associations
            .iter()
            .any(|association| association.id() == quota.association_id())
        {
            return Err(invalid_data("The quota's association was not found."));
        }
        self.quotas.push(quota);
        if let Err(error) = self.save() {
            self.quotas.pop();
            return Err(error);
        }
        Ok(())
    }

    pub fn remove_quota(&mut self, index: usize) -> io::Result<WorkQuota> {
        if index >= self.quotas.len() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Quota was not found.",
            ));
        }
        let removed = self.quotas.remove(index);
        if let Err(error) = self.save() {
            self.quotas.insert(index, removed);
            return Err(error);
        }
        Ok(removed)
    }

    pub fn insert_fixed_event(&mut self, event: FixedEvent) -> io::Result<()> {
        self.ensure_known_association(event.association_id())?;
        self.fixed_events.push(event);
        if let Err(error) = self.save() {
            self.fixed_events.pop();
            return Err(error);
        }
        Ok(())
    }

    pub fn remove_fixed_event(&mut self, index: usize) -> io::Result<FixedEvent> {
        if index >= self.fixed_events.len() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Fixed event was not found.",
            ));
        }
        let removed = self.fixed_events.remove(index);
        if let Err(error) = self.save() {
            self.fixed_events.insert(index, removed);
            return Err(error);
        }
        Ok(removed)
    }

    pub fn insert_flexible_event(&mut self, event: FlexibleEvent) -> io::Result<()> {
        self.ensure_known_association(event.association_id())?;
        if self
            .flexible_events
            .iter()
            .any(|stored| stored.id() == event.id())
        {
            return Err(invalid_data(
                "A flexible event with that ID already exists.",
            ));
        }
        self.flexible_events.push(event);
        if let Err(error) = self.save() {
            self.flexible_events.pop();
            return Err(error);
        }
        Ok(())
    }

    pub fn update_flexible_event(&mut self, index: usize, event: FlexibleEvent) -> io::Result<()> {
        self.ensure_known_association(event.association_id())?;
        let Some(previous) = self.flexible_events.get_mut(index) else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Flexible event was not found.",
            ));
        };
        if previous.id() != event.id() {
            return Err(invalid_data("A flexible event's ID cannot be changed."));
        }
        let previous = std::mem::replace(previous, event);
        if let Err(error) = self.save() {
            self.flexible_events[index] = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn remove_flexible_event(&mut self, index: usize) -> io::Result<FlexibleEvent> {
        if index >= self.flexible_events.len() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Flexible event was not found.",
            ));
        }
        let removed = self.flexible_events.remove(index);
        if let Err(error) = self.save() {
            self.flexible_events.insert(index, removed);
            return Err(error);
        }
        Ok(removed)
    }

    pub fn update_fixed_event(&mut self, index: usize, event: FixedEvent) -> io::Result<()> {
        self.ensure_known_association(event.association_id())?;
        let Some(previous) = self.fixed_events.get_mut(index) else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Fixed event was not found.",
            ));
        };
        let previous = std::mem::replace(previous, event);
        if let Err(error) = self.save() {
            self.fixed_events[index] = previous;
            return Err(error);
        }
        Ok(())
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

    pub fn set_association_policy(&mut self, policy: AssociationPolicy) -> io::Result<()> {
        validate_policies(std::slice::from_ref(&policy), &self.associations)?;
        policy.validate().map_err(availability_error)?;
        let previous = self
            .association_policies
            .iter()
            .position(|existing| existing.association_id() == policy.association_id())
            .map(|index| {
                (
                    index,
                    std::mem::replace(&mut self.association_policies[index], policy.clone()),
                )
            });
        if previous.is_none() {
            self.association_policies.push(policy);
        }
        if let Err(error) = self.save() {
            if let Some((index, old)) = previous {
                self.association_policies[index] = old;
            } else {
                self.association_policies.pop();
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn remove_association_policy(&mut self, association_id: AssociationId) -> io::Result<()> {
        let Some(index) = self
            .association_policies
            .iter()
            .position(|policy| policy.association_id() == association_id)
        else {
            return Ok(());
        };
        let removed = self.association_policies.remove(index);
        if let Err(error) = self.save() {
            self.association_policies.insert(index, removed);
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
        self.ensure_known_association(task.association_id())?;
        validate_task_project(&task, &self.projects)?;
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
        self.ensure_known_association(task.association_id())?;
        validate_task_project(&task, &self.projects)?;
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

        let stored = StoreFileV10 {
            version: STORE_VERSION,
            projects: self.projects.iter().map(StoredProject::from).collect(),
            tasks: self.tasks.iter().map(StoredTask::from).collect(),
            weekly_availability: self.weekly_availability.clone(),
            association_policies: self.association_policies.clone(),
            fixed_events: self
                .fixed_events
                .iter()
                .map(StoredFixedEventV6::from)
                .collect(),
            flexible_events: self
                .flexible_events
                .iter()
                .map(StoredFlexibleEvent::from)
                .collect(),
            associations: self
                .associations
                .iter()
                .map(StoredAssociation::from)
                .collect(),
            quotas: self.quotas.iter().map(StoredQuota::from).collect(),
        };
        let file = File::create(&self.path)?;
        serde_json::to_writer_pretty(&file, &stored)
            .map_err(|error| io::Error::other(format!("Could not save task store: {error}")))?;
        file.sync_all()
    }

    fn ensure_known_association(&self, association_id: Option<AssociationId>) -> io::Result<()> {
        if association_id.is_some_and(|id| !self.associations.iter().any(|item| item.id() == id)) {
            return Err(invalid_data("The selected association was not found."));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct StoreFileV6 {
    tasks: Vec<StoredTask>,
    weekly_availability: WeeklyAvailability,
    fixed_events: Vec<StoredFixedEventV6>,
    associations: Vec<StoredAssociation>,
    quotas: Vec<StoredQuota>,
}

#[derive(Deserialize, Serialize)]
struct StoreFileV10 {
    version: u32,
    #[serde(default)]
    projects: Vec<StoredProject>,
    tasks: Vec<StoredTask>,
    weekly_availability: WeeklyAvailability,
    association_policies: Vec<AssociationPolicy>,
    fixed_events: Vec<StoredFixedEventV6>,
    flexible_events: Vec<StoredFlexibleEvent>,
    associations: Vec<StoredAssociation>,
    quotas: Vec<StoredQuota>,
}

#[derive(Deserialize, Serialize)]
struct StoredFlexibleEvent {
    id: Uuid,
    title: String,
    window_start: DateTime<Utc>,
    window_end: DateTime<Utc>,
    duration_minutes: u64,
    association_id: Option<Uuid>,
}

impl From<&FlexibleEvent> for StoredFlexibleEvent {
    fn from(event: &FlexibleEvent) -> Self {
        Self {
            id: event.id().as_uuid(),
            title: event.title().to_owned(),
            window_start: event.window_start(),
            window_end: event.window_end(),
            duration_minutes: event.duration().as_secs() / 60,
            association_id: event.association_id().map(AssociationId::as_uuid),
        }
    }
}

impl TryFrom<StoredFlexibleEvent> for FlexibleEvent {
    type Error = io::Error;

    fn try_from(stored: StoredFlexibleEvent) -> Result<Self, Self::Error> {
        let duration_seconds = stored
            .duration_minutes
            .checked_mul(60)
            .ok_or_else(|| invalid_data("Invalid flexible event duration in task store."))?;
        FlexibleEvent::restore(
            FlexibleEventId::from_uuid(stored.id),
            stored.title,
            stored.window_start,
            stored.window_end,
            Duration::from_secs(duration_seconds),
            stored.association_id.map(AssociationId::from_uuid),
        )
        .map_err(flexible_event_error)
    }
}

#[derive(Deserialize)]
struct StoreFileV7 {
    tasks: Vec<StoredTask>,
    weekly_availability: StoredWeeklyAvailabilityV7,
    fixed_events: Vec<StoredFixedEventV6>,
    associations: Vec<StoredAssociation>,
    quotas: Vec<StoredQuota>,
}

#[derive(Deserialize, Serialize)]
struct StoreFileV8 {
    version: u32,
    tasks: Vec<StoredTask>,
    weekly_availability: WeeklyAvailability,
    association_policies: Vec<AssociationPolicy>,
    fixed_events: Vec<StoredFixedEventV6>,
    associations: Vec<StoredAssociation>,
    quotas: Vec<StoredQuota>,
}

#[derive(Deserialize)]
struct StoredWeeklyAvailabilityV7 {
    time_zone: chrono_tz::Tz,
    unavailable_by_day: [Vec<DailyTimeRange>; 7],
    #[serde(default)]
    association_rules: Vec<StoredAssociationRulesV7>,
}

#[derive(Deserialize)]
struct StoredAssociationRulesV7 {
    association_id: AssociationId,
    windows_by_day: [Vec<DailyTimeRange>; 7],
    hard_off_by_day: [Vec<DailyTimeRange>; 7],
}

impl StoredWeeklyAvailabilityV7 {
    fn into_parts(self) -> (WeeklyAvailability, Vec<StoredAssociationRulesV7>) {
        let mut availability = WeeklyAvailability::restore(self.time_zone, self.unavailable_by_day);
        availability.normalize_legacy_ranges();
        (availability, self.association_rules)
    }
}

#[derive(Deserialize)]
struct StoreFileV5 {
    tasks: Vec<StoredTask>,
    weekly_availability: WeeklyAvailability,
    fixed_events: Vec<StoredFixedEventV5>,
}

#[derive(Deserialize)]
struct StoreFileV4 {
    tasks: Vec<StoredTask>,
    weekly_availability: WeeklyAvailability,
}

#[derive(Deserialize, Serialize)]
struct StoredFixedEventV5 {
    title: String,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    association: Option<StoredEventAssociationV5>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", content = "value")]
enum StoredEventAssociationV5 {
    WorkQuota(String),
    ActivityCategory(String),
}

#[derive(Deserialize, Serialize)]
struct StoredFixedEventV6 {
    title: String,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    association_id: Option<Uuid>,
}

impl From<&FixedEvent> for StoredFixedEventV6 {
    fn from(event: &FixedEvent) -> Self {
        Self {
            title: event.title().to_owned(),
            start: event.start(),
            end: event.end(),
            association_id: event.association_id().map(AssociationId::as_uuid),
        }
    }
}

impl TryFrom<StoredFixedEventV6> for FixedEvent {
    type Error = io::Error;

    fn try_from(stored: StoredFixedEventV6) -> Result<Self, Self::Error> {
        FixedEvent::new(
            stored.title,
            stored.start,
            stored.end,
            stored.association_id.map(AssociationId::from_uuid),
        )
        .map_err(fixed_event_error)
    }
}

#[derive(Deserialize, Serialize)]
struct StoredAssociation {
    id: Uuid,
    name: String,
}

#[derive(Deserialize, Serialize)]
struct StoredQuota {
    id: Uuid,
    name: String,
    association_id: Uuid,
    target_nanos: String,
}

impl From<&ActivityAssociation> for StoredAssociation {
    fn from(value: &ActivityAssociation) -> Self {
        Self {
            id: value.id().as_uuid(),
            name: value.name().to_owned(),
        }
    }
}

impl TryFrom<StoredAssociation> for ActivityAssociation {
    type Error = io::Error;
    fn try_from(value: StoredAssociation) -> Result<Self, Self::Error> {
        ActivityAssociation::restore(AssociationId::from_uuid(value.id), value.name)
            .map_err(association_error)
    }
}

impl From<&WorkQuota> for StoredQuota {
    fn from(value: &WorkQuota) -> Self {
        Self {
            id: value.id().as_uuid(),
            name: value.name().to_owned(),
            association_id: value.association_id().as_uuid(),
            target_nanos: value.target().as_nanos().to_string(),
        }
    }
}

impl TryFrom<StoredQuota> for WorkQuota {
    type Error = io::Error;
    fn try_from(value: StoredQuota) -> Result<Self, Self::Error> {
        let target = parse_nanos(&value.target_nanos).and_then(nanos_to_duration)?;
        WorkQuota::restore(
            QuotaId::from_uuid(value.id),
            value.name,
            AssociationId::from_uuid(value.association_id),
            target,
        )
        .map_err(association_error)
    }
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
    #[serde(default)]
    association_id: Option<Uuid>,
    #[serde(default)]
    project_id: Option<Uuid>,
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
            association_id: task.association_id().map(AssociationId::as_uuid),
            project_id: task.project_id().map(ProjectId::as_uuid),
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
            association_id: stored.association_id.map(AssociationId::from_uuid),
            project_id: stored.project_id.map(ProjectId::from_uuid),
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
        association_id: None,
        project_id: None,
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
        association_id: None,
        project_id: None,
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

#[derive(Deserialize, Serialize)]
struct StoredProject {
    id: Uuid,
    name: String,
    association_id: Uuid,
    weekly_limit_percent: Option<u8>,
}
impl From<&Project> for StoredProject {
    fn from(project: &Project) -> Self {
        Self {
            id: project.id().as_uuid(),
            name: project.name().to_owned(),
            association_id: project.association_id().as_uuid(),
            weekly_limit_percent: project.weekly_limit_percent(),
        }
    }
}
impl TryFrom<StoredProject> for Project {
    type Error = io::Error;
    fn try_from(project: StoredProject) -> io::Result<Self> {
        Project::restore(
            ProjectId::from_uuid(project.id),
            project.name,
            AssociationId::from_uuid(project.association_id),
            project.weekly_limit_percent,
        )
        .map_err(|error| invalid_data(error.to_string()))
    }
}
fn validate_task_project(task: &Task, projects: &[Project]) -> io::Result<()> {
    if let Some(id) = task.project_id() {
        let project = projects
            .iter()
            .find(|project| project.id() == id)
            .ok_or_else(|| invalid_data("Task project was not found."))?;
        if task.association_id() != Some(project.association_id()) {
            return Err(invalid_data(
                "Task and project must use the same association.",
            ));
        }
    }
    Ok(())
}
fn validate_projects(
    projects: &[Project],
    tasks: &[Task],
    associations: &[ActivityAssociation],
) -> io::Result<()> {
    let mut ids = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    for project in projects {
        if !ids.insert(project.id())
            || !names.insert((project.association_id(), project.name().to_lowercase()))
        {
            return Err(invalid_data(
                "Duplicate project ID or name within an association.",
            ));
        }
        if !associations
            .iter()
            .any(|association| association.id() == project.association_id())
        {
            return Err(invalid_data("Project association was not found."));
        }
    }
    for task in tasks {
        validate_task_project(task, projects)?;
    }
    Ok(())
}

fn association_for_legacy_name(
    name: String,
    associations: &mut Vec<ActivityAssociation>,
) -> io::Result<AssociationId> {
    if let Some(existing) = associations
        .iter()
        .find(|association| association.name().eq_ignore_ascii_case(&name))
    {
        return Ok(existing.id());
    }
    let association = ActivityAssociation::new(name).map_err(association_error)?;
    let id = association.id();
    associations.push(association);
    Ok(id)
}

fn validate_associations(
    tasks: &[Task],
    events: &[FixedEvent],
    associations: &[ActivityAssociation],
    quotas: &[WorkQuota],
) -> io::Result<()> {
    let mut association_ids = std::collections::HashSet::with_capacity(associations.len());
    let mut names = std::collections::HashSet::with_capacity(associations.len());
    for association in associations {
        if !association_ids.insert(association.id())
            || !names.insert(association.name().to_lowercase())
        {
            return Err(invalid_data("Task store contains duplicate associations."));
        }
    }
    if tasks.iter().any(|task| {
        task.association_id()
            .is_some_and(|id| !association_ids.contains(&id))
    }) || events.iter().any(|event| {
        event
            .association_id()
            .is_some_and(|id| !association_ids.contains(&id))
    }) || quotas
        .iter()
        .any(|quota| !association_ids.contains(&quota.association_id()))
    {
        return Err(invalid_data(
            "Task store references an unknown association.",
        ));
    }
    let mut quota_ids = std::collections::HashSet::with_capacity(quotas.len());
    if quotas.iter().any(|quota| !quota_ids.insert(quota.id())) {
        return Err(invalid_data("Task store contains duplicate quota IDs."));
    }
    Ok(())
}

fn validate_flexible_event_associations(
    events: &[FlexibleEvent],
    associations: &[ActivityAssociation],
) -> io::Result<()> {
    let ids = associations
        .iter()
        .map(|item| item.id())
        .collect::<std::collections::HashSet<_>>();
    let mut event_ids = std::collections::HashSet::with_capacity(events.len());
    if events.iter().any(|event| {
        !event_ids.insert(event.id()) || event.association_id().is_some_and(|id| !ids.contains(&id))
    }) {
        return Err(invalid_data(
            "Flexible events contain duplicate IDs or reference an unknown association.",
        ));
    }
    Ok(())
}

fn validate_policies(
    policies: &[AssociationPolicy],
    associations: &[ActivityAssociation],
) -> io::Result<()> {
    let mut ids = std::collections::HashSet::with_capacity(policies.len());
    for policy in policies {
        if !ids.insert(policy.association_id()) {
            return Err(invalid_data(
                "Task store contains duplicate association policies.",
            ));
        }
        if !associations
            .iter()
            .any(|association| association.id() == policy.association_id())
        {
            return Err(invalid_data(
                "Association policy references an unknown association.",
            ));
        }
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

fn fixed_event_error(error: FixedEventError) -> io::Error {
    invalid_data(format!("Invalid stored fixed event: {error}"))
}

fn flexible_event_error(error: FlexibleEventError) -> io::Error {
    invalid_data(format!("Invalid flexible event: {error}"))
}

fn association_error(error: AssociationError) -> io::Error {
    invalid_data(format!("Invalid stored association: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v9_tasks_migrate_without_data_loss_then_project_links_and_caps_persist() {
        let path = test_path();
        let mut store = TaskStore::open(&path).unwrap();
        let work = ActivityAssociation::new("Work").unwrap();
        let work_id = work.id();
        store.insert_association(work).unwrap();
        let mut task = Task::new("Preserve me").unwrap();
        task.set_association_id(Some(work_id));
        task.set_description(Some("Original description".into()));
        store.insert(task.clone()).unwrap();
        let mut legacy: serde_json::Value =
            serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        legacy["version"] = 9.into();
        legacy.as_object_mut().unwrap().remove("projects");
        legacy["tasks"][0]
            .as_object_mut()
            .unwrap()
            .remove("project_id");
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let mut store = TaskStore::open(&path).unwrap();
        assert_eq!(store.list_tasks(), &[task.clone()]);
        assert!(store.projects().is_empty());
        let mut project = Project::new("Research", work_id).unwrap();
        project.set_weekly_limit_percent(Some(50)).unwrap();
        assert!(project.set_weekly_limit_percent(Some(101)).is_err());
        store.insert_project(project.clone()).unwrap();
        task.set_project_id(Some(project.id()));
        store.update(task.clone()).unwrap();
        let restored = TaskStore::open(&path).unwrap();
        assert_eq!(restored.projects(), &[project]);
        assert_eq!(restored.list_tasks(), &[task]);
        let value: serde_json::Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        assert_eq!(value["version"], 10);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_project_links_are_rejected_without_modifying_saved_tasks() {
        let path = test_path();
        let mut store = TaskStore::open(&path).unwrap();
        let work = ActivityAssociation::new("Work").unwrap();
        let id = work.id();
        store.insert_association(work).unwrap();
        let project = Project::new("Research", id).unwrap();
        store.insert_project(project.clone()).unwrap();
        let mut task = Task::new("Test").unwrap();
        store.insert(task.clone()).unwrap();
        let previous = store.list_tasks().to_vec();
        task.set_project_id(Some(project.id()));
        assert!(store.update(task.clone()).is_err());
        task.set_association_id(Some(id));
        task.set_project_id(Some(ProjectId::new()));
        assert!(store.update(task).is_err());
        assert_eq!(TaskStore::open(&path).unwrap().list_tasks(), previous);
        assert!(store.remove_association(0).is_err());
        fs::remove_file(path).unwrap();
    }
    use crate::domain::{ActivityAssociation, AssociationWindowType, Weekday, WorkQuota};
    use chrono::TimeZone;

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
        let association = ActivityAssociation::new("Work").unwrap();
        let association_id = association.id();
        store.insert_association(association.clone()).unwrap();
        let mut policy = AssociationPolicy::new(association_id);
        policy
            .add_window(
                AssociationWindowType::HardAllowed,
                Weekday::Monday,
                NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
                NaiveTime::from_hms_opt(17, 0, 0).unwrap(),
            )
            .unwrap();
        store.set_association_policy(policy.clone()).unwrap();
        store
            .insert_quota(
                WorkQuota::new(
                    "Weekly work",
                    association_id,
                    Duration::from_secs(30 * 3600),
                )
                .unwrap(),
            )
            .unwrap();
        let mut task = Task::new("Prepare presentation").unwrap();
        task.set_association_id(Some(association_id));
        task.set_importance(4).unwrap();
        task.set_commitment(CommitmentLevel::Optional);
        task.set_deadline(Some(Deadline::new(
            Utc::now().date_naive(),
            DeadlineKind::Soft,
        )));
        task.set_estimated_duration(Some(Duration::from_secs(90 * 60)))
            .unwrap();
        store.insert(task.clone()).unwrap();
        let event_start = Utc.with_ymd_and_hms(2026, 10, 21, 13, 0, 0).unwrap();
        let event = FixedEvent::new(
            "Work meeting",
            event_start,
            event_start + chrono::Duration::minutes(90),
            Some(association_id),
        )
        .unwrap();
        store.insert_fixed_event(event.clone()).unwrap();
        policy.add_all_day(AssociationWindowType::HardForbidden, Weekday::Sunday);
        store.set_association_policy(policy.clone()).unwrap();
        let mut availability = store.weekly_availability().clone();
        availability.add_all_day_off(Weekday::Saturday);
        store.set_weekly_availability(availability.clone()).unwrap();

        let loaded = TaskStore::open(&path).unwrap();
        assert_eq!(loaded.tasks(), &[task]);
        assert_eq!(loaded.weekly_availability(), &availability);
        assert_eq!(loaded.association_policy(association_id), Some(&policy));
        assert_eq!(loaded.fixed_events(), &[event]);
        assert_eq!(loaded.associations(), &[association]);
        assert_eq!(loaded.quotas().len(), 1);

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
    fn updates_fixed_events_persistently() {
        let path = test_path();
        let mut store = TaskStore::open(&path).unwrap();
        let start = Utc.with_ymd_and_hms(2026, 10, 21, 13, 0, 0).unwrap();
        store
            .insert_fixed_event(
                FixedEvent::new(
                    "Old meeting",
                    start,
                    start + chrono::Duration::hours(1),
                    None,
                )
                .unwrap(),
            )
            .unwrap();

        let updated_start = start + chrono::Duration::hours(2);
        let updated = FixedEvent::new(
            "Updated meeting",
            updated_start,
            updated_start + chrono::Duration::minutes(90),
            None,
        )
        .unwrap();
        store.update_fixed_event(0, updated.clone()).unwrap();

        let reloaded = TaskStore::open(&path).unwrap();
        assert_eq!(reloaded.fixed_events(), &[updated]);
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
        assert_eq!(monday[0].end_minute(), 1440);
        assert_eq!(tuesday.len(), 1);
        assert_eq!(tuesday[0].start_time().format("%H:%M").to_string(), "00:00");
        assert_eq!(tuesday[0].end_time().format("%H:%M").to_string(), "08:00");

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn migrates_v4_store_without_fixed_events() {
        let path = test_path();
        let json = r#"{
            "version": 4,
            "tasks": [],
            "weekly_availability": {
                "time_zone": "America/Indianapolis",
                "unavailable_by_day": [[], [], [], [], [], [], []]
            }
        }"#;
        fs::write(&path, json).unwrap();
        let store = TaskStore::open(&path).unwrap();
        assert!(store.fixed_events().is_empty());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn migrates_v5_event_associations_into_user_defined_associations() {
        let path = test_path();
        let json = r#"{
            "version": 5,
            "tasks": [],
            "weekly_availability": {
                "time_zone": "America/Indianapolis",
                "unavailable_by_day": [[], [], [], [], [], [], []]
            },
            "fixed_events": [{
                "title": "Gym",
                "start": "2026-10-21T13:00:00Z",
                "end": "2026-10-21T14:00:00Z",
                "association": {"type": "ActivityCategory", "value": "Personal"}
            }]
        }"#;
        fs::write(&path, json).unwrap();
        let store = TaskStore::open(&path).unwrap();
        assert_eq!(store.associations().len(), 1);
        assert_eq!(store.associations()[0].name(), "Personal");
        assert_eq!(
            store.fixed_events()[0].association_id(),
            Some(store.associations()[0].id())
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn preserves_v6_global_unavailable_periods() {
        let path = test_path();
        let json = r#"{
            "version": 6,
            "tasks": [],
            "weekly_availability": {
                "time_zone": "America/Indianapolis",
                "unavailable_by_day": [[{"start_minute": 480, "end_minute": 540}], [], [], [], [], [], []]
            },
            "fixed_events": [],
            "associations": [{"id": "00000000-0000-0000-0000-000000000001", "name": "Work"}],
            "quotas": []
        }"#;
        fs::write(&path, json).unwrap();

        let store = TaskStore::open(&path).unwrap();
        assert_eq!(
            store
                .weekly_availability()
                .unavailable_on(Weekday::Monday)
                .len(),
            1
        );
        assert!(store.association_policies().is_empty());

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn migrates_v7_association_rules_into_separate_policies() {
        let path = test_path();
        let json = r#"{
            "version": 7,
            "tasks": [],
            "weekly_availability": {
                "time_zone": "America/Indianapolis",
                "unavailable_by_day": [[{"start_minute": 0, "end_minute": 1439}], [], [], [], [], [], []],
                "association_rules": [{
                    "association_id": "00000000-0000-0000-0000-000000000001",
                    "windows_by_day": [[{"start_minute": 540, "end_minute": 720}], [], [], [], [], [], []],
                    "hard_off_by_day": [[{"start_minute": 600, "end_minute": 660}], [], [], [], [], [], []]
                }]
            },
            "fixed_events": [],
            "associations": [{"id": "00000000-0000-0000-0000-000000000001", "name": "Study"}],
            "quotas": []
        }"#;
        fs::write(&path, json).unwrap();

        let store = TaskStore::open(&path).unwrap();
        let id = store.associations()[0].id();
        let policy = store.association_policy(id).unwrap();
        assert_eq!(
            policy
                .windows_on(AssociationWindowType::HardAllowed, Weekday::Monday)
                .len(),
            1
        );
        assert_eq!(
            policy
                .windows_on(AssociationWindowType::HardForbidden, Weekday::Monday)
                .len(),
            1
        );
        assert_eq!(
            store.weekly_availability().unavailable_on(Weekday::Monday)[0].end_minute(),
            1440
        );

        fs::remove_file(path).unwrap();
    }
}
