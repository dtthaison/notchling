use super::agent::Agent;
use super::history::Item;
use notchling_platform::files::{ensure_private_dir, write_private_no_follow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const MAX_CHARS: usize = 200;
pub const MAX_NAMES: usize = 2000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Names {
    #[serde(default)]
    pub names: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    NoId,
    TooLong,
    NotSaved,
}

pub fn clean(name: &str) -> Result<Option<String>, NameError> {
    let one_line: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() > MAX_CHARS {
        return Err(NameError::TooLong);
    }
    Ok((!trimmed.is_empty()).then_some(trimmed))
}

pub fn title<'a>(own: Option<&'a str>, tool: Option<&'a str>, fallback: &'a str) -> &'a str {
    own.filter(|s| !s.trim().is_empty())
        .or(tool.filter(|s| !s.trim().is_empty()))
        .unwrap_or(fallback)
}

impl Names {
    pub fn get(&self, id: &str) -> Option<&str> {
        self.names.get(id).map(String::as_str)
    }

    pub fn lookup<'a>(&'a self, id: &str, earlier: &[String]) -> Option<&'a str> {
        self.get(id)
            .or_else(|| earlier.iter().find_map(|old| self.get(old)))
    }

    pub fn set(&mut self, id: &str, name: &str) -> Result<Option<String>, NameError> {
        if id.trim().is_empty() {
            return Err(NameError::NoId);
        }
        match clean(name)? {
            Some(name) => {
                self.names.insert(id.to_string(), name.clone());
                while self.names.len() > MAX_NAMES {
                    let Some(first) = self.names.keys().find(|k| k.as_str() != id).cloned() else {
                        break;
                    };
                    self.names.remove(&first);
                }
                Ok(Some(name))
            }
            None => {
                self.names.remove(id);
                Ok(None)
            }
        }
    }

    pub fn carry(&mut self, moved: &[(String, String)]) -> bool {
        let mut changed = false;
        for (from, to) in moved {
            if from == to || self.names.contains_key(to) {
                continue;
            }
            if let Some(name) = self.names.get(from).cloned() {
                self.names.insert(to.clone(), name);
                changed = true;
            }
        }
        changed
    }
}

pub fn earlier_ids(agent: &Agent) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for id in [agent.session_id(), agent.resume_session_id.clone()]
        .into_iter()
        .flatten()
    {
        if id != agent.id && !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

pub fn apply(names: &Names, agents: &mut [Agent]) {
    if names.names.is_empty() {
        return;
    }
    for agent in agents.iter_mut() {
        if let Some(name) = names.lookup(&agent.id, &earlier_ids(agent)) {
            agent.name = name.to_string();
        }
    }
}

pub fn retitle(names: &Names, items: &mut [Item]) {
    for item in items {
        if let Some(name) = names.get(&item.id) {
            item.title = name.to_string();
        }
    }
}

pub struct NameStore {
    file: PathBuf,
}

impl NameStore {
    pub fn new(file: PathBuf) -> NameStore {
        NameStore { file }
    }

    pub fn load(&self) -> Names {
        std::fs::read(&self.file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, names: &Names) -> bool {
        let Ok(bytes) = serde_json::to_vec(names) else {
            return false;
        };
        if let Some(dir) = self.file.parent() {
            if ensure_private_dir(dir).is_err() {
                return false;
            }
        }
        write_private_no_follow(&self.file, &bytes).is_ok()
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<Option<String>, NameError> {
        let mut names = self.load();
        let saved = names.set(id, name)?;
        if !self.save(&names) {
            return Err(NameError::NotSaved);
        }
        Ok(saved)
    }
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
