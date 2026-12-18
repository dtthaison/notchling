use notchling_engine::sessions::names::{self, NameStore};
use notchling_engine::sessions::Agent;
use std::path::{Path, PathBuf};

pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("session-names.json")
}

pub fn native_command(name: &str) -> Option<String> {
    let name = names::clean(name).ok()??;
    Some(format!("/rename {name}"))
}

pub fn overlay(data_dir: &Path, agents: &mut [Agent]) {
    let names = NameStore::new(file(data_dir)).load();
    names::apply(&names, agents);
}

#[cfg(test)]
#[path = "rename_tests.rs"]
mod tests;
