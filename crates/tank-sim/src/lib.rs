//! The Little World simulation: terrain, bodies, actions and the tick engine.
//!
//! Pure and deterministic: no IO, no async, no wall-clock time.

pub mod actions;
pub mod body;
pub mod calendar;
pub mod config;
pub mod controller;
pub mod events;
pub mod fields;
pub mod observe;
pub mod plenty;
pub mod prof;
pub mod rng;
pub mod surname;
pub mod terrain;
pub mod world;

pub use actions::{Action, Choice, Dir, Item};
pub use body::{BodyId, Genome, Traits};
pub use config::Config;
pub use controller::{Controller, MindState, RandomController};
pub use events::{Event, EventKind, TickEvents};
pub use world::World;

#[cfg(test)]
mod tests;
