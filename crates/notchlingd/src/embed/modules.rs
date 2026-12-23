#[path = "asks.rs"]
pub mod embed_asks;
#[cfg(test)]
#[path = "fetch_tests.rs"]
pub(crate) mod embed_fetch_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod embed_ops_tests;
#[cfg(test)]
#[path = "scope_tests.rs"]
pub(crate) mod embed_scope_tests;
