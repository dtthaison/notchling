#[path = "asks.rs"]
pub mod embed_asks;
#[path = "fetch.rs"]
pub mod embed_fetch;
#[cfg(test)]
#[path = "fetch_tests.rs"]
pub(crate) mod embed_fetch_tests;
#[path = "jobs.rs"]
pub(crate) mod embed_jobs;
#[cfg(test)]
#[path = "jobs_tests.rs"]
pub(crate) mod embed_jobs_tests;
#[path = "ops.rs"]
pub mod embed_ops;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod embed_ops_tests;
#[path = "paths.rs"]
pub mod embed_paths;
#[path = "scope.rs"]
pub(crate) mod embed_scope;
#[cfg(test)]
#[path = "scope_tests.rs"]
pub(crate) mod embed_scope_tests;
