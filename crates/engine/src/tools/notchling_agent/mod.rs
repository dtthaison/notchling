mod host;
pub mod lease;
pub mod list;
mod live;
pub mod remove;
pub mod runner;
pub mod sink;
#[cfg(unix)]
pub mod socket;
mod state;

pub use live::{Dial, Dialed};
pub use runner::{Compacting, Retract, Runner, Stage};
pub use sink::{Change, Clock, Delivery, Pick, Route, RunError, Sink, Timing, MAX_HOSTS};
pub mod trust;

#[cfg(test)]
mod lease_tests;
#[cfg(test)]
mod list_tests;
#[cfg(test)]
mod remove_tests;
