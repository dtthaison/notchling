#[path = "gate.rs"]
pub mod hook_gate;
#[path = "guard.rs"]
pub mod hook_guard;
#[cfg(test)]
#[path = "guard_tests.rs"]
pub(crate) mod hook_guard_tests;
#[cfg(test)]
#[path = "tests.rs"]
pub(crate) mod hook_tests;
