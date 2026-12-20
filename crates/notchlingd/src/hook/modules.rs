#[path = "bots.rs"]
pub mod hook_bots;
#[path = "fence.rs"]
pub mod hook_fence;
#[path = "gate.rs"]
pub mod hook_gate;
#[path = "guard.rs"]
pub mod hook_guard;
#[path = "ops.rs"]
pub mod hook_ops;
#[path = "output.rs"]
pub mod hook_output;
#[path = "pages.rs"]
pub mod hook_pages;
#[cfg(test)]
#[path = "fence_tests.rs"]
pub(crate) mod hook_fence_tests;
#[cfg(test)]
#[path = "guard_tests.rs"]
pub(crate) mod hook_guard_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod hook_ops_tests;
#[cfg(test)]
#[path = "pages_tests.rs"]
pub(crate) mod hook_pages_tests;
#[cfg(test)]
#[path = "tests.rs"]
pub(crate) mod hook_tests;
