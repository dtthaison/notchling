use super::agy_evidence::EditEvidence;
use super::agy_trust::{self, Trusted};
use super::deps::{Deps, Ended, GateAsk};
use super::options::{self, Tool};
use super::outcome::{render, to_json, Outcome, NO_ROOM, NO_TURN};
use super::plan_use::{Gauge, Meter};
use super::record::{Delegation, Recorder};
use super::watchdog::Watch;
use super::{
    agent_command, agent_roles, agent_target, agy_pick, escalate, map, media, miss_hook,
    review_loop, role_models, switches, target,
};
use crate::catalog::roles::Roles;
use crate::tools::codex::models;
use crate::tools::codex::process::RealSpawner;
use crate::transcript::util::now_secs;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

static RUNNING: AtomicUsize = AtomicUsize::new(0);

pub fn running() -> usize {
    RUNNING.load(Ordering::SeqCst)
}

#[cfg(test)]
thread_local! {
    static RUNNING_HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn running_here() -> usize {
    RUNNING_HERE.with(std::cell::Cell::get)
}

pub struct RunningGuard;

impl RunningGuard {
    pub fn enter() -> RunningGuard {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        #[cfg(test)]
        RUNNING_HERE.with(|here| here.set(here.get() + 1));
        RunningGuard
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
        #[cfg(test)]
        RUNNING_HERE.with(|here| here.set(here.get() - 1));
    }
}

pub const CHECKS_FAILED: &str = "checks_failed";
pub const CHECKS_SKIPPED: &str = "checks_skipped";

#[path = "codex_seat.rs"]
mod codex_seat;

#[path = "private_seat.rs"]
mod private_seat;

#[path = "command_quota.rs"]
mod quota_run;

pub fn turn_at(
    quota_dir: &Path,
    tool: Tool,
    stop: &AtomicBool,
    deadline: Instant,
) -> Option<Arc<File>> {
    private_seat::turn_at(quota_dir, tool, stop, deadline).map(Arc::new)
}

pub struct Context<'a> {
    pub cwd: &'a Path,
    pub home: Option<&'a Path>,
    pub depth: Option<&'a str>,
    pub record: Option<RecordTo<'a>>,
}

pub struct RecordTo<'a> {
    pub dir: &'a Path,
    pub parent_session: &'a str,
    pub parent_cwd: &'a str,
    pub pid: u32,
}

pub fn run(
    args: &[String],
    ctx: &Context<'_>,
    deps: Deps,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    run_with(args, ctx, deps, &Watch::real(None), out, err)
}

