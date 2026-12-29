use crate::store;
use notchling_engine::bridge::net::files::{lock_path, write_private, FileLock};
use notchling_engine::tools::notchling_agent::trust as shared;
use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub use notchling_engine::contract::caller::NOTCHLING_AGENT as SESSION_ENV;
pub use shared::{canonical, FILE};

#[derive(Serialize)]
struct Doc {
    folders: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trusted {
    pub folder: String,
    pub already: bool,
}

impl Trusted {
    pub fn to_json(&self) -> Value {
        json!({"folder": self.folder, "trusted": true, "already": self.already})
    }
}

pub fn file(home: &Path) -> PathBuf {
    home.join(FILE)
}

fn stored(home: &Path) -> Result<Option<Vec<String>>, String> {
    shared::read(home)
}

fn from_sessions(home: &Path) -> Vec<String> {
    let mut folders: Vec<String> = store::list(home, None)
        .iter()
        .filter(|info| !info.meta.cwd.is_empty())
        .map(|info| canonical(Path::new(&info.meta.cwd)))
        .filter(|folder| Path::new(folder).parent().is_some())
        .collect();
    folders.sort();
    folders.dedup();
    folders
}

pub fn list(home: &Path) -> Result<Vec<String>, String> {
    Ok(stored(home)?.unwrap_or_else(|| from_sessions(home)))
}

pub fn is_trusted(home: &Path, folder: &Path) -> bool {
    let want = canonical(folder);
    list(home).is_ok_and(|folders| folders.contains(&want))
}

fn change(home: &Path, add: Option<&str>) -> Result<bool, String> {
    let path = file(home);
    let work = || -> Result<bool, Box<dyn std::error::Error>> {
        if let Ok(meta) = fs::symlink_metadata(lock_path(&path)) {
            if !meta.is_file() {
                return Err("The lock file isn't a regular file.".into());
            }
        }
        let _lock = FileLock::acquire(&path)?;
        let existing = stored(home)?;
        let fresh = existing.is_none();
        let mut doc = Doc {
            folders: existing.unwrap_or_else(|| from_sessions(home)),
        };
        let mut added = false;
        if let Some(folder) = add {
            if !doc.folders.iter().any(|f| f == folder) {
                doc.folders.push(folder.to_string());
                added = true;
            }
        }
        if fresh || added {
            write_private(&path, &serde_json::to_vec_pretty(&doc)?)?;
        }
        Ok(added)
    };
    work().map_err(|e| format!("Couldn't save the trusted folders: {e}"))
}

pub fn settle(home: &Path) -> Result<(), String> {
    change(home, None).map(|_| ())
}

pub fn trust(home: &Path, folder: &Path) -> Result<Trusted, String> {
    if !folder.is_dir() {
        return Err(format!("{} is not a folder.", folder.display()));
    }
    let real = canonical(folder);
    if Path::new(&real).parent().is_none() {
        return Err("The root folder can't be trusted.".to_string());
    }
    let added = change(home, Some(&real))?;
    Ok(Trusted {
        folder: real,
        already: !added,
    })
}

pub const NOTE: &str = "This folder isn't trusted, so its instructions, skills, MCP servers and saved rules were not loaded. Trust it with `notchling agent trust <folder>`, or pass --trust for this run.";

pub const QUESTION_TOOL: &str = "Folder trust";

pub fn question_detail(folder: &Path) -> String {
    format!(
        "load project instructions, skills, MCP servers and saved rules from {}",
        folder.display()
    )
}

pub fn has_project_files(cwd: &Path, home: &Path) -> bool {
    let root = cwd
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(cwd);
    let chain = cwd.ancestors().take_while(|d| *d != root).chain([root]);
    let named = chain.into_iter().any(|dir| {
        ["AGENTS.md", "CLAUDE.md"]
            .iter()
            .any(|name| dir.join(name).exists())
    });
    named
        || crate::rules::Rules::has_saved(home, cwd)
        || [
            ".mcp.json",
            ".notchling/skills",
            ".agents/skills",
            ".claude/skills",
        ]
        .iter()
        .any(|name| cwd.join(name).exists())
}
