#[cfg(test)]
#[path = "events_tests.rs"]
pub(crate) mod install_events_tests;
#[cfg(test)]
#[path = "guard_tests.rs"]
pub(crate) mod install_guard_tests;
#[path = "ops.rs"]
pub mod install_ops;
#[cfg(test)]
#[path = "ops_fence_tests.rs"]
pub(crate) mod install_ops_fence_tests;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_tests.rs"]
pub mod install_ops_tests;
