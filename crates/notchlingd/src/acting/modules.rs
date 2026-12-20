#[path = "events.rs"]
pub(crate) mod acting_events;
#[path = "ops.rs"]
pub mod acting_ops;
#[path = "permission.rs"]
pub(crate) mod acting_permission;
#[cfg(test)]
#[path = "events_tests.rs"]
pub(crate) mod acting_events_tests;
#[cfg(test)]
#[path = "login_tests.rs"]
pub(crate) mod acting_login_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod acting_ops_tests;
#[cfg(test)]
#[path = "permission_tests.rs"]
pub(crate) mod acting_permission_tests;
#[cfg(test)]
#[path = "shell_output_tests.rs"]
pub(crate) mod acting_shell_output_tests;
#[cfg(test)]
#[path = "signed_out_tests.rs"]
pub(crate) mod acting_signed_out_tests;
#[cfg(test)]
#[path = "worker_login_tests.rs"]
pub(crate) mod acting_worker_login_tests;
