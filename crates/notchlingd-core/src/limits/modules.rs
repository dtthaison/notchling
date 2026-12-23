#[cfg(test)]
#[path = "inbox_tests.rs"]
pub(crate) mod limits_inbox_tests;
#[path = "ops.rs"]
pub mod limits_ops;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_tests.rs"]
pub mod limits_ops_tests;
#[path = "sources.rs"]
pub mod limits_sources;
#[path = "usage.rs"]
pub mod limits_usage;
