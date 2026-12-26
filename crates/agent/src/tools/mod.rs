pub mod ask;
pub mod bash;
pub mod echo;
pub mod edit;
pub mod edit_match;
pub mod glob;
pub mod grep;
pub mod ledger;
pub mod paths;
pub mod read;
pub mod skill;
pub mod spill;
pub mod todo;
pub mod walk;
mod webfetch;
pub mod write;

#[cfg(test)]
mod bash_tests;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod grant_tests;
#[cfg(test)]
mod paths_tests;
#[cfg(test)]
mod read_write_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod spill_tests;

use crate::permission::{Mode, Prompter};
use crate::provider::ToolSpec;
use crate::sandbox_paths::FilePolicy;
use crate::sandbox_permissions::FileAccess;
use crate::transcript::ReadReceipt;
use ledger::Ledger;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

pub const ONCE: &str = "once:";

type Separator = fn(char) -> bool;

fn clean_path(path: &str, separator: Separator) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for part in path.split(separator) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| p != "..") {
                    parts.pop();
                } else if !path.starts_with(separator) {
                    parts.push("..".to_string());
                }
            }
            other => parts.push(other.to_string()),
        }
    }
    parts
}

pub fn edit_grant(tool: &str, path: &str) -> String {
    grant_below(tool, path, std::path::is_separator)
}