pub fn run_with(
    args: &[String],
    ctx: &Context<'_>,
    mut deps: Deps,
    clock: &Watch,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let _running = RunningGuard::enter();
    if args.first().is_some_and(|a| target::is_agent(a)) {
        deps.depth = match options::enter_depth(ctx.depth) {
            Ok(depth) => depth,
            Err(message) => return usage_error(err, &message),
        };
        return agent_command::run(&args[1..], ctx, &deps, &RealSpawner, out, err);
    }
    let parsed = match options::parse(args, ctx.cwd, ctx.home) {
        Ok(p) => p,
        Err(e) => return usage_error(err, &e.message),
    };
    deps.depth = match options::enter_depth(ctx.depth) {
        Ok(depth) => depth,
        Err(message) => return usage_error(err, &message),
    };
    deps.clean = parsed.clean;
    deps.asked = role_models::Asked::of(&parsed);
    let gauge = Gauge::of(&deps);
    if parsed
        .account
        .as_deref()
        .is_some_and(|account| !account.trim().is_empty() && account.trim() != "auto")
    {
        deps.pool = None;
        deps.quota_switch = None;
    }
    let mut options = parsed.options;
    let mut commands_from = None;
    if takes_default_commands(options.tool, options.write, parsed.commands_given) {
        let defaults = super::builder_checks::defaults(Path::new(&options.folder));
        options.commands = defaults.commands;
        commands_from = defaults.from.map(String::from);
    }
    let reason = parsed
        .reason
        .clone()
        .or_else(|| deps.claude_target.as_ref().and_then(|t| t.reason.clone()));
    if !Path::new(&options.folder).exists() {
        return usage_error(err, &format!("No folder at {}.", options.folder));
    }
    if switches::is_off(deps.settings_file().as_deref(), options.tool) {
        let mut outcome = Outcome::new(options.tool);
        outcome.error = Some(switches::refusal(options.tool));
        return finish(&outcome, parsed.json, out);
    }
    let started = Instant::now();
    let by_timeout = started + options.timeout;
    let deadline = deps.until.map_or(by_timeout, |until| until.min(by_timeout));
    let Some(prepared) = quota_run::prepare(&options, &deps, deadline) else {
        let mut outcome = Outcome::new(options.tool);
        outcome.timed_out = true;
        outcome.seconds = started.elapsed().as_secs_f64();
        return finish(&outcome, parsed.json, out);
    };
    let turn = match deps.turn.take() {
        Some(turn) => Ok(Some(turn)),
        None => private_seat::turn_to_choose(options.tool, &deps, deadline)
            .map(|turn| turn.map(Arc::new)),
    };
    let refused = match &turn {
        Err(private_seat::NoTurn) => {
            let word = crate::words::delegate::choice_no_turn();
            Some((word.to_string(), NO_TURN))
        }
        Ok(_) => quota_run::refusal(&options, &deps, &prepared)
            .or_else(|| {
                private_seat::refused_by_the_new_choice(&options, &deps, &prepared, deadline)
            })
            .map(|message| (message, NO_ROOM)),
    };
    if let Some((message, code)) = refused {
        let mut outcome = Outcome::new(options.tool);
        outcome.model = options.model.clone();
        outcome.effort = options.effort.clone();
        outcome.error = Some(message);
        outcome.code = Some(code.into());
        outcome.reason = reason.clone();
        return finish(&outcome, parsed.json, out);
    }
    let recorder = ctx.record.as_ref().map(|to| {
        let mut record = Delegation::new(
            to.parent_session,
            to.parent_cwd,
            &options,
            now_secs(),
            to.pid,
        );
        record.account = deps
            .claude_target
            .as_ref()
            .map(|t| t.named())
            .or_else(|| prepared.account_id())
            .or_else(|| gauge.account(options.tool));
        record.account_label = deps.claude_target.as_ref().and_then(|t| t.label());
        record.reason = reason.clone();
        record.commands_from = commands_from.clone();
        Arc::new(Recorder::start(to.dir, record, now_secs()))
    });
    drop(turn);
    if options.map {
        let built = map::build(
            &options,
            deps.catalog_file.as_deref().and_then(Path::parent),
            now_secs() as u64,
        );
        options.prompt.push_str(&built.text);
        if let Some(path) = &built.saved {
            let _ = writeln!(
                err,
                "{}",
                crate::words::delegate::map_saved(&path.to_string_lossy())
            );
        }
    }
    deps.recorder = recorder.clone();
    let meter = |recorder| Arc::new(Meter::open(gauge, recorder, options.tool));
    deps.meter = recorder.clone().map(meter);
    let stop = deps.stop.clone();
    let watch = Watch {
        stall: parsed.stall,
        ..clock.clone()
    };
    let mut misses: Vec<Outcome> = Vec::new();
    let mut outcome = quota_run::run(
        options.clone(),
        &deps,
        prepared,
        (started, deadline),
        (&watch, &mut misses),
        err,
    );
    outcome.reason = reason;
    if let (Some(dir), false) = (&options.out, outcome.media.is_empty()) {
        let files: Vec<PathBuf> = outcome.media.iter().map(PathBuf::from).collect();
        match media::copy_to(&files, Path::new(dir)) {
            Ok(copied) => {
                outcome.copied = copied
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
            }
            Err(e) => {
                outcome.error = outcome
                    .error
                    .or_else(|| Some(format!("Couldn't copy to {dir}: {e}")));
            }
        }
    }
    if outcome.agy_edit_evidence == Some(EditEvidence::NoEdits)
        && outcome.copied.is_empty()
        && outcome.error.is_none()
        && !outcome.timed_out
    {
        outcome.error = Some(crate::words::delegate::declined_no_edits().into());
        outcome.code = Some("declined_no_edits".into());
        outcome.wrapped_up = false;
    }
    if options.write && !parsed.no_checks && outcome.exit_code() == 0 {
        let ended = gate_and_fix(
            &options,
            &deps,
            parsed.review_rounds,
            (deadline, &watch),
            (&mut outcome, &mut misses),
            err,
        );
        match ended {
            Some(Ended::Failed(summary)) => {
                outcome.leave_checks(summary);
                outcome.code = Some(CHECKS_FAILED.into());
            }
            Some(Ended::Changes(review)) => {
                outcome.leave_checks(review.summary);
                outcome.code = Some(CHECKS_FAILED.into());
            }
            Some(Ended::Skipped(why)) => {
                outcome.code = Some(CHECKS_SKIPPED.into());
                outcome.checks = Some(why);
            }
            Some(Ended::Green | Ended::Approved(_)) | None => {}
        }
    }
    if let Some(recorder) = &recorder {
        if options.write {
            for miss in &misses {
                recorder.also_wrote(miss.model.as_deref());
            }
            recorder.stamp(super::record::git_head(&options.folder));
        }
        recorder.finish(&outcome, stop.load(Ordering::SeqCst), now_secs());
    }
    if let Some(meter) = deps.meter.as_ref().filter(|_| !stop.load(Ordering::SeqCst)) {
        meter.close();
    }
    if !stop.load(Ordering::SeqCst) {
        if let Some(to) = &ctx.record {
            note_misses(to, &options.folder, &misses, &outcome);
        }
    }
    if let Some(seen) = &deps.outcome_seen {
        seen(&outcome);
    }
    finish(&outcome, parsed.json, out)
}

