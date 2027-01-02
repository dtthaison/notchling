use crate::contract::{self, Failure};
use crate::delegate_agent_view::from_session;
use crate::delegate_agy_cli as agy_delegate;
use crate::delegate_claude_cli::{self as claude_delegate, Asked};
use crate::delegate_claude_failover::{self as claude_failover, NoSeat};
use crate::delegate_quota_cli::SocketQuota;
use crate::layout::Layout;
use notchling_engine::delegate::command::{self, Context, RecordTo};
use notchling_engine::delegate::deps::ClaudeTarget;
use notchling_engine::delegate::followup;
use notchling_engine::delegate::options::{Tool, DEPTH_VARIABLE};
use notchling_engine::delegate::outcome::Outcome;
use notchling_engine::delegate::plan_use::Plans;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::record;
use notchling_engine::delegate::switches;
use notchling_engine::settings::Settings;
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

static SIGNALLED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn on_signal(_: libc::c_int) {
    SIGNALLED.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
pub fn stop_on_signals(stop: Arc<AtomicBool>) {
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
    unsafe {
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
        libc::signal(libc::SIGHUP, handler);
    }
    std::thread::spawn(move || loop {
        if SIGNALLED.swap(false, Ordering::SeqCst) {
            stop.store(true, Ordering::SeqCst);
        }
        std::thread::sleep(Duration::from_millis(50));
    });
}

#[cfg(not(unix))]
pub fn stop_on_signals(_stop: Arc<AtomicBool>) {
    let _ = &SIGNALLED;
}

pub fn folders(
    layout: &Layout,
    real_home: &Path,
    path: String,
    codex_home: Option<&std::ffi::OsStr>,
) -> Folders {
    let settings = Settings::open(&layout.data_dir.join("settings.json")).ok();
    let on = |key: &str| {
        settings
            .as_ref()
            .and_then(|s| s.get_bool(key))
            .unwrap_or(true)
    };
    let network = on("codexNetwork");
    let continue_after_network = on(notchling_engine::control::network::KEY);
    Folders {
        home: real_home.to_path_buf(),
        codex_home: layout.codex_dir_with(codex_home),
        antigravity: layout.antigravity_dir(),
        claude_json: layout.home().join(".claude.json"),
        path,
        network,
        continue_after_network,
        catalog_file: layout.state_dir().join("catalog.json"),
        quota_dir: Some(layout.data_dir.join("daemon").join("accounts")),
    }
}

fn setup(json: bool) -> Option<(Layout, Folders)> {
    let Some(layout) = Layout::from_env(None) else {
        Failure::failed("No home folder in the environment, so nothing to find the tools from.")
            .report(json);
        return None;
    };
    let real_home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
    let path = std::env::var("PATH").unwrap_or_default();
    let folders = folders(
        &layout,
        &real_home,
        path,
        std::env::var_os("CODEX_HOME").as_deref(),
    );
    Some((layout, folders))
}

pub(crate) fn off_refusal(args: &[String], settings: &Path) -> Option<Failure> {
    let tool = args.first().and_then(|a| Tool::from_name(a))?;
    if !switches::is_off(Some(settings), tool) {
        return None;
    }
    let mut failure = Failure::new(contract::REFUSED, "switch_off", switches::refusal(tool));
    failure.human = Some(format!(
        "{} {}",
        failure.message,
        switches::turn_on_hint(tool)
    ));
    failure.ask = Some(json!({
        "command": switches::turn_on_command(tool),
        "kind": "settings",
        "key": switches::key_of(tool),
        "text": switches::turn_on_hint(tool),
    }));
    Some(failure)
}

fn followup_args(args: &[String], layout: Option<&Layout>) -> Result<Vec<String>, Failure> {
    let scanned = followup::scan(args).map_err(Failure::usage)?;
    let local = || {
        let found = layout
            .map(|layout| record::read_all(&layout.data_dir.join(record::FOLDER)))
            .unwrap_or_default();
        followup::rewrite(args, &found, &|path| std::fs::read_to_string(path).ok())
            .map_err(Failure::usage)
    };
    let mut body = serde_json::Map::new();
    body.insert("job".into(), json!(scanned.job));
    body.insert("flags".into(), json!(scanned.passed));
    body.insert("dryRun".into(), json!(true));
    if let Some(tool) = scanned.tool {
        body.insert("tool".into(), json!(tool));
    }
    body.insert("text".into(), json!(scanned.text));
    if let Some(path) = scanned.file {
        let log = std::fs::read_to_string(path)
            .map_err(|_| Failure::usage(format!("Couldn't read {path}.")))?;
        body.insert("log".into(), json!(log));
    }
    let Ok(mut client) = contract::connect(None) else {
        return local();
    };
    client.set_timeout(Duration::from_secs(5));
    match contract::call(
        &mut client,
        ops::DELEGATE_FOLLOWUP,
        from_session(Value::Object(body)),
    ) {
        Ok(reply) => reply["args"]
            .as_array()
            .and_then(|list| {
                list.iter()
                    .map(|v| v.as_str().map(str::to_string))
                    .collect::<Option<Vec<String>>>()
            })
            .ok_or_else(|| Failure::failed("Notchling sent something unexpected.")),
        Err(failure) if failure.exit == contract::NOT_RUNNING => local(),
        Err(failure) => Err(failure),
    }
}

pub fn run(args: &[String]) -> i32 {
    if crate::delegate_status_cli::wants(args) {
        return crate::delegate_status_cli::run(args);
    }
    let layout = Layout::from_env(None);
    let rewritten: Vec<String>;
    let args = if followup::wants(args) {
        if args.iter().any(|a| a == "--machine") {
            if let Some(code) = crate::cluster_dispatch_delegate::run_machine(args) {
                return code;
            }
        }
        match followup_args(args, layout.as_ref()) {
            Ok(list) => {
                rewritten = list;
                &rewritten[..]
            }
            Err(failure) => return failure.report(contract::wants_json(args)),
        }
    } else {
        args
    };
    if let Some(refused) = layout
        .as_ref()
        .and_then(|layout| off_refusal(args, &layout.data_dir.join("settings.json")))
    {
        return refused.report(contract::wants_json(args));
    }
    if let Some(code) = crate::cluster_dispatch_delegate::run_machine(args) {
        return code;
    }
    let json = contract::wants_json(args);
    let Some((layout, folders)) = setup(json) else {
        return contract::FAILED;
    };
    let Ok(cwd) = std::env::current_dir() else {
        return Failure::failed("Can't tell which folder this runs in.").report(json);
    };
    if let Some(refused) =
        crate::disk::queue::hold_in_daemon_data(args, &cwd, &folders.home, &layout.data_dir)
    {
        return refused.report(json);
    }
    crate::disk::note_write_job(args, &cwd, &folders.home, &layout.data_dir);
    let raw_depth = std::env::var(DEPTH_VARIABLE).ok();
    if let Ok(deeper) = notchling_engine::delegate::options::enter_depth(raw_depth.as_deref()) {
        std::env::set_var(DEPTH_VARIABLE, deeper.to_string());
    }
    let stop = Arc::new(AtomicBool::new(false));
    stop_on_signals(stop.clone());
    let mut deps = real::deps(&folders, stop.clone());
    let quota = quota_switch(&layout, &folders);
    deps.pool = Some(quota.clone());
    deps.plans = Some(Plans::of(quota.clone()));
    deps.quota_switch = Some(quota);
    let mut deps = checked(deps, &layout.socket);
    deps.caller_tool = calling_tool(&layout, &folders);
    let reported = Arc::new(AtomicBool::new(false));
    let claimed = Arc::new(std::sync::Mutex::new(None));
    let last = Arc::new(std::sync::Mutex::new(None));
    let started_at = std::time::Instant::now();
    let mut failover: Option<(Vec<String>, Asked, Duration)> = None;
    if claude_delegate::wants_claude(args) {
        let parsed = notchling_engine::delegate::options::parse(args, &cwd, Some(&folders.home));
        if let Ok(parsed) = parsed {
            let ready = std::path::Path::new(&parsed.options.folder).exists()
                && notchling_engine::delegate::options::enter_depth(raw_depth.as_deref()).is_ok();
            if ready {
                let mut asked = Asked::new(parsed.options.model.clone(), &|name| {
                    std::env::var(name).ok()
                });
                deps.until = deps.new_choice.then(|| started_at + parsed.options.timeout);
                asked.choice = deps
                    .new_choice
                    .then(|| claude_delegate::ByRule::of(&parsed, deps.caller_tool));
                if claude_delegate::is_auto(parsed.account.as_deref()) {
                    failover = Some((
                        notchling_engine::delegate::options::to_args(&parsed),
                        asked.clone(),
                        parsed.options.timeout,
                    ));
                }
                match claude_delegate::choose(
                    &layout.socket,
                    parsed.account.as_deref(),
                    &asked,
                    parsed.options.timeout,
                ) {
                    Ok(target) => {
                        *claimed.lock().unwrap_or_else(|e| e.into_inner()) = Some(target.clone());
                        deps.claude_target = Some(target);
                        let socket = layout.socket.clone();
                        let stopped = stop.clone();
                        deps.claude_started = Some(Arc::new(move |target, pid| {
                            claude_delegate::report_started(&socket, target, pid, &stopped)
                        }));
                        let socket = layout.socket.clone();
                        let data_dir = layout.data_dir.clone();
                        let reported = reported.clone();
                        let last = last.clone();
                        let stopped = stop.clone();
                        deps.claude_done = Some(Arc::new(move |target, outcome| {
                            reported.store(true, Ordering::SeqCst);
                            *last.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome.clone());
                            claude_delegate::report_done(
                                &socket, &data_dir, target, outcome, &stopped,
                            )
                        }));
                    }
                    Err(failure) => return failure.report(json),
                }
            }
        }
    }
    let cargo_home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    let places = agy_delegate::Places {
        real_home: &folders.home,
        agy_dir: &folders.antigravity,
        cargo_home: cargo_home.as_deref(),
    };
    let agy_job = agy_delegate::job_of(args, &cwd, &folders.home, &deps);
    let agy_turn = agy_delegate::Turn::default();
    let agy_until = started_at + agy_job.as_ref().map_or(Duration::ZERO, |job| job.timeout);
    if deps.new_choice && agy_job.is_some() {
        deps.until = Some(agy_until);
    }
    let (quota_dir, stopped) = (folders.quota_dir.clone(), stop.clone());
    let wait = move || {
        let Some(dir) = quota_dir.as_deref() else {
            return Ok(None);
        };
        match command::turn_at(dir, Tool::Agy, &stopped, agy_until) {
            None if !stopped.load(Ordering::SeqCst) => Err(agy_delegate::no_turn()),
            turn => Ok(turn),
        }
    };
    let socket_call = agy_delegate::socket_call(&layout.socket, agy_delegate::CALL);
    let mut agy_call = agy_turn.hold(socket_call, wait);
    let agy_seat = match &agy_job {
        Some(job) => match agy_delegate::prepare_seat(&mut agy_call, &mut deps, job, &places) {
            Ok(seat) => Some(seat),
            Err(failure) => return failure.report(json),
        },
        None => None,
    };
    let agy_last: Arc<std::sync::Mutex<Option<notchling_engine::delegate::outcome::Outcome>>> =
        Arc::new(std::sync::Mutex::new(None));
    if agy_seat.is_some() {
        deps.outcome_seen = Some(agy_seen(&agy_last));
        deps.turn = agy_turn.take();
    }
    if let Some(agy_delegate::Seat::Login(target)) = &agy_seat {
        let _ = writeln!(
            std::io::stderr(),
            "{}",
            notchling_locale::delegate::agy_account_used(&target.email)
        );
    }
    let home: PathBuf = folders.home.clone();
    let agent_home = layout.agent_dir();
    let claude_roots = layout.roots();
    let parent = crate::caller_session::delegate_parent(&crate::caller_session::CallerRoots {
        claude: &claude_roots,
        codex_home: Some(&folders.codex_home),
        agy_root: Some(&folders.antigravity),
        agent_home: Some(&agent_home),
    });
    let records = layout.data_dir.join(record::FOLDER);
    let parent_cwd = cwd.to_string_lossy();
    let ctx = Context {
        cwd: &cwd,
        home: Some(&home),
        depth: raw_depth.as_deref(),
        record: parent.as_deref().map(|parent_session| RecordTo {
            dir: &records,
            parent_session,
            parent_cwd: &parent_cwd,
            pid: std::process::id(),
        }),
    };
    let recorded = parent
        .as_ref()
        .map(|_| crate::jobs_cli::delegate_begin(args, &parent_cwd));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut code = command::run(args, &ctx, deps, &mut out, &mut err);
    if let (Some(first), Some(job)) = (agy_seat, &agy_job) {
        let last = agy_last.clone();
        let last_seen = move || last.lock().unwrap_or_else(|e| e.into_inner()).take();
        let left = || job.timeout.saturating_sub(started_at.elapsed());
        let mut rerun = |seat: &agy_delegate::Seat, remaining: Duration, stall: bool| {
            let places_of = (&layout, &folders);
            let mut deps = agy_rerun_deps(places_of, stop.clone(), &agy_last, seat, &places)?;
            deps.turn = agy_turn.take();
            deps.until = deps.new_choice.then_some(agy_until);
            out.clear();
            err.clear();
            let mut retry = claude_delegate::retry_args(&job.base, remaining);
            if stall {
                retry = agy_delegate::without_session(&retry);
            }
            Ok(command::run(&retry, &ctx, deps, &mut out, &mut err))
        };
        code = agy_delegate::follow_seat(
            &mut agy_call,
            job,
            (first, code),
            &places,
            agy_delegate::Runner {
                last: &last_seen,
                run: &mut rerun,
                left: &left,
            },
            &mut std::io::stderr(),
        );
    }
    if let Some((base, asked, timeout)) = &failover {
        let mut seats = CommandSeats {
            places: (&layout, &folders),
            ctx: &ctx,
            base,
            asked,
            stop: stop.clone(),
            claimed: claimed.clone(),
            reported: reported.clone(),
            last: last.clone(),
            said: (&mut out, &mut err),
        };
        let left = || timeout.saturating_sub(started_at.elapsed());
        match claude_failover::follow(&mut seats, code, &left) {
            Ok(ended) => code = ended,
            Err(failure) => {
                if let Some(recorded) = recorded {
                    crate::jobs_cli::delegate_end(recorded, failure.exit);
                }
                return failure.report_with(json, &outcome_of(&text_of(out)));
            }
        }
    }
    let target = claimed.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let (Some(target), false) = (target, reported.load(Ordering::SeqCst)) {
        let mut failed = notchling_engine::delegate::outcome::Outcome::new(
            notchling_engine::delegate::options::Tool::Claude,
        );
        failed.error = Some(claude_delegate::DID_NOT_RUN.to_string());
        claude_delegate::report_done(&layout.socket, &layout.data_dir, &target, &failed, &stop);
    }
    if let Some(recorded) = recorded {
        crate::jobs_cli::delegate_end(recorded, code);
    }
    conclude(
        code,
        (&text_of(out), &text_of(err)),
        json,
        (&mut std::io::stdout(), &mut std::io::stderr()),
    )
}