fn grant_below(tool: &str, path: &str, separator: Separator) -> String {
    let parts = clean_path(path, separator);
    if parts.iter().any(|p| p.starts_with('.') && p != "..") {
        return format!("{ONCE}{tool}:{path}");
    }
    let lead = if path.starts_with(separator) { "/" } else { "" };
    let dir = match parts.split_last() {
        Some((_, rest)) if !rest.is_empty() => format!("{lead}{}", rest.join("/")),
        _ if !lead.is_empty() => lead.to_string(),
        _ => ".".to_string(),
    };
    format!("{tool}:{dir}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Read,
    Free,
    Edit,
    Shell,
    Question,
    WebFetch,
    Mcp,
    McpRead,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub content: String,
    pub status: String,
}

pub struct ToolContext {
    pub cwd: PathBuf,
    pub cancel: Arc<AtomicBool>,
    pub files: Arc<Ledger>,
    pub todos: Arc<Mutex<Vec<Todo>>>,
    pub prompter: Option<Arc<dyn Prompter>>,
    pub roots: Vec<PathBuf>,
    pub session: String,
    pub(crate) file_policy: Arc<FilePolicy>,
    pub(crate) spill_root: Option<PathBuf>,
    pub(crate) skill_roots: Vec<PathBuf>,
    pub(crate) file_access: Option<FileAccess>,
    pub(crate) mode: Mode,
    pub(crate) shell_profile: Option<Arc<str>>,
    pub(crate) network_profile: Option<Arc<str>>,
    pub(crate) hidden: Arc<crate::sandbox_rules::Hidden>,
    pub(crate) offline: bool,
    pub images: bool,
}

impl ToolContext {
    pub fn new(cwd: PathBuf, cancel: Arc<AtomicBool>) -> ToolContext {
        let cwd = cwd.canonicalize().unwrap_or(cwd);
        ToolContext {
            roots: vec![cwd.clone()],
            cwd,
            cancel,
            files: Arc::new(Ledger::default()),
            todos: Arc::new(Mutex::new(Vec::new())),
            prompter: None,
            session: String::new(),
            file_policy: Arc::default(),
            spill_root: None,
            skill_roots: Vec::new(),
            file_access: None,
            mode: Mode::Ask,
            shell_profile: None,
            network_profile: None,
            hidden: Arc::default(),
            offline: false,
            images: false,
        }
    }

    pub fn resolve(&self, path: &str) -> Result<PathBuf, String> {
        if let Some(access) = self.file_access.as_ref().filter(|a| a.exempt) {
            let now = self
                .cwd
                .join(path)
                .canonicalize()
                .map_err(|e| e.to_string())?;
            return if access.path == now {
                Ok(now)
            } else {
                Err("The path changed after the permission check. Try again.".into())
            };
        }
        let resolved = self.file_policy.matches(&self.cwd, path)?;
        if let Some(access) = &self.file_access {
            return if access.path == resolved {
                Ok(resolved)
            } else {
                Err("The path changed after the permission check. Try again.".into())
            };
        }
        paths::confine(&self.cwd, &self.roots, path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
    pub(crate) read: Option<ReadReceipt>,
    pub picture: Option<crate::pictures::Picture>,
}

impl ToolOutput {
    pub fn ok(content: &str) -> ToolOutput {
        ToolOutput {
            content: content.to_string(),
            is_error: false,
            read: None,
            picture: None,
        }
    }

    pub fn error(content: &str) -> ToolOutput {
        ToolOutput {
            content: content.to_string(),
            is_error: true,
            read: None,
            picture: None,
        }
    }
}

pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;

    fn read_only(&self) -> bool {
        false
    }

    fn class(&self) -> Class {
        if self.read_only() {
            Class::Read
        } else {
            Class::Edit
        }
    }

    fn detail(&self, _input: &Value) -> String {
        String::new()
    }

    fn grant(&self, _input: &Value) -> String {
        self.spec().name
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput;

    fn run_with_approval(
        &self,
        input: &Value,
        ctx: &ToolContext,
        _approval: crate::permission::Approval,
        _approve: &mut dyn FnMut(&Value) -> Result<crate::permission::Approval, String>,
    ) -> ToolOutput {
        self.run(input, ctx)
    }
}

pub trait ToolSource: Send + Sync {
    fn specs(&self) -> Vec<ToolSpec>;

    fn get(&self, name: &str) -> Option<Arc<dyn Tool>>;
}

pub enum ToolRef<'a> {
    Own(&'a dyn Tool),
    Shared(Arc<dyn Tool>),
}

impl<'a> std::ops::Deref for ToolRef<'a> {
    type Target = dyn Tool + 'a;

    fn deref(&self) -> &Self::Target {
        match self {
            ToolRef::Own(tool) => *tool,
            ToolRef::Shared(tool) => tool.as_ref(),
        }
    }
}

#[derive(Default)]
pub struct Registry {
    tools: Vec<Box<dyn Tool>>,
    source: Option<(Arc<dyn ToolSource>, bool)>,
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    pub fn standard() -> Registry {
        Registry::standard_with(Vec::new())
    }

    pub fn standard_with(skills: Vec<crate::skills::Skill>) -> Registry {
        Registry::new()
            .with(Box::new(read::Read))
            .with(Box::new(write::Write))
            .with(Box::new(edit::Edit))
            .with(Box::new(glob::Glob))
            .with(Box::new(grep::Grep))
            .with(Box::new(bash::Bash::new()))
            .with(Box::new(webfetch::WebFetch::default()))
            .with(Box::new(todo::TodoWrite))
            .with(Box::new(ask::Ask))
            .with(Box::new(skill::SkillTool::new(skills)))
    }

    pub fn with(mut self, tool: Box<dyn Tool>) -> Registry {
        self.tools.push(tool);
        self
    }

    pub fn with_source(mut self, source: Arc<dyn ToolSource>, in_small: bool) -> Registry {
        self.source = Some((source, in_small));
        self
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty() && self.source.is_none()
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        let mut specs: Vec<ToolSpec> = self.tools.iter().map(|t| t.spec()).collect();
        specs.extend(self.source_specs());
        specs
    }

    pub(crate) fn source_specs(&self) -> Vec<ToolSpec> {
        self.source
            .as_ref()
            .map(|(source, _)| source.specs())
            .unwrap_or_default()
    }

    pub(crate) fn source_in_small(&self) -> bool {
        self.source.as_ref().is_some_and(|(_, small)| *small)
    }

    pub fn get(&self, name: &str) -> Option<ToolRef<'_>> {
        if let Some(tool) = self
            .tools
            .iter()
            .find(|t| t.spec().name.eq_ignore_ascii_case(name))
        {
            return Some(ToolRef::Own(tool.as_ref()));
        }
        self.source
            .as_ref()
            .and_then(|(source, _)| source.get(name))
            .map(ToolRef::Shared)
    }
}

pub fn text_of<'a>(input: &'a Value, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

pub fn number_of(input: &Value, key: &str) -> Option<u64> {
    input.get(key).and_then(Value::as_u64)
}

pub fn flag_of(input: &Value, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(false)
}
