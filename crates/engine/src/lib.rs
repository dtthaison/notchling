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
pub mod cluster_db;
pub mod code_host;
pub mod consent;
pub mod contract;
pub mod control;
pub mod cost;
pub mod cost_profile;
pub mod db_gate;
pub mod delegate;
pub mod delivery;
pub mod docfile;
pub mod file_edit;
pub mod forge;
pub mod git;
pub mod github;
pub mod grant_files_sys;
pub mod guard;
pub mod inbox;
pub mod install;
pub mod lanes;
pub mod limits;
pub mod logs;
pub mod machines;
pub mod markdown;
pub mod naming;
pub mod organizations;
pub mod outbox;
pub mod pages;
pub mod providers;
pub mod reload;
pub mod reply;
pub mod search;
pub mod sessions;
pub mod settings;
pub mod sql_error;
pub mod store;
pub mod store_class;
pub use notchling_term as terminal;
#[cfg(any(test, feature = "testkit"))]
pub mod test_golden;
#[cfg(any(test, feature = "testkit"))]
mod test_tmp;
pub mod text;
#[cfg(test)]
mod text_tests;
pub mod tools;
pub mod transcript;
pub mod vault;
pub mod versions;
pub mod viz;
pub mod whatsnew;
pub mod words;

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
