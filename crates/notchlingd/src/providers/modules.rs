#[cfg(test)]
#[path = "add_halt_tests.rs"]
pub(crate) mod providers_add_halt_tests;
#[cfg(test)]
#[path = "add_rig_tests.rs"]
pub(crate) mod providers_add_rig_tests;
#[cfg(test)]
#[path = "add_tests.rs"]
pub(crate) mod providers_add_tests;
#[path = "cli.rs"]
pub mod providers_cli;
#[cfg(test)]
#[path = "cli_tests.rs"]
pub(crate) mod providers_cli_tests;
#[path = "daemon.rs"]
pub mod providers_daemon;
#[cfg(test)]
#[path = "daemon_sweep_tests.rs"]
pub(crate) mod providers_daemon_sweep_tests;
#[path = "gate.rs"]
pub(crate) mod providers_gate;
#[path = "ops.rs"]
pub mod providers_ops;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod providers_ops_tests;
#[cfg(test)]
#[path = "refresh_tests.rs"]
pub(crate) mod providers_refresh_tests;
#[cfg(test)]
#[path = "sync_tests.rs"]
pub(crate) mod providers_sync_tests;
