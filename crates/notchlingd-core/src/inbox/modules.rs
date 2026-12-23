#[path = "events.rs"]
pub mod inbox_events;
#[cfg(test)]
#[path = "mine_tests.rs"]
pub(crate) mod inbox_mine_tests;
#[path = "mirrors.rs"]
pub mod inbox_mirrors;
#[path = "ops.rs"]
pub mod inbox_ops;
#[cfg(test)]
#[path = "ops_events_tests.rs"]
pub(crate) mod inbox_ops_events_tests;
#[cfg(test)]
#[path = "ops_more_tests.rs"]
pub(crate) mod inbox_ops_more_tests;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_tests.rs"]
pub mod inbox_ops_tests;
