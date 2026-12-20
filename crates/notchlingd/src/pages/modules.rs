#[path = "cli.rs"]
pub mod pages_cli;
#[path = "ops.rs"]
pub mod pages_ops;
#[cfg(test)]
#[path = "ops_corpora_tests.rs"]
pub(crate) mod pages_ops_corpora_tests;
#[cfg(test)]
#[path = "ops_facets_tests.rs"]
pub(crate) mod pages_ops_facets_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod pages_ops_tests;
