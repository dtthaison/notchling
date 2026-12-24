use super::agent_target::{self, AgentCli, AgentJob, Ran, USAGE};
use super::command::{Context, CHECKS_FAILED, CHECKS_SKIPPED};
use super::deps::{Deps, Ended};
use super::options::Tool;
use super::outcome::Outcome;
use super::record::{Delegation, Recorder};
use super::switches;
use crate::tools::codex::process::ToolSpawner;
use crate::transcript::util::now_secs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Instant;

const RECORD_SHAPE: Tool = switches::TOOLS[0];

pub fn run(
    args: &[String],
    ctx: &Context<'_>,
    deps: &Deps,
    spawner: &dyn ToolSpawner,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let agent = match agent_target::parse(args, ctx.cwd) {
        Ok(agent) => agent,
        Err(message) => {
            let _ = writeln!(err, "{message}\n{USAGE}");
            return 2;
        }
    };
    if switches::agent_is_off(deps.settings_file().as_deref()) {
        let mut ran = Ran::new(&agent.endpoint, &agent.job);
        ran.reply.error = Some(switches::agent_refusal());
        return print(&ran, agent.json, out);
    }
    let recorder = ctx.record.as_ref().map(|to| {
        let mut record = Delegation::new(
            to.parent_session,
            to.parent_cwd,
            &agent.job.options(RECORD_SHAPE),
            now_secs(),
            to.pid,
        );
        record.tool = AgentCli::NAME.to_string();
        Recorder::start(to.dir, record, now_secs())
    });
    let started = Instant::now();
    let mut ran = agent_target::execute(&agent, deps, spawner);
    end_checks(&agent, deps, started, &mut ran);
    if let Some(recorder) = &recorder {
        if agent.job.write {
            recorder.stamp(super::record::git_head(&agent.job.folder));
        }
        recorder.finish(
            &outcome_of(&agent, &ran),
            deps.stop.load(Ordering::SeqCst),
            now_secs(),
        );
    }
    print(&ran, agent.json, out)
}

fn end_checks(agent: &AgentJob, deps: &Deps, started: Instant, ran: &mut Ran) {
    if !agent.job.write || agent.no_checks || ran.exit_code() != 0 {
        return;
    }
    let deadline = started + agent.job.timeout;
    let ended = deps.end_checks.as_ref().and_then(|check| {
        let left = deadline.saturating_duration_since(Instant::now());
        check(Path::new(&agent.job.folder), left, &deps.stop)
    });
    match ended {
        Some(Ended::Failed(summary)) => {
            ran.reply.error = Some(summary);
            ran.code = Some(CHECKS_FAILED.into());
        }
        Some(Ended::Changes(review)) => {
            ran.reply.error = Some(super::review_loop::summary_with_findings(&review));
            ran.code = Some(CHECKS_FAILED.into());
        }
        Some(Ended::Skipped(why)) => {
            ran.code = Some(CHECKS_SKIPPED.into());
            ran.checks = Some(why);
        }
        Some(Ended::Green | Ended::Approved(_)) | None => {}
    }
}

pub fn outcome_of(agent: &AgentJob, ran: &Ran) -> Outcome {
    let mut outcome = Outcome::new(RECORD_SHAPE);
    outcome.session = ran.reply.session.clone();
    outcome.model = ran.model.clone();
    outcome.effort = agent.job.effort.clone();
    outcome.reply = ran.reply.text.clone();
    outcome.error = ran.reply.error.clone();
    outcome.code = ran.code.clone();
    outcome.timed_out = ran.timed_out;
    outcome.seconds = ran.seconds;
    outcome.tokens = ran.reply.tokens;
    outcome.cost_usd = ran.reply.cost_usd;
    outcome.checks = ran.checks.clone();
    outcome
}

fn print(ran: &Ran, json: bool, out: &mut dyn Write) -> i32 {
    let text = if json {
        agent_target::to_json(ran)
    } else {
        agent_target::render(ran)
    };
    let _ = writeln!(out, "{text}");
    ran.exit_code()
}

#[cfg(test)]
#[path = "agent_command_tests.rs"]
mod tests;
