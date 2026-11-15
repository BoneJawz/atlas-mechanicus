pub mod atlas_core;
pub mod specialists;
pub mod terminal;

// Keep the original crate-level paths available while callers transition to
// the explicit Atlas Core boundary.
pub use atlas_core::{domain, optimizer, storage};
