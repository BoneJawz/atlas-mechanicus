use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct WorkoutLogId(Uuid);

impl WorkoutLogId {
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

impl Default for WorkoutLogId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum MassUnit {
    Pounds,
    Kilograms,
}

impl fmt::Display for MassUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pounds => f.write_str("lb"),
            Self::Kilograms => f.write_str("kg"),
        }
    }
}

/// A positive mass used for body mass or exercise load.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Mass {
    amount: f64,
    unit: MassUnit,
}

impl Mass {
    pub fn new(amount: f64, unit: MassUnit) -> Result<Self, WorkoutLogError> {
        if !amount.is_finite() || amount <= 0.0 {
            return Err(WorkoutLogError::InvalidMass);
        }
        Ok(Self { amount, unit })
    }

    pub const fn amount(self) -> f64 {
        self.amount
    }

    pub const fn unit(self) -> MassUnit {
        self.unit
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WorkoutSet {
    repetitions: u16,
    load: Option<Mass>,
    rest_after: Option<Duration>,
}

impl WorkoutSet {
    pub fn new(
        repetitions: u16,
        load: Option<Mass>,
        rest_after: Option<Duration>,
    ) -> Result<Self, WorkoutLogError> {
        if repetitions == 0 {
            return Err(WorkoutLogError::ZeroRepetitions);
        }
        if rest_after.is_some_and(|duration| duration.is_zero()) {
            return Err(WorkoutLogError::ZeroRestPeriod);
        }
        Ok(Self {
            repetitions,
            load,
            rest_after,
        })
    }

    pub const fn repetitions(&self) -> u16 {
        self.repetitions
    }

    pub const fn load(&self) -> Option<Mass> {
        self.load
    }

    pub const fn rest_after(&self) -> Option<Duration> {
        self.rest_after
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ExerciseLog {
    name: String,
    sets: Vec<WorkoutSet>,
}

impl ExerciseLog {
    pub fn new(name: impl Into<String>, sets: Vec<WorkoutSet>) -> Result<Self, WorkoutLogError> {
        let name = name.into().trim().to_owned();
        if name.is_empty() {
            return Err(WorkoutLogError::EmptyExerciseName);
        }
        if sets.is_empty() {
            return Err(WorkoutLogError::ExerciseHasNoSets);
        }
        Ok(Self { name, sets })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn sets(&self) -> &[WorkoutSet] {
        &self.sets
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum TrainingMetric {
    BodyMass {
        measured_at: DateTime<Utc>,
        mass: Mass,
    },
    HeartRateBpm {
        measured_at: DateTime<Utc>,
        beats_per_minute: u16,
    },
}

impl TrainingMetric {
    pub fn body_mass(measured_at: DateTime<Utc>, mass: Mass) -> Self {
        Self::BodyMass { measured_at, mass }
    }

    pub fn heart_rate(
        measured_at: DateTime<Utc>,
        beats_per_minute: u16,
    ) -> Result<Self, WorkoutLogError> {
        if !(1..=300).contains(&beats_per_minute) {
            return Err(WorkoutLogError::InvalidHeartRate);
        }
        Ok(Self::HeartRateBpm {
            measured_at,
            beats_per_minute,
        })
    }
}

/// A record of a completed training session, independent of the shared calendar.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WorkoutLog {
    id: WorkoutLogId,
    performed_at: DateTime<Utc>,
    exercises: Vec<ExerciseLog>,
    metrics: Vec<TrainingMetric>,
    notes: Option<String>,
}

impl WorkoutLog {
    pub fn new(
        performed_at: DateTime<Utc>,
        exercises: Vec<ExerciseLog>,
        metrics: Vec<TrainingMetric>,
        notes: Option<String>,
    ) -> Result<Self, WorkoutLogError> {
        if exercises.is_empty() {
            return Err(WorkoutLogError::WorkoutHasNoExercises);
        }
        let workout = Self {
            id: WorkoutLogId::new(),
            performed_at,
            exercises,
            metrics,
            notes: normalize_notes(notes),
        };
        workout.validate()?;
        Ok(workout)
    }

    pub const fn id(&self) -> WorkoutLogId {
        self.id
    }

    pub const fn performed_at(&self) -> DateTime<Utc> {
        self.performed_at
    }

    pub fn exercises(&self) -> &[ExerciseLog] {
        &self.exercises
    }

    pub fn metrics(&self) -> &[TrainingMetric] {
        &self.metrics
    }

    pub fn notes(&self) -> Option<&str> {
        self.notes.as_deref()
    }

    pub(crate) fn validate(&self) -> Result<(), WorkoutLogError> {
        if self.exercises.is_empty() {
            return Err(WorkoutLogError::WorkoutHasNoExercises);
        }
        if self.exercises.iter().any(|exercise| {
            exercise.name.trim().is_empty()
                || exercise.sets.is_empty()
                || exercise.sets.iter().any(|set| {
                    set.repetitions == 0
                        || set
                            .load
                            .is_some_and(|mass| !mass.amount.is_finite() || mass.amount <= 0.0)
                        || set.rest_after.is_some_and(|duration| duration.is_zero())
                })
        }) {
            return Err(WorkoutLogError::InvalidStoredWorkout);
        }
        if self.metrics.iter().any(|metric| match metric {
            TrainingMetric::BodyMass { mass, .. } => !mass.amount.is_finite() || mass.amount <= 0.0,
            TrainingMetric::HeartRateBpm {
                beats_per_minute, ..
            } => !(1..=300).contains(beats_per_minute),
        }) {
            return Err(WorkoutLogError::InvalidStoredWorkout);
        }
        Ok(())
    }
}

fn normalize_notes(notes: Option<String>) -> Option<String> {
    notes.and_then(|notes| {
        let notes = notes.trim().to_owned();
        (!notes.is_empty()).then_some(notes)
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkoutLogError {
    InvalidMass,
    ZeroRepetitions,
    ZeroRestPeriod,
    EmptyExerciseName,
    ExerciseHasNoSets,
    WorkoutHasNoExercises,
    InvalidHeartRate,
    InvalidStoredWorkout,
}

impl fmt::Display for WorkoutLogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMass => f.write_str("mass must be positive and finite"),
            Self::ZeroRepetitions => f.write_str("a set must contain at least one repetition"),
            Self::ZeroRestPeriod => f.write_str("a rest period must be positive when specified"),
            Self::EmptyExerciseName => f.write_str("exercise name cannot be empty"),
            Self::ExerciseHasNoSets => f.write_str("an exercise must contain at least one set"),
            Self::WorkoutHasNoExercises => {
                f.write_str("a workout log must contain at least one exercise")
            }
            Self::InvalidHeartRate => f.write_str("heart rate must be between 1 and 300 bpm"),
            Self::InvalidStoredWorkout => {
                f.write_str("stored workout data violates its validation rules")
            }
        }
    }
}

impl std::error::Error for WorkoutLogError {}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn workout_records_validate_exercises_sets_and_metrics() {
        let load = Mass::new(135.0, MassUnit::Pounds).unwrap();
        let set = WorkoutSet::new(8, Some(load), Some(Duration::from_secs(90))).unwrap();
        let exercise = ExerciseLog::new("  Bench press  ", vec![set]).unwrap();
        assert_eq!(exercise.name(), "Bench press");
        assert_eq!(exercise.sets()[0].repetitions(), 8);
        assert_eq!(exercise.sets()[0].load().unwrap().unit(), MassUnit::Pounds);

        assert_eq!(
            WorkoutSet::new(0, None, None).unwrap_err(),
            WorkoutLogError::ZeroRepetitions
        );
        assert_eq!(
            Mass::new(f64::NAN, MassUnit::Kilograms).unwrap_err(),
            WorkoutLogError::InvalidMass
        );
        assert_eq!(
            TrainingMetric::heart_rate(Utc::now(), 0).unwrap_err(),
            WorkoutLogError::InvalidHeartRate
        );
    }

    #[test]
    fn completed_workout_log_requires_an_exercise_and_normalizes_notes() {
        let now = Utc.with_ymd_and_hms(2026, 11, 15, 15, 0, 0).unwrap();
        assert_eq!(
            WorkoutLog::new(now, Vec::new(), Vec::new(), None).unwrap_err(),
            WorkoutLogError::WorkoutHasNoExercises
        );
        let exercise =
            ExerciseLog::new("Row", vec![WorkoutSet::new(10, None, None).unwrap()]).unwrap();
        let log = WorkoutLog::new(
            now,
            vec![exercise],
            Vec::new(),
            Some("  Felt good  ".into()),
        )
        .unwrap();
        assert_eq!(log.notes(), Some("Felt good"));
        assert_eq!(log.performed_at(), now);
    }
}
