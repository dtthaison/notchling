#[path = "asks.rs"]
pub mod install_asks;
#[path = "cli.rs"]
pub mod install_cli;
#[cfg(test)]
#[path = "events_tests.rs"]
pub(crate) mod install_events_tests;
#[cfg(test)]
#[path = "guard_tests.rs"]
pub(crate) mod install_guard_tests;
#[path = "ops.rs"]
pub mod install_ops;
#[cfg(test)]
#[path = "ops_cluster_tests.rs"]
pub(crate) mod install_ops_cluster_tests;
#[cfg(test)]
#[path = "ops_fence_tests.rs"]
pub(crate) mod install_ops_fence_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod install_ops_tests;
