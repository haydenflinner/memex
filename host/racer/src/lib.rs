//! Optimal-lap test bench. A [`track::Track`] is an ASCII grid, a
//! [`sim::Physics`] steps a car on it, and [`search`] finds the input tape
//! that crosses the finish line in the fewest ticks.

pub mod course;
pub mod env;
#[cfg(feature = "native")]
pub mod fuzz;
pub mod jcar;
pub mod july;
#[cfg(feature = "native")]
pub mod plan;
#[cfg(feature = "native")]
pub mod ppo;
pub mod rapier;
pub mod route;
pub mod search;
pub mod sense;
pub mod sim;
pub mod track;
#[cfg(feature = "wasm")]
pub mod wasm;
