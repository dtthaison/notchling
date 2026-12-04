pub mod echo;

use crate::provider::ToolSpec;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub struct ToolContext {
    pub cwd: PathBuf,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
}

impl ToolOutput {
    pub fn ok(content: &str) -> ToolOutput {
        ToolOutput {
            content: content.to_string(),
            is_error: false,
        }
    }

    pub fn error(content: &str) -> ToolOutput {
        ToolOutput {
            content: content.to_string(),
            is_error: true,
        }
    }
}

pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;

    fn read_only(&self) -> bool {
        false
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput;
}

#[derive(Default)]
pub struct Registry {
    tools: Vec<Box<dyn Tool>>,
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    pub fn with(mut self, tool: Box<dyn Tool>) -> Registry {
        self.tools.push(tool);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools.iter().map(|t| t.spec()).collect()
    }

    pub fn get(&self, name: &str) -> Option<&dyn Tool> {
        self.tools
            .iter()
            .find(|t| t.spec().name.eq_ignore_ascii_case(name))
            .map(|t| t.as_ref())
    }
}
