use notchling_engine::contract::{SessionAction, Tool};
use notchling_engine::sessions::history::Item;
use notchling_engine::sessions::names::{self, NameStore};
use notchling_engine::sessions::Agent;
use std::path::{Path, PathBuf};

pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("session-names.json")
}

pub fn native_command(tool: Tool, name: &str) -> Option<String> {
    let command = SessionAction::Rename.slash_command(tool)?;
    let name = names::clean(name).ok()??;
    Some(format!("{command} {name}"))
}

pub fn overlay(data_dir: &Path, agents: &mut [Agent]) {
    let names = NameStore::new(file(data_dir)).load();
    names::apply(&names, agents);
}

pub fn titles(data_dir: &Path, items: &mut [Item]) {
    names::retitle(&NameStore::new(file(data_dir)).load(), items);
}

#[cfg(test)]
#[path = "rename_tests.rs"]
mod tests;