type Shared<T> = Arc<std::sync::Mutex<Option<T>>>;

struct CommandSeats<'a> {
    places: (&'a Layout, &'a Folders),
    ctx: &'a Context<'a>,
    base: &'a [String],
    asked: &'a Asked,
    stop: Arc<AtomicBool>,
    claimed: Shared<ClaudeTarget>,
    reported: Arc<AtomicBool>,
    last: Shared<Outcome>,
    said: (&'a mut Vec<u8>, &'a mut Vec<u8>),
}

impl claude_failover::Seats for CommandSeats<'_> {
    type Full = Failure;

    fn at_limit(&mut self) -> Option<ClaudeTarget> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner()).take();
        last.filter(claude_delegate::limit_hit)?;
        let mut claimed = self.claimed.lock().unwrap_or_else(|e| e.into_inner());
        claimed.take()
    }

    fn claim(&mut self, left: Duration) -> Result<ClaudeTarget, NoSeat<Failure>> {
        let socket = &self.places.0.socket;
        claude_delegate::choose(socket, None, self.asked, left).map_err(|failure| {
            if failure.reason == "limit_reached" {
                NoSeat::Full(failure)
            } else {
                NoSeat::Other
            }
        })
    }

    fn give_back(&mut self, unused: ClaudeTarget) {
        let layout = self.places.0;
        let mut outcome = Outcome::new(Tool::Claude);
        outcome.error = Some(claude_delegate::DID_NOT_RUN.to_string());
        claude_delegate::report_done(
            &layout.socket,
            &layout.data_dir,
            &unused,
            &outcome,
            &self.stop,
        );
    }

    fn run(&mut self, from: &ClaudeTarget, to: ClaudeTarget, left: Duration) -> i32 {
        let (layout, folders) = self.places;
        let _ = writeln!(
            std::io::stderr(),
            "{}",
            notchling_locale::delegate::claude_retried(&from.email, &to.email)
        );
        *self.claimed.lock().unwrap_or_else(|e| e.into_inner()) = Some(to.clone());
        self.reported.store(false, Ordering::SeqCst);
        let mut deps = claude_rerun_deps((layout, folders), self.stop.clone(), to);
        let socket = layout.socket.clone();
        let stopped = self.stop.clone();
        deps.claude_started = Some(Arc::new(move |target, pid| {
            claude_delegate::report_started(&socket, target, pid, &stopped)
        }));
        let socket = layout.socket.clone();
        let data_dir = layout.data_dir.clone();
        let reported = self.reported.clone();
        let last = self.last.clone();
        let stopped = self.stop.clone();
        deps.claude_done = Some(Arc::new(move |target, outcome| {
            reported.store(true, Ordering::SeqCst);
            *last.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome.clone());
            claude_delegate::report_done(&socket, &data_dir, target, outcome, &stopped)
        }));
        let (out, err) = &mut self.said;
        out.clear();
        err.clear();
        let retry = claude_delegate::retry_args(self.base, left);
        command::run(&retry, self.ctx, deps, *out, *err)
    }
}

