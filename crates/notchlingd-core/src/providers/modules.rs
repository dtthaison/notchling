#[cfg(test)]
#[path = "add_halt_tests.rs"]
pub(crate) mod providers_add_halt_tests;
#[cfg(test)]
#[path = "add_rig_tests.rs"]
pub(crate) mod providers_add_rig_tests;
#[cfg(test)]
#[path = "add_tests.rs"]
pub(crate) mod providers_add_tests;
#[cfg(test)]
#[path = "contract_tests.rs"]
pub(crate) mod providers_contract_tests;
#[path = "daemon.rs"]
pub mod providers_daemon;
#[cfg(test)]
#[path = "daemon_sweep_tests.rs"]
pub(crate) mod providers_daemon_sweep_tests;
#[path = "gate.rs"]
pub mod providers_gate;
#[cfg(test)]
#[path = "limits_note_tests.rs"]
pub(crate) mod providers_limits_note_tests;
#[path = "ops.rs"]
pub mod providers_ops;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_tests.rs"]
pub mod providers_ops_tests;
#[cfg(test)]
#[path = "ops_wire_tests.rs"]
pub(crate) mod providers_ops_wire_tests;
#[path = "record.rs"]
pub mod providers_record;
#[cfg(test)]
#[path = "record_tests.rs"]
pub(crate) mod providers_record_tests;
#[cfg(test)]
#[path = "refresh_tests.rs"]
pub(crate) mod providers_refresh_tests;
#[cfg(test)]
#[path = "remove_tests.rs"]
pub(crate) mod providers_remove_tests;
#[cfg(test)]
#[path = "sync_tests.rs"]
pub(crate) mod providers_sync_tests;