fn gate_and_fix(
    options: &options::Options,
    deps: &Deps,
    review_rounds: u32,
    (deadline, watch): (Instant, &Watch),
    (outcome, misses): (&mut Outcome, &mut Vec<Outcome>),
    err: &mut dyn Write,
) -> Option<Ended> {
    let folder = Path::new(&options.folder);
    let left = || deadline.saturating_duration_since(Instant::now());
    let Some(review) = deps.review_loop.clone() else {
        let check = deps.end_checks.as_ref()?;
        return check(folder, left(), &deps.stop);
    };
    let moved_after_stall = outcome.quiet_secs.is_some() && outcome.retried_on.is_some();
    let held_on = outcome.private_seat.then(|| {
        outcome
            .account
            .clone()
            .or_else(|| outcome.attempt_accounts.last().cloned())
            .unwrap_or_else(|| "-".into())
    });
    let rounds = if outcome.session.is_some() && !moved_after_stall && held_on.is_none() {
        review_rounds
    } else {
        0
    };
    let author = outcome.model.clone().or_else(|| options.model.clone());
    let session = std::cell::RefCell::new(outcome.session.clone());
    let mut pinned = deps.clone();
    pinned.pool = None;
    pinned.quota_switch = None;
    let mut state = || (review.state)(folder);
    let mut gate = |ask: &GateAsk| (review.gate)(folder, ask, left(), &deps.stop);
    let run_fix = std::cell::RefCell::new(|prompt: String, stronger: Option<(&str, &str)>| {
        let mut next = options.clone();
        next.session.clone_from(&session.borrow());
        next.prompt = prompt;
        next.map = false;
        if let Some((model, effort)) = stronger {
            next.model = Some(model.to_string());
            next.effort = Some(effort.to_string());
        }
        let started = Instant::now();
        let mut unused = Vec::new();
        let fixed = match quota_run::prepare(&next, &pinned, deadline) {
            Some(prepared) => quota_run::run(
                next,
                &pinned,
                prepared,
                (started, deadline),
                (watch, &mut unused),
                err,
            ),
            None => {
                let mut fixed = Outcome::new(options.tool);
                fixed.timed_out = true;
                fixed
            }
        };
        if fixed.session.is_some() {
            session.borrow_mut().clone_from(&fixed.session);
        }
        fixed
    });
    let mut fix = |prompt: String| (run_fix.borrow_mut())(prompt, None);
    let mut escalate = |left: String| {
        let (model, effort) = escalate::stronger(deps, options.tool, author.as_deref())?;
        let prompt = review_loop::escalate_prompt(&model, &left);
        let mut fixed = (run_fix.borrow_mut())(prompt, Some((&model, &effort)));
        fixed.model = Some(model.clone());
        Some((model, fixed))
    };
    let looped = review_loop::drive(
        rounds,
        author.as_deref(),
        review_loop::Steps {
            state: &mut state,
            gate: &mut gate,
            fix: &mut fix,
            escalate: &mut escalate,
        },
    );
    for fixed in &looped.fixes {
        review_loop::merge_fix(outcome, fixed);
        if fixed.code.as_deref() == Some(super::watchdog::STALLED) {
            let mut missed = fixed.clone();
            if missed.account.is_none() && missed.attempt_accounts.is_empty() {
                missed.account = outcome
                    .account
                    .clone()
                    .or_else(|| outcome.attempt_accounts.last().cloned());
            }
            if missed.model.is_none() {
                missed.model = outcome.model.clone().or_else(|| options.model.clone());
            }
            misses.push(missed);
        }
    }
    if let (Some(account), Some(Ended::Changes(_)), true) =
        (&held_on, &looped.ended, review_rounds > 0)
    {
        outcome
            .warnings
            .push(crate::words::delegate::review_not_fixed_seat(account));
    }
    if let (Some(note), Some(seen)) = (&looped.note, &deps.escalated) {
        if note.escalated_to.is_some() || note.needs_person {
            seen(folder, note);
        }
    }
    outcome.review = looped.note;
    looped.ended
}