fn checked(
    mut deps: notchling_engine::delegate::deps::Deps,
    socket: &Path,
) -> notchling_engine::delegate::deps::Deps {
    deps.end_checks = Some(crate::delegate_checks::end_checks(socket.to_path_buf()));
    deps.review_loop = Some(crate::delegate_checks::review_loop(socket.to_path_buf()));
    deps.escalated = Some(crate::delegate_status_cli::on_escalated(
        socket.to_path_buf(),
    ));
    deps
}

fn claude_rerun_deps(
    (layout, folders): (&Layout, &Folders),
    stop: Arc<AtomicBool>,
    to: ClaudeTarget,
) -> notchling_engine::delegate::deps::Deps {
    let mut deps = checked(real::deps(folders, stop), &layout.socket);
    let quota = quota_switch(layout, folders);
    deps.plans = Some(Plans::of(quota.clone()));
    deps.quota_switch = Some(quota);
    deps.claude_target = Some(to);
    deps
}

fn agy_rerun_deps(
    (layout, folders): (&Layout, &Folders),
    stop: Arc<AtomicBool>,
    last: &Arc<std::sync::Mutex<Option<notchling_engine::delegate::outcome::Outcome>>>,
    seat: &agy_delegate::Seat,
    places: &agy_delegate::Places<'_>,
) -> Result<notchling_engine::delegate::deps::Deps, Failure> {
    let quota = quota_switch(layout, folders);
    let mut fresh = real::deps(folders, stop);
    fresh.plans = Some(Plans::of(quota.clone()));
    let deps = agy_delegate::rerun_deps(fresh, quota, agy_seen(last), seat, places)?;
    Ok(checked(deps, &layout.socket))
}

