pub mod download;
pub mod feed;
pub mod phase;
pub mod sign;
pub mod stop;
pub mod sums;
pub mod swap;
pub mod unpack;

#[cfg(test)]
mod download_tests;
#[cfg(test)]
mod phase_tests;
#[cfg(test)]
mod sign_tests;
#[cfg(test)]
mod swap_tests;
#[cfg(test)]
mod unpack_tests;

pub const SETTING_DOWNLOAD: &str = "downloadUpdatesAutomatically";

pub use download::{download, newest_ready, ready, updates_dir, DittoUnzip, Unzip};
pub use phase::{button_of, failure_of, install_gate, Button, Event, Gate, Phase, Stage};
pub use swap::{apply, plan, Outcome, Step, SwapHost, SwapPlan};
