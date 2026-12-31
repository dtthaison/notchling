use super::claude_bare;
use super::claude_network;
use super::claude_run::{self, Seen};
use super::deps::Deps;
use super::options::{Options, Tool};
use super::outcome::Outcome;
use super::target::{Availability, DelegateTarget, Job, Reply, ToolTarget};
use crate::catalog::Tool as CatalogTool;
use crate::tools::codex::plan::TurnSpec;
use std::io::Write;

pub struct ClaudeCli;

impl DelegateTarget for ClaudeCli {
    fn name(&self) -> &'static str {
        Tool::Claude.raw()
    }

    fn title(&self) -> &'static str {
        Tool::Claude.title()
    }

    fn catalog_tool(&self) -> CatalogTool {
        CatalogTool::Claude
    }

    fn availability(&self, deps: &Deps) -> Availability {
        if deps.claude_binary.is_none() {
            return Availability::NotInstalled(claude_run::NO_BINARY.into());
        }
        if deps.claude_target.is_none() {
            return Availability::Unusable(claude_run::NO_ACCOUNT.into());
        }
        Availability::Ready
    }

    fn launch(&self, job: &Job, deps: &Deps) -> Option<TurnSpec> {
        let claude = deps.claude_binary.clone()?;
        let options = job.options(self.tool());
        if deps.tools_off && claude_bare::asks_for_more(&options) {
            return None;
        }
        Some(claude_run::spec_with(
            &options,
            deps,
            claude,
            std::iter::empty::<String>(),
        ))
    }

    fn keeps_tools_off(&self) -> bool {
        true
    }

    fn claims_account(&self) -> bool {
        true
    }

    fn model_prefix(&self) -> Option<&'static str> {
        Some("claude-")
    }

    fn makes_model(&self, model: &str) -> bool {
        crate::cost_profile::model::family_named(model).is_some()
    }

    fn parse(&self, output: &str, _job: &Job, _deps: &Deps) -> Reply {
        let mut seen = Seen::default();
        for line in output.lines() {
            claude_run::read_event(line, &mut seen);
        }
        Reply {
            session: seen.session,
            text: seen.reply,
            tokens: seen.tokens,
            cost_usd: seen.cost_usd,
            error: seen.failed,
            denied: seen.refused.into_iter().collect(),
        }
    }
}

impl ToolTarget for ClaudeCli {
    fn tool(&self) -> Tool {
        Tool::Claude
    }

    fn uses_seats(&self) -> bool {
        false
    }

    fn run(&self, options: &Options, deps: &Deps, err: &mut dyn Write) -> Outcome {
        claude_network::run(options, deps, err)
    }
}