fn agy_seen(
    last: &Arc<std::sync::Mutex<Option<notchling_engine::delegate::outcome::Outcome>>>,
) -> notchling_engine::delegate::deps::OutcomeSeen {
    let last = last.clone();
    Arc::new(move |outcome| {
        *last.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome.clone());
    })
}

fn text_of(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).into_owned()
}

fn outcome_of(printed: &str) -> Value {
    serde_json::from_str(printed.trim()).unwrap_or_else(|_| json!({"ok": false}))
}

fn contract_object(text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(text.trim()) else {
        return false;
    };
    value.get("error").is_some_and(|error| {
        error.get("exit").is_some_and(Value::is_i64)
            && error.get("code").is_some_and(Value::is_string)
    })
}

fn names_the_code(err: &str, code: i32) -> bool {
    err.trim_end()
        .lines()
        .next_back()
        .is_some_and(|line| line.ends_with(&format!(" ({})", contract::name_of(code))))
}

pub fn conclude(
    code: i32,
    (out, err): (&str, &str),
    json: bool,
    (to_out, to_err): (&mut dyn Write, &mut dyn Write),
) -> i32 {
    if code != contract::OK {
        if json && contract_object(out) {
            let _ = writeln!(to_out, "{}", out.trim());
            return code;
        }
        if !json && names_the_code(err, code) {
            let _ = write!(to_out, "{out}");
            let _ = write!(to_err, "{err}");
            return code;
        }
    }
    match code {
        contract::OK => {
            let _ = write!(to_out, "{out}");
            if !json {
                let _ = write!(to_err, "{err}");
            }
            code
        }
        contract::BAD_REQUEST => {
            let human = [err, out]
                .iter()
                .map(|text| text.trim())
                .find(|text| !text.is_empty())
                .unwrap_or_default();
            Failure::usage(human).emit(json, to_out, to_err)
        }
        contract::FAILED | contract::EXPIRED => {
            let failure = if code == contract::EXPIRED {
                Failure::new(contract::EXPIRED, "expired", "The job ran out of time.")
            } else {
                Failure::failed("The job failed.")
            };
            if json {
                let value = match serde_json::from_str::<Value>(out.trim()) {
                    Ok(outcome) => failure.to_value_with(outcome),
                    Err(_) => failure.to_value(),
                };
                let _ = writeln!(to_out, "{value}");
                return code;
            }
            let _ = write!(to_out, "{out}");
            let _ = write!(to_err, "{err}");
            failure.emit(false, to_out, to_err)
        }
        _ => Failure::failed("The job ended in a way Notchling doesn't know.")
            .emit(json, to_out, to_err),
    }
}

