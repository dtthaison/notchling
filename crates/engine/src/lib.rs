pub mod accounts;
pub mod activity;
pub mod app_update;
pub mod ask;
pub mod awake;
pub mod bots;
pub mod bridge;
pub mod catalog;
pub mod checks;
pub mod chrome;
pub mod claude_mcp;
pub mod code_host;
pub mod consent;
pub mod contract;
pub mod control;
pub mod cost;
pub mod cost_profile;
pub mod delegate;
pub mod delivery;
pub mod forge;
pub mod git;
pub mod github;
pub mod grant_files_sys;
pub mod inbox;
pub mod install;
pub mod lanes;
pub mod limits;
pub mod machines;
pub mod organizations;
pub mod outbox;
pub mod pages;
pub mod providers;
pub mod reload;
pub mod reply;
pub mod search;
pub mod sessions;
pub mod settings;
pub use notchling_core::{
    cluster_db, db_gate, docfile, file_edit, guard, logs, markdown, naming, sql_error, store,
    store_class, text, words,
};
#[cfg(any(test, feature = "testkit"))]
pub use notchling_core::{test_golden, test_tmp};
pub use notchling_term as terminal;
#[cfg(test)]
mod store_class_tests;
pub mod tools;
pub mod transcript;
pub mod vault;
pub mod versions;
pub mod viz;
pub mod whatsnew;

pub fn crate_name() -> &'static str {
    "engine"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_itself() {
        assert_eq!(crate_name(), "engine");
    }
}
