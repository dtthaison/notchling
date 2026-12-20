#[path = "check.rs"]
pub mod versions_check;
#[path = "cli.rs"]
pub mod versions_cli;
#[path = "drift.rs"]
pub mod versions_drift;
#[path = "ops.rs"]
pub mod versions_ops;
#[path = "update.rs"]
pub mod versions_update;
#[cfg(test)]
#[path = "check_tests.rs"]
pub(crate) mod versions_check_tests;
#[cfg(test)]
#[path = "drift_tests.rs"]
pub(crate) mod versions_drift_tests;
#[cfg(all(test, unix))]
#[path = "inbox_tests.rs"]
pub(crate) mod versions_inbox_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod versions_ops_tests;
#[cfg(all(test, unix))]
#[path = "soak_tests.rs"]
pub(crate) mod versions_soak_tests;
#[cfg(all(test, unix))]
#[path = "update_tests.rs"]
pub(crate) mod versions_update_tests;