fn listing_failure(args: &[String]) -> Failure {
    if notchling_engine::delegate::role_models::wants_for(args) {
        Failure::failed("No model is picked for that role.")
    } else {
        Failure::failed("The models couldn't be listed.")
    }
}

fn listing(args: &[String], json: bool, deps: &notchling_engine::delegate::deps::Deps) -> i32 {
    let args: Vec<String> = args.iter().filter(|a| *a != "--json").cloned().collect();
    let mut out = Vec::new();
    let code = if json {
        command::models_listing_json(&args, deps, &mut out)
    } else {
        command::models_listing(&args, deps, &mut out)
    };
    let text = String::from_utf8_lossy(&out).trim().to_string();
    match code {
        contract::OK => {
            println!("{text}");
            code
        }
        contract::BAD_REQUEST => Failure::usage(text).report(json),
        _ => {
            let failure = listing_failure(&args).with_human(text.clone());
            if json {
                let value = match serde_json::from_str::<Value>(&text) {
                    Ok(listing) => failure.to_value_with(listing),
                    Err(_) => failure.to_value(),
                };
                println!("{value}");
                return failure.exit;
            }
            failure.report(false)
        }
    }
}

pub fn models(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let Some((layout, folders)) = setup(json) else {
        return contract::FAILED;
    };
    let mut deps = pool_deps(&layout, &folders, Arc::new(AtomicBool::new(false)));
    if notchling_engine::delegate::role_models::needs_the_caller(args, &deps) {
        deps.caller_tool = calling_tool(&layout, &folders);
    }
    listing(args, json, &deps)
}