pub fn takes_default_commands(_tool: Tool, write: bool, given: bool) -> bool {
    write && !given
}

fn note_misses(to: &RecordTo<'_>, folder: &str, misses: &[Outcome], last: &Outcome) {
    let Some(data) = to.dir.parent() else {
        return;
    };
    let at_ms = (now_secs() * 1000.0) as i64;
    for (n, outcome) in misses.iter().chain(std::iter::once(last)).enumerate() {
        let job = format!("{}-{}-{at_ms}-{n}", outcome.tool.raw(), to.pid);
        miss_hook::note(data, outcome, folder, &job, at_ms);
    }
}

pub(super) fn trust_folder(folder: &str, deps: &Deps, err: &mut dyn Write) {
    let Some(files) = &deps.agy_trust else {
        return;
    };
    if let Trusted::Added(_) = agy_trust::trust(files, Path::new(folder)) {
        let _ = writeln!(
            err,
            "Added {folder} to Antigravity CLI's trusted workspaces (Claude Code trusts it)."
        );
    }
}

fn finish(outcome: &Outcome, json: bool, out: &mut dyn Write) -> i32 {
    let text = if json {
        to_json(outcome)
    } else {
        render(outcome)
    };
    let _ = writeln!(out, "{text}");
    outcome.exit_code()
}

fn usage_error(err: &mut dyn Write, message: &str) -> i32 {
    let _ = writeln!(err, "{message}");
    2
}

fn agent_pick(args: &[String], json: bool, deps: &Deps, out: &mut dyn Write) -> i32 {
    agent_roles::run(
        args,
        json,
        deps.catalog_file.as_deref(),
        agent_target::endpoints_file(deps).as_deref(),
        out,
    )
}

