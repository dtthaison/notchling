use super::agy_run;
use super::deps::Deps;
use super::network_again;
use super::options::{Options, Tool};
use super::outcome::Outcome;
use super::target::{Availability, DelegateTarget, Job, Reply, ToolTarget};
use crate::catalog::Tool as CatalogTool;
use crate::tools::agy::lost_network;
use crate::tools::agy::runner::NO_BINARY;
use crate::tools::codex::plan::TurnSpec;
use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;

const IMAGES_SPEND: &str = "gemini";

pub struct AgyCli;

fn lost(outcome: &Outcome) -> bool {
    !outcome.timed_out && outcome.error.as_deref().is_some_and(lost_network)
}

pub(super) fn run_through(options: &Options, deps: &Deps, err: &mut dyn Write) -> Outcome {
    let once = |options: &Options, err: &mut dyn Write| agy_run::run(options, deps, err);
    network_again::go_on(options, deps, lost, &once, err)
}

impl DelegateTarget for AgyCli {
    fn name(&self) -> &'static str {
        Tool::Agy.raw()
    }

    fn title(&self) -> &'static str {
        Tool::Agy.title()
    }

    fn catalog_tool(&self) -> CatalogTool {
        CatalogTool::Antigravity
    }

    fn availability(&self, deps: &Deps) -> Availability {
        if deps.agy_binary.is_none() {
            return Availability::NotInstalled(NO_BINARY.into());
        }
        Availability::Ready
    }

    fn launch(&self, job: &Job, deps: &Deps) -> Option<TurnSpec> {
        let binary = deps.agy_binary.as_deref()?;
        let options = job.options(self.tool());
        Some(TurnSpec {
            program: PathBuf::from(binary),
            args: agy_run::ARGS.iter().map(|a| a.to_string()).collect(),
            cwd: options.folder.clone(),
            env: agy_run::child_env(&options, deps)
                .into_iter()
                .map(|(k, v)| (k, Some(v)))
                .collect(),
            own_group: false,
            stdin: None,
            keep_fd: None,
        })
    }

    fn stops_at_a_tool_call(&self) -> bool {
        true
    }

    fn makes_model(&self, model: &str) -> bool {
        model.starts_with("gemini-")
    }

    fn takes_account(&self) -> bool {
        true
    }

    fn makes_images(&self) -> bool {
        true
    }

    fn parse(&self, output: &str, _job: &Job, _deps: &Deps) -> Reply {
        let mut reply = Reply::default();
        for line in output.lines() {
            let Ok(root) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let params = root.get("params");
            if let Some(id) = params
                .and_then(|p| p.get("sessionId"))
                .and_then(Value::as_str)
            {
                reply.session.get_or_insert_with(|| id.to_string());
            }
            if let Some(message) = root
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
            {
                reply.error = Some(message.to_string());
            }
            let update = params.and_then(|p| p.get("update"));
            let kind = update
                .and_then(|u| u.get("sessionUpdate"))
                .and_then(Value::as_str);
            if kind != Some("agent_message_chunk") {
                continue;
            }
            if let Some(text) = update
                .and_then(|u| u.get("content"))
                .and_then(|c| c.get("text"))
                .and_then(Value::as_str)
            {
                reply.text.push_str(text);
            }
        }
        reply
    }
}

impl ToolTarget for AgyCli {
    fn tool(&self) -> Tool {
        Tool::Agy
    }

    fn uses_seats(&self) -> bool {
        true
    }

    fn allows_stale_limits(&self) -> bool {
        true
    }

    fn images_spend(&self) -> &'static str {
        IMAGES_SPEND
    }

    fn run(&self, options: &Options, deps: &Deps, err: &mut dyn Write) -> Outcome {
        super::command::trust_folder(&options.folder, deps, err);
        run_through(options, deps, err)
    }
}