fn calling_tool(
    layout: &Layout,
    folders: &Folders,
) -> Option<notchling_engine::delegate::options::Tool> {
    let agent_home = layout.agent_dir();
    let claude_roots = layout.roots();
    let caller = crate::caller_session::calling(&crate::caller_session::CallerRoots {
        claude: &claude_roots,
        codex_home: Some(&folders.codex_home),
        agy_root: Some(&folders.antigravity),
        agent_home: Some(&agent_home),
    })?;
    notchling_engine::delegate::target::of_catalog(caller.tool)
}

pub fn pool_deps(
    layout: &Layout,
    folders: &Folders,
    stop: Arc<AtomicBool>,
) -> notchling_engine::delegate::deps::Deps {
    let mut deps = real::deps(folders, stop);
    let socket = quota_switch(layout, folders);
    deps.quota_switch = Some(socket.clone());
    deps.pool = Some(socket);
    deps
}

pub(crate) fn quota_switch(layout: &Layout, folders: &Folders) -> Arc<SocketQuota> {
    Arc::new(SocketQuota {
        home: folders.home.clone(),
        socket: layout.socket.clone(),
        codex_scope: crate::delegate_quota_ops::codex_scope(&folders.codex_home),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn layout(fixture_root: Option<&str>) -> Layout {
        Layout::resolve(None, fixture_root.map(OsStr::new), || {
            Some((PathBuf::from("/home/me"), PathBuf::from("/data/Notchling")))
        })
        .unwrap()
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn settings_with(tag: &str, values: &[(&str, bool)]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nl-delegate-off-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        let mut store = Settings::open(&file).unwrap();
        for (key, on) in values {
            store.set(key, json!(on)).unwrap();
        }
        file
    }

    #[test]
    fn a_tool_that_is_off_is_refused_with_the_setting_to_turn_on() {
        let file = settings_with("refuse", &[("delegateCodex", false)]);
        let failure = off_refusal(&words(&["codex", "--json", "--", "hi"]), &file).unwrap();
        assert_eq!(failure.exit, contract::REFUSED);
        assert_eq!(failure.reason, "switch_off");
        assert_eq!(
            failure.message,
            "Codex is off for delegated work in Settings → Delegation."
        );
        let value = failure.to_value();
        assert_eq!(value["error"]["exit"], 4);
        assert_eq!(value["error"]["code"], "forbidden");
        let ask = &value["error"]["ask"];
        assert_eq!(ask["command"], "notchling settings set delegateCodex true");
        assert_eq!(ask["key"], "delegateCodex");
        assert!(failure.line().ends_with("(refused)"));
        assert!(off_refusal(&words(&["agy", "--", "hi"]), &file).is_none());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_tool_turned_back_on_or_never_turned_off_is_not_refused() {
        let file = settings_with("on", &[("delegateCodex", false), ("delegateCodex", true)]);
        assert!(off_refusal(&words(&["codex", "--", "hi"]), &file).is_none());
        let none = settings_with("default", &[]);
        for tool in ["codex", "agy", "antigravity"] {
            assert!(off_refusal(&words(&[tool, "--", "hi"]), &none).is_none());
        }
        assert!(off_refusal(&words(&["unknown", "--", "hi"]), &none).is_none());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
        let _ = std::fs::remove_dir_all(none.parent().unwrap());
    }

    #[test]
    fn a_job_that_ran_before_no_account_was_left_keeps_its_outcome_beside_the_refusal() {
        let mut full = Failure::new(contract::REFUSED, "limit_reached", "Every account is out.");
        full.resets_at = Some(7_000.0);
        let said = |printed: &str| full.to_value_with(outcome_of(printed));
        let kept = said("{\"ok\": false, \"session\": \"s1\"}\n");
        assert_eq!(kept["error"]["reason"], "limit_reached");
        assert_eq!(kept["error"]["resetsAt"], 7_000.0);
        assert_eq!(kept["result"]["session"], "s1");
        assert_eq!(said("no JSON")["result"], json!({"ok": false}));
    }

    #[test]
    fn a_failed_role_lookup_says_no_model_is_picked() {
        for args in [
            words(&["--for", "review-final"]),
            words(&["--for=review-final"]),
        ] {
            assert_eq!(
                listing_failure(&args).message,
                "No model is picked for that role."
            );
        }
    }

    #[test]
    fn any_other_listing_failure_does_not_blame_a_role() {
        for args in [words(&[]), words(&["codex"]), words(&["agy"])] {
            let failure = listing_failure(&args);
            assert_eq!(failure.exit, contract::FAILED);
            assert_eq!(failure.message, "The models couldn't be listed.");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_real_folders_are_the_users_own() {
        let f = folders(&layout(None), Path::new("/home/me"), "/bin".into(), None);
        assert_eq!(f.home, Path::new("/home/me"));
        assert_eq!(f.codex_home, Path::new("/home/me/.codex"));
        assert_eq!(f.antigravity, Path::new("/home/me/.gemini/antigravity-cli"));
        assert_eq!(f.claude_json, Path::new("/home/me/.claude.json"));
        assert!(f.network, "on unless the settings say off");
        assert!(f.continue_after_network);
        let custom = folders(
            &layout(None),
            Path::new("/home/me"),
            String::new(),
            Some(OsStr::new("/elsewhere/codex")),
        );
        assert_eq!(custom.codex_home, Path::new("/elsewhere/codex"));
    }

    #[test]
    fn a_fixture_root_stands_in_for_the_data_but_not_for_the_tools() {
        let f = folders(
            &layout(Some("/tmp/nl-root")),
            Path::new("/home/me"),
            "/bin".into(),
            None,
        );
        assert_eq!(
            f.home,
            Path::new("/home/me"),
            "the tools are found in the real home"
        );
        assert_eq!(f.codex_home, Path::new("/tmp/nl-root/codex"));
        assert_eq!(
            f.antigravity,
            Path::new("/tmp/nl-root/gemini/antigravity-cli")
        );
        assert_eq!(
            f.claude_json,
            Path::new("/tmp/nl-root/.claude.json"),
            "a fixture never reads the real Claude state"
        );
    }

    #[test]
    fn an_agy_rerun_after_a_failover_keeps_the_checks_and_the_review() {
        let layout = layout(Some("/tmp/nl-root"));
        let f = folders(&layout, Path::new("/home/me"), "/bin".into(), None);
        let places = agy_delegate::Places {
            real_home: &f.home,
            agy_dir: &f.antigravity,
            cargo_home: None,
        };
        let last = Arc::new(std::sync::Mutex::new(None));
        let Ok(deps) = agy_rerun_deps(
            (&layout, &f),
            Arc::new(AtomicBool::new(false)),
            &last,
            &agy_delegate::Seat::Active {
                id: None,
                email: String::new(),
            },
            &places,
        ) else {
            panic!("the rerun deps were refused");
        };
        assert!(deps.end_checks.is_some());
        assert!(deps.review_loop.is_some());
        assert!(deps.pool.is_none());
        assert!(deps.plans.is_some_and(|plans| plans.account.is_none()));
        let to = ClaudeTarget {
            account: "acc-2".into(),
            email: "two@example.com".into(),
            masked: false,
            config_dir: None,
            job: "job-1".into(),
            reason: None,
        };
        let deps = claude_rerun_deps((&layout, &f), Arc::default(), to);
        assert!(deps.plans.is_some() && deps.claude_target.is_some());
        assert!(deps.end_checks.is_some() && deps.quota_switch.is_some());
    }

    #[test]
    fn the_network_switches_follow_their_settings() {
        let dir = std::env::temp_dir().join(format!("nl-delegate-cli-{}", std::process::id()));
        let data = dir.join("notchling");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(
            data.join("settings.json"),
            r#"{"version":1,"values":{"codexNetwork":false,"continueAfterNetworkLoss":false}}"#,
        )
        .unwrap();
        let root = dir.to_string_lossy().into_owned();
        let f = folders(&layout(Some(&root)), Path::new("/h"), String::new(), None);
        assert!(!f.network);
        assert!(!f.continue_after_network);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_signal_stops_once_and_the_flag_can_be_cleared() {
        let stop = Arc::new(AtomicBool::new(false));
        stop_on_signals(stop.clone());
        // SAFETY: raising a signal whose handler only stores to an atomic.
        unsafe {
            libc::raise(libc::SIGINT);
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !stop.load(Ordering::SeqCst) {
            assert!(
                std::time::Instant::now() < deadline,
                "the signal never arrived"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        stop.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !stop.load(Ordering::SeqCst),
            "the flag came back after it was cleared"
        );
    }
}
