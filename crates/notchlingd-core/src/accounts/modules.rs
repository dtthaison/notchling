#[path = "claude.rs"]
pub mod accounts_claude;
#[path = "late.rs"]
pub mod accounts_late;
#[cfg(test)]
#[path = "late_tests.rs"]
pub(crate) mod accounts_late_tests;
#[path = "login_run.rs"]
pub mod accounts_login;
#[path = "login_desk.rs"]
pub mod accounts_login_desk;
#[path = "login_left.rs"]
pub mod accounts_login_left;
#[cfg(test)]
#[path = "login_run_tests.rs"]
pub(crate) mod accounts_login_tests;
#[path = "ops.rs"]
pub mod accounts_ops;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_tests.rs"]
pub mod accounts_ops_tests;
#[path = "signin.rs"]
pub mod accounts_signin;
