#[path = "bots.rs"]
pub mod hook_bots;
#[path = "fence.rs"]
pub mod hook_fence;
#[cfg(test)]
#[path = "fence_tests.rs"]
pub(crate) mod hook_fence_tests;
#[path = "ops.rs"]
pub mod hook_ops;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod hook_ops_tests;
#[path = "output.rs"]
pub mod hook_output;
#[path = "pages.rs"]
pub mod hook_pages;
#[cfg(test)]
#[path = "pages_tests.rs"]
pub(crate) mod hook_pages_tests;
