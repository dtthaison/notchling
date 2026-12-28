#[path = "anchor.rs"]
pub mod outbox_anchor;
#[cfg(test)]
#[path = "cantwake_tests.rs"]
pub(crate) mod outbox_cantwake_tests;
#[path = "courier.rs"]
pub mod outbox_courier;
#[path = "login.rs"]
pub mod outbox_login;
#[cfg(test)]
#[path = "login_tests.rs"]
pub(crate) mod outbox_login_tests;
#[path = "ops.rs"]
pub mod outbox_ops;
#[cfg(test)]
#[path = "orders_tests.rs"]
pub(crate) mod outbox_orders_tests;
#[path = "over.rs"]
pub mod outbox_over;
#[path = "postman.rs"]
pub mod outbox_postman;
#[path = "respawn.rs"]
pub(crate) mod outbox_respawn;
#[cfg(test)]
#[path = "restart_tests.rs"]
pub(crate) mod outbox_restart_tests;
#[path = "rows.rs"]
pub mod outbox_rows;
#[path = "runners.rs"]
pub mod outbox_runners;
#[path = "running.rs"]
pub mod outbox_running;
#[path = "settle.rs"]
pub mod outbox_settle;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "testkit.rs"]
pub mod outbox_testkit;
#[path = "verify.rs"]
pub mod outbox_verify;
