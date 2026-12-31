use super::codex_run;
use super::deps::Deps;
use super::network_again;
use super::options::{Options, Tool};
use super::outcome::Outcome;
use super::target::{Availability, DelegateTarget, Job, Reply, ToolTarget};
use crate::catalog::Tool as CatalogTool;
use crate::tools::codex::events;
use crate::tools::codex::plan::TurnSpec;
use std::io::Write;

pub struct CodexCli;

pub(super) fn lost(outcome: &Outcome) -> bool {
    !outcome.timed_out && outcome.error.as_deref().is_some_and(events::lost_network)
}

impl DelegateTarget for CodexCli {
    fn name(&self) -> &'static str {
        Tool::Codex.raw()
    }

    fn title(&self) -> &'static str {
        Tool::Codex.title()
    }

    fn catalog_tool(&self) -> CatalogTool {
        CatalogTool::Codex
    }

    fn availability(&self, deps: &Deps) -> Availability {
        if deps.codex_binary.is_none() {
            return Availability::NotInstalled(codex_run::NO_BINARY.into());
        }
        if deps.tools_off {
            return Availability::Unusable(codex_run::HAS_SHELL.into());
        }
        Availability::Ready
    }

    fn makes_model(&self, model: &str) -> bool {
        model.starts_with("gpt-")
    }

    fn makes_images(&self) -> bool {
        true
    }

    fn launch(&self, job: &Job, deps: &Deps) -> Option<TurnSpec> {
        let codex = deps.codex_binary.as_deref()?;
        let options = job.options(self.tool());
        Some(codex_run::spec(&options, deps, codex, &deps.codex_home))
    }

    fn parse(&self, output: &str, job: &Job, deps: &Deps) -> Reply {
        codex_run::reply_of(output, deps, &job.options(self.tool()))
    }
}

impl ToolTarget for CodexCli {
    fn tool(&self) -> Tool {
        Tool::Codex
    }

    fn uses_seats(&self) -> bool {
        true
    }

    fn run(&self, options: &Options, deps: &Deps, err: &mut dyn Write) -> Outcome {
        let once = |options: &Options, _: &mut dyn Write| codex_run::run(options, deps);
        network_again::go_on(options, deps, lost, &once, err)
    }
}
