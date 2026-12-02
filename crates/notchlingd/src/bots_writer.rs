use crate::bots_plan_session::PlanStart;
use notchling_engine::bots::plan_reader::{commands_of, fence_tools_for, Grant};
use notchling_engine::bots::templates;
use notchling_engine::delegate::deps::Deps;
use std::path::Path;

pub struct WriterRun<'a> {
    pub run: &'a str,
    pub item: &'a str,
    pub folder: &'a Path,
    pub model: &'a str,
    pub effort: &'a str,
    pub hook_command: &'a str,
    pub expires_at: i64,
}

pub fn confined_deps(mut deps: Deps) -> Deps {
    deps.reply_limits = false;
    deps.tools_off = false;
    deps.confine = true;
    deps
}

pub fn fenced_start(run: &WriterRun<'_>) -> PlanStart {
    let builder = templates::builder();
    let grant = Grant {
        tools: builder.tools,
        commands: builder.commands,
    };
    PlanStart {
        run: run.run.to_string(),
        item: run.item.to_string(),
        folder: run.folder.to_path_buf(),
        model: run.model.to_string(),
        effort: run.effort.to_string(),
        tools: fence_tools_for(&grant, true),
        commands: commands_of(&grant),
        hook_command: run.hook_command.to_string(),
        expires_at: run.expires_at,
        write: true,
    }
}

#[cfg(test)]
#[path = "bots_writer_tests.rs"]
mod tests;
