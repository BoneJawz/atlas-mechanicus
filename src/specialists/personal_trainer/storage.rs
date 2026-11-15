use super::workout::{WorkoutLog, WorkoutLogError, WorkoutLogId};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

const STORE_VERSION: u32 = 1;

/// JSON persistence owned by the Personal Trainer specialist.
#[derive(Debug)]
pub struct PersonalTrainerStore {
    path: PathBuf,
    workouts: Vec<WorkoutLog>,
}

impl PersonalTrainerStore {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if !path.exists() {
            return Ok(Self {
                path,
                workouts: Vec::new(),
            });
        }
        let file = File::open(&path)?;
        let stored: StoreFile = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| invalid_data(format!("Could not read workout log: {error}")))?;
        if stored.version != STORE_VERSION {
            return Err(invalid_data(format!(
                "Unsupported workout store version {}.",
                stored.version
            )));
        }
        let mut ids = HashSet::with_capacity(stored.workouts.len());
        for workout in &stored.workouts {
            workout.validate().map_err(workout_error)?;
            if !ids.insert(workout.id()) {
                return Err(invalid_data(
                    "Workout store contains duplicate workout IDs.",
                ));
            }
        }
        Ok(Self {
            path,
            workouts: stored.workouts,
        })
    }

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
        Ok(base.join("AtlasMechanicus").join("personal_trainer.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn workouts(&self) -> &[WorkoutLog] {
        &self.workouts
    }

    pub fn get(&self, id: WorkoutLogId) -> Option<&WorkoutLog> {
        self.workouts.iter().find(|workout| workout.id() == id)
    }

    pub fn insert(&mut self, workout: WorkoutLog) -> io::Result<()> {
        workout.validate().map_err(workout_error)?;
        if self.workouts.iter().any(|saved| saved.id() == workout.id()) {
            return Err(invalid_data("A workout with that ID already exists."));
        }
        self.workouts.push(workout);
        if let Err(error) = self.save() {
            self.workouts.pop();
            return Err(error);
        }
        Ok(())
    }

    pub fn remove(&mut self, id: WorkoutLogId) -> io::Result<WorkoutLog> {
        let index = self
            .workouts
            .iter()
            .position(|workout| workout.id() == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Workout was not found."))?;
        let removed = self.workouts.remove(index);
        if let Err(error) = self.save() {
            self.workouts.insert(index, removed);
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
        let file = File::create(&self.path)?;
        serde_json::to_writer_pretty(
            &file,
            &StoreFile {
                version: STORE_VERSION,
                workouts: self.workouts.clone(),
            },
        )
        .map_err(|error| io::Error::other(format!("Could not save workout log: {error}")))?;
        file.sync_all()
    }
}

#[derive(Deserialize, Serialize)]
struct StoreFile {
    version: u32,
    workouts: Vec<WorkoutLog>,
}

fn workout_error(error: WorkoutLogError) -> io::Error {
    invalid_data(format!("Invalid workout log: {error}"))
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::specialists::personal_trainer::{ExerciseLog, WorkoutSet};
    use chrono::{TimeZone, Utc};

    #[test]
    fn saves_and_reloads_completed_workouts() {
        let path =
            std::env::temp_dir().join(format!("atlas-trainer-test-{}.json", uuid::Uuid::new_v4()));
        let mut store = PersonalTrainerStore::open(&path).unwrap();
        let exercise =
            ExerciseLog::new("Squat", vec![WorkoutSet::new(5, None, None).unwrap()]).unwrap();
        let workout = WorkoutLog::new(
            Utc.with_ymd_and_hms(2026, 11, 15, 15, 0, 0).unwrap(),
            vec![exercise],
            Vec::new(),
            None,
        )
        .unwrap();
        let id = workout.id();
        store.insert(workout.clone()).unwrap();
        let loaded = PersonalTrainerStore::open(&path).unwrap();
        assert_eq!(loaded.get(id), Some(&workout));
        drop(loaded);
        drop(store);
        fs::remove_file(path).unwrap();
    }
}
