//! Personal training records and workout-specific concepts.
//!
//! Atlas Core owns shared calendar events and scheduling. This module owns
//! workout details such as exercises, sets, repetitions, rest, and training
//! measurements. Specialists should receive shared planning context through
//! explicit inputs rather than owning or mutating core records directly.

mod storage;
mod workout;

pub use storage::PersonalTrainerStore;
pub use workout::{
    ExerciseLog, Mass, MassUnit, TrainingMetric, WorkoutLog, WorkoutLogError, WorkoutLogId,
    WorkoutSet,
};
