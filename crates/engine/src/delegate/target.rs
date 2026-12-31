use super::agent_target::AgentCli;
use super::agy_target::AgyCli;
use super::claude_target::ClaudeCli;
use super::codex_target::CodexCli;
use super::deps::Deps;
use super::options::{Options, Tool};
use super::outcome::Outcome;
use crate::catalog::{Catalog, LiveModel, ModelInfo, Tool as CatalogTool};
use crate::tools::codex::plan::TurnSpec;
use std::io::Write;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Ready,
    NotInstalled(String),
    NoEndpoint(String),
    Unusable(String),
}

impl Availability {
    pub fn is_ready(&self) -> bool {
        matches!(self, Availability::Ready)
    }

    pub fn why(&self) -> Option<&str> {
        match self {
            Availability::Ready => None,
            Availability::NotInstalled(why)
            | Availability::NoEndpoint(why)
            | Availability::Unusable(why) => Some(why),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub prompt: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub folder: String,
    pub write: bool,
    pub session: Option<String>,
    pub timeout: Duration,
    pub commands: Vec<String>,
}

impl Job {
    pub fn of(options: &Options) -> Job {
        Job {
            prompt: options.prompt.clone(),
            model: options.model.clone(),
            effort: options.effort.clone(),
            folder: options.folder.clone(),
            write: options.write,
            session: options.session.clone(),
            timeout: options.timeout,
            commands: options.commands.clone(),
        }
    }

    pub fn options(&self, tool: Tool) -> Options {
        Options {
            tool,
            prompt: self.prompt.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            folder: self.folder.clone(),
            out: None,
            write: self.write,
            map: false,
            session: self.session.clone(),
            timeout: self.timeout,
            commands: self.commands.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub session: Option<String>,
    pub text: String,
    pub tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub error: Option<String>,
    pub denied: Vec<String>,
}

pub trait DelegateTarget: Sync {
    fn name(&self) -> &'static str;

    fn title(&self) -> &'static str;

    fn catalog_tool(&self) -> CatalogTool;

    fn availability(&self, deps: &Deps) -> Availability;

    fn launch(&self, job: &Job, deps: &Deps) -> Option<TurnSpec>;

    fn keeps_tools_off(&self) -> bool {
        false
    }

    fn stops_at_a_tool_call(&self) -> bool {
        false
    }

    fn claims_account(&self) -> bool {
        false
    }

    fn takes_account(&self) -> bool {
        self.claims_account()
    }

    fn model_prefix(&self) -> Option<&'static str> {
        None
    }

    fn makes_model(&self, _model: &str) -> bool {
        false
    }

    fn makes_images(&self) -> bool {
        false
    }

    fn parse(&self, output: &str, job: &Job, deps: &Deps) -> Reply;

    fn models(&self, catalog: &Catalog, live: &[LiveModel]) -> Vec<ModelInfo> {
        catalog.models(self.catalog_tool(), live)
    }
}

pub trait ToolTarget: DelegateTarget {
    fn tool(&self) -> Tool;

    fn uses_seats(&self) -> bool;

    fn allows_stale_limits(&self) -> bool {
        false
    }

    fn images_spend(&self) -> &'static str {
        ""
    }

    fn run(&self, options: &Options, deps: &Deps, err: &mut dyn Write) -> Outcome;
}

pub const TOOLS: [&dyn ToolTarget; 3] = [&CodexCli, &AgyCli, &ClaudeCli];

pub fn of(tool: Tool) -> &'static dyn ToolTarget {
    TOOLS
        .iter()
        .copied()
        .find(|target| target.tool() == tool)
        .unwrap_or(TOOLS[0])
}

pub fn spends(tool: Tool, model: &str) -> &str {
    match model.is_empty() {
        true => of(tool).images_spend(),
        false => model,
    }
}

pub fn of_catalog(tool: CatalogTool) -> Option<Tool> {
    TOOLS
        .iter()
        .find(|target| target.catalog_tool() == tool)
        .map(|target| target.tool())
}

pub fn is_agent(name: &str) -> bool {
    name.eq_ignore_ascii_case(AgentCli::NAME)
}

pub fn keeps_tools_off(name: &str) -> bool {
    match Tool::from_name(name) {
        Some(tool) => of(tool).keeps_tools_off(),
        None => {
            let endpoint = String::new();
            is_agent(name) && AgentCli { endpoint }.keeps_tools_off()
        }
    }
}

pub fn may_answer_outside_text(name: &str) -> bool {
    keeps_tools_off(name)
        || Tool::from_name(name).is_some_and(|tool| of(tool).stops_at_a_tool_call())
}

pub fn claims_account(name: &str) -> bool {
    Tool::from_name(name).is_some_and(|tool| of(tool).claims_account())
}

pub fn maker_of(model: &str) -> Option<&'static str> {
    TOOLS
        .iter()
        .find(|target| target.makes_model(model))
        .map(|target| target.name())
}

pub fn bare_model(model: &str) -> &str {
    TOOLS
        .iter()
        .find_map(|target| model.strip_prefix(target.model_prefix()?))
        .unwrap_or(model)
}

#[cfg(test)]
#[path = "target_tests.rs"]
mod tests;
