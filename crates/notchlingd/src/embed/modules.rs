#[path = "asks.rs"]
pub mod embed_asks;
#[path = "fetch.rs"]
pub mod embed_fetch;
#[path = "jobs.rs"]
pub(crate) mod embed_jobs;
#[path = "ops.rs"]
pub mod embed_ops;
#[path = "paths.rs"]
pub mod embed_paths;
#[path = "scope.rs"]
pub(crate) mod embed_scope;
#[cfg(test)]
#[path = "fetch_tests.rs"]
pub(crate) mod embed_fetch_tests;
#[cfg(test)]
#[path = "jobs_tests.rs"]
pub(crate) mod embed_jobs_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod embed_ops_tests;
#[cfg(test)]
#[path = "scope_tests.rs"]
pub(crate) mod embed_scope_tests;