pub fn models_listing(args: &[String], deps: &Deps, out: &mut dyn Write) -> i32 {
    if agent_roles::wants(args) {
        return agent_pick(args, false, deps, out);
    }
    if role_models::wants_for(args) {
        return role_models::run_for(args, false, deps, out);
    }
    let only = args.first().and_then(|a| Tool::from_name(a));
    let roles = Roles::load(deps.catalog_file.as_deref());
    let off = switches::off_tools(deps);
    let mut lines: Vec<String> = Vec::new();
    if only != Some(Tool::Agy) && !off.contains(&Tool::Codex) {
        lines.push("codex (--model <slug> --effort <level>):".into());
        let known = models::load_with(&deps.codex_home, deps.codex_snapshot().as_deref());
        if known.is_empty() {
            lines.push("  (Codex hasn't cached its model list yet; run codex once)".into());
        }
        for m in known {
            let default = m
                .default_effort
                .map(|d| format!(" (default {d})"))
                .unwrap_or_default();
            lines.push(format!(
                "  {}  efforts: {}{default}{}",
                m.slug,
                m.efforts.join(", "),
                role_models::suffix(roles.tool("codex"), &m.slug)
            ));
        }
        lines.extend(role_models::effort_lines(roles.tool("codex")));
    }
    if only != Some(Tool::Codex) && !off.contains(&Tool::Agy) {
        lines.push("agy (--model <model> --effort <level>):".into());
        let listing = deps
            .agy_binary
            .as_deref()
            .and_then(|agy| (deps.capture)(Path::new(agy), &["models"]));
        match listing {
            Some(listing) => {
                for (model, levels) in agy_pick::models(&listing) {
                    let efforts = if levels.is_empty() {
                        String::new()
                    } else {
                        format!("  efforts: {}", levels.join(", "))
                    };
                    let marks = role_models::suffix(roles.tool("antigravity"), &model);
                    lines.push(format!("  {model}{efforts}{marks}"));
                }
                lines.extend(role_models::effort_lines(roles.tool("antigravity")));
            }
            None => lines.push("  (couldn't run agy models)".into()),
        }
    }
    for tool in off.iter().filter(|t| only.is_none() || only == Some(**t)) {
        lines.push(format!("note: {}", switches::note(*tool)));
    }
    let _ = writeln!(out, "{}", lines.join("\n"));
    0
}

pub fn models_listing_json(args: &[String], deps: &Deps, out: &mut dyn Write) -> i32 {
    if agent_roles::wants(args) {
        return agent_pick(args, true, deps, out);
    }
    if role_models::wants_for(args) {
        return role_models::run_for(args, true, deps, out);
    }
    let only = args.first().and_then(|a| Tool::from_name(a));
    let roles = Roles::load(deps.catalog_file.as_deref());
    let off = switches::off_tools(deps);
    let mut root = serde_json::Map::new();
    if only != Some(Tool::Agy) && !off.contains(&Tool::Codex) {
        let models: Vec<serde_json::Value> =
            models::load_with(&deps.codex_home, deps.codex_snapshot().as_deref())
                .into_iter()
                .map(|m| {
                    let mut v = serde_json::json!({
                        "slug": m.slug,
                        "name": m.name,
                        "summary": m.summary,
                        "efforts": m.efforts,
                    });
                    if let Some(d) = m.default_effort {
                        v["defaultEffort"] = d.into();
                    }
                    if let Some(w) = m.context_window {
                        v["contextWindow"] = w.into();
                    }
                    role_models::json_fields(roles.tool("codex"), &m.slug, &mut v);
                    v
                })
                .collect();
        root.insert(
            "codex".into(),
            serde_json::json!({ "models": models, "notForEfforts": role_models::efforts_json(roles.tool("codex")) }),
        );
    }
    if only != Some(Tool::Codex) && !off.contains(&Tool::Agy) {
        let listing = deps
            .agy_binary
            .as_deref()
            .and_then(|agy| (deps.capture)(Path::new(agy), &["models"]));
        let available = listing.is_some();
        let models: Vec<serde_json::Value> = listing
            .map(|l| {
                agy_pick::models(&l)
                    .into_iter()
                    .map(|(model, efforts)| {
                        let mut v = serde_json::json!({"model": model, "efforts": efforts});
                        role_models::json_fields(roles.tool("antigravity"), &model, &mut v);
                        v
                    })
                    .collect()
            })
            .unwrap_or_default();
        root.insert(
            "agy".into(),
            serde_json::json!({ "available": available, "models": models, "notForEfforts": role_models::efforts_json(roles.tool("antigravity")) }),
        );
    }
    for tool in off.iter().filter(|t| only.is_none() || only == Some(**t)) {
        root.insert(
            tool.raw().into(),
            serde_json::json!({"off": true, "models": [], "note": switches::note(*tool)}),
        );
    }
    let value = serde_json::Value::Object(root);
    let _ = writeln!(
        out,
        "{}",
        serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
    );
    0
}

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;
