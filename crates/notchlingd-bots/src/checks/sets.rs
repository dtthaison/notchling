use crate::checks_ops::{folder_path, ChecksOps};
use crate::checks_projects::project_root;
use notchling_engine::delegate::build_target;
use notchling_local_api::{ApiError, Caller, ClientKind, ErrorCode};
use notchling_work::checks::approvals::{Approval, Approvals, SetState};
use notchling_work::checks::config::{self, Loaded, ResolvedSet};
use notchling_work::checks::last_runs::{LastRun, LastRuns};
use notchling_work::checks::runner::{run_set_until, sandbox_available, RunPlan};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub const DEFAULT_SET: &str = "fast";

pub(crate) type RunEnv = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub const REVIEW_SINCE_ENV: &str = "NOTCHLING_REVIEW_SINCE";
pub const REVIEW_NOT_BY_ENV: &str = notchling_engine::delegate::review_loop::NOT_BY_ENV;

pub fn review_env(args: &Value, name: &str) -> Option<String> {
    let (key, long, ok): (&str, usize, fn(char) -> bool) = match name {
        REVIEW_SINCE_ENV => ("since", 64, |c| c.is_ascii_hexdigit()),
        REVIEW_NOT_BY_ENV => ("notBy", 200, |c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ',')
        }),
        _ => return std::env::var(name).ok(),
    };
    let text = args.get(key)?.as_str()?;
    (!text.is_empty() && text.len() <= long && text.chars().all(ok)).then(|| text.to_string())
}

pub const HOME_SECRETS: &[&str] = &[
    ".ssh",
    ".aws",
    ".netrc",
    ".config/gh",
    ".gnupg",
    ".docker/config.json",
    ".kube",
    ".claude.json",
    ".claude",
    ".codex",
    ".gemini",
    "Library/Keychains",
];

pub const NO_SANDBOX: &str =
    "Checks run only inside a sandbox, and this machine has none. Nothing ran.";

pub struct Sets {
    approvals: Option<Approvals>,
    temp_root: PathBuf,
    pub(crate) deny: Vec<PathBuf>,
    pub(crate) sandbox: AtomicBool,
    runs: Option<LastRuns>,
    last: Mutex<BTreeMap<(String, String), LastRun>>,
    running: Mutex<BTreeSet<String>>,
    pub(crate) home: Option<PathBuf>,
    pub(crate) env: OnceLock<RunEnv>,
}

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

impl Sets {
    pub fn new(data_dir: Option<&Path>, socket: Option<&Path>, home: Option<&Path>) -> Sets {
        let mut deny: Vec<PathBuf> = data_dir
            .into_iter()
            .chain(socket)
            .map(Path::to_path_buf)
            .collect();
        if let Some(home) = home {
            deny.extend(HOME_SECRETS.iter().map(|rel| home.join(rel)));
        }
        Sets {
            approvals: data_dir.map(Approvals::new),
            runs: data_dir.map(LastRuns::new),
            temp_root: std::env::temp_dir().join("notchling-checks"),
            deny,
            sandbox: AtomicBool::new(sandbox_available()),
            last: Mutex::new(BTreeMap::new()),
            running: Mutex::new(BTreeSet::new()),
            home: home.map(Path::to_path_buf),
            env: OnceLock::new(),
        }
    }

    fn approvals(&self) -> Result<&Approvals, ApiError> {
        self.approvals
            .as_ref()
            .ok_or_else(|| ApiError::internal("checks has no data folder"))
    }

    pub(crate) fn approvals_ref(&self) -> Option<&Approvals> {
        self.approvals.as_ref()
    }

    pub(crate) fn last_run(&self, project: &str, set: &str) -> Option<LastRun> {
        let held = self
            .last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(project.to_string(), set.to_string()))
            .cloned();
        held.or_else(|| self.runs.as_ref().and_then(|r| r.get(project, set)))
    }

    pub(crate) fn keep_run(&self, project: &str, set: &str, run: LastRun) -> Option<String> {
        let key = (project.to_string(), set.to_string());
        let error = match &self.runs {
            Some(runs) => match runs.put(project, set, run.clone()) {
                Ok(()) => {
                    self.last
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&key);
                    return None;
                }
                Err(e) => Some(e),
            },
            None => None,
        };
        self.last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, run);
        error
    }
}

struct RunningGuard<'a> {
    sets: &'a Sets,
    project: String,
}

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        self.sets
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.project);
    }
}

pub(crate) fn required_path(args: &Value, op: &str) -> Result<PathBuf, ApiError> {
    required_folder(args, op).map(|folder| project_root(&folder))
}

pub(crate) fn required_folder(args: &Value, op: &str) -> Result<PathBuf, ApiError> {
    folder_path(args)?.ok_or_else(|| {
        ApiError::bad_request(format!(
            "{op} takes {{\"path\": an absolute project folder}}"
        ))
    })
}

pub(crate) fn set_name(args: &Value) -> Result<String, ApiError> {
    match args.get("set") {
        None | Some(Value::Null) => Ok(DEFAULT_SET.to_string()),
        Some(Value::String(s)) if !s.is_empty() && s.len() <= 64 => Ok(s.clone()),
        Some(_) => Err(ApiError::bad_request("set must be a set name")),
    }
}

pub(crate) fn find<'a>(
    loaded: &'a Loaded,
    name: &str,
) -> Result<(&'a ResolvedSet, &'a str), ApiError> {
    if let Some(error) = &loaded.error {
        return Err(
            ApiError::bad_request(format!("{}: {error}", config::CONFIG_PATH))
                .with_data(json!({"reason": "bad_config"})),
        );
    }
    if loaded.file.is_none() {
        return Err(
            ApiError::bad_request(format!("this project has no {}", config::CONFIG_PATH))
                .with_data(json!({"reason": "no_config"})),
        );
    }
    for entry in &loaded.sets {
        match entry {
            Ok((set, hash)) if set.name == name => return Ok((set, hash.as_str())),
            Err((n, e)) if n == name => {
                return Err(
                    ApiError::bad_request(e.clone()).with_data(json!({"reason": "bad_config"}))
                )
            }
            _ => {}
        }
    }
    Err(ApiError::bad_request(format!("no set named {name}"))
        .with_data(json!({"reason": "no_set"})))
}

fn how_to_approve(name: &str, lane: bool, again: &str) -> String {
    if lane {
        format!("Ask from this worktree: notchling checks request-approval --set {name}")
    } else {
        format!("Approve it{again} in Settings > Checks.")
    }
}

pub(crate) fn state_of(approved: Option<&Approval>, hash: &str) -> &'static str {
    SetState::of(approved, hash).as_str()
}

pub(crate) fn files_of(set: &ResolvedSet) -> Value {
    let mut files = vec![json!({"path": config::CONFIG_PATH})];
    files.extend(
        set.scripts
            .iter()
            .map(|(path, sha)| json!({"path": path, "sha256": sha})),
    );
    Value::Array(files)
}

fn answerer(caller: &Caller) -> &'static str {
    match caller.client {
        ClientKind::Node => "node",
        _ => "mac",
    }
}

impl ChecksOps {
    pub(crate) fn config_op(&self, args: &Value) -> Result<Value, ApiError> {
        let root = required_folder(args, "checks.config.get")?;
        let project = project_root(&root).display().to_string();
        let reuse = self.reusable(&root);
        let (loaded, scope) = self.nightly.configuration(&root);
        let approvals = self.sets.approvals()?;
        let sets: Vec<Value> = loaded
            .sets
            .iter()
            .map(|entry| match entry {
                Ok((set, hash)) => {
                    let approved = approvals.get(&project, &set.name, hash);
                    let mut row = json!({
                        "name": set.name,
                        "hash": hash,
                        "state": state_of(approved.as_ref(), hash),
                        "budgetSeconds": set.budget_seconds,
                        "network": set.network,
                        "loopback": set.loopback,
                        "env": set.env_pass,
                        "writes": set.writes,
                        "scripts": set.scripts,
                        "steps": set.steps,
                        "files": files_of(set),
                    });
                    if !set.ci.is_empty() {
                        row["ci"] = json!(set.ci);
                    }
                    if set.name == "nightly" {
                        if let Some(scope) = &scope {
                            row["organization"] = json!(scope.org);
                            row["repo"] = json!(scope.repo);
                        }
                    }
                    if let Some(a) = approved {
                        row["approvedHash"] = json!(a.hash);
                        row["approvedAt"] = json!(a.at);
                        row["approvedBy"] = json!(a.by);
                        if let Some(from) = a.from {
                            row["approvedFrom"] = json!(from);
                        }
                    }
                    if let Some(r) = reuse.iter().find(|r| r.set == set.name && r.hash == *hash) {
                        row["wouldReuseFrom"] = json!(r.from.project);
                    }
                    if let Some(last) = self.sets.last_run(&project, &set.name) {
                        row["lastRun"] = json!(last);
                    }
                    row
                }
                Err((name, error)) => json!({"name": name, "error": error, "state": "invalid"}),
            })
            .collect();
        let mut reply = json!({
            "project": project,
            "file": config::CONFIG_PATH,
            "found": loaded.file.is_some() || loaded.error.is_some(),
            "sandbox": self.sets.sandbox.load(Ordering::Relaxed),
            "sets": sets,
        });
        if loaded.file.is_none() && loaded.error.is_none() {
            let draft_info = match notchling_work::checks::files::probe_under(
                &root,
                config::CONFIG_PATH,
                256 * 1024,
            ) {
                notchling_work::checks::files::Probe::Missing => {
                    match notchling_work::checks::draft::draft_dir(&root) {
                        Ok(d) => json!({
                            "canSetup": true,
                            "file": config::CONFIG_PATH,
                            "stackHash": d.stack_hash,
                            "steps": d.steps,
                        }),
                        Err(e) => json!({"canSetup": false, "reason": e.reason}),
                    }
                }
                notchling_work::checks::files::Probe::Refused(why) => {
                    json!({"canSetup": false, "reason": format!("{} {why}", config::CONFIG_PATH)})
                }
                notchling_work::checks::files::Probe::Folder => {
                    json!({"canSetup": false, "reason": format!("{} is a folder", config::CONFIG_PATH)})
                }
                notchling_work::checks::files::Probe::File(_) => {
                    json!({"canSetup": false, "reason": "file exists"})
                }
            };
            reply["draft"] = draft_info;
        }
        if let Some(error) = loaded.error {
            reply["error"] = json!(error);
        }
        if let Some(file) = loaded.file {
            reply["unknown"] = json!(file.unknown);
            if let Some(problem) = file.ci_error {
                reply["ciError"] = json!(problem);
            }
        }
        Ok(reply)
    }

    pub(crate) fn approve_op(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let root = required_folder(args, "checks.config.approve")?;
        let name = set_name(args)?;
        let Some(want) = args.get("hash").and_then(Value::as_str) else {
            return Err(ApiError::bad_request(
                "checks.config.approve takes the hash shown with the set",
            ));
        };
        let project = project_root(&root).display().to_string();
        let (loaded, _) = self.nightly.configuration(&root);
        let (_, hash) = find(&loaded, &name)?;
        if hash != want {
            return Err(
                ApiError::bad_request("The set changed since it was shown. Look again.")
                    .with_data(json!({"reason": "stale", "hash": hash})),
            );
        }
        let approval = Approval {
            project,
            set: name,
            hash: hash.to_string(),
            by: answerer(caller).to_string(),
            at: self.now_iso(),
            from: None,
        };
        self.sets
            .approvals()?
            .put(approval.clone())
            .map_err(ApiError::internal)?;
        Ok(json!({"approved": approval}))
    }

    pub(crate) fn run_op(&self, args: &Value) -> Result<Value, ApiError> {
        self.run_op_until(args, &|| false, &|| {}, false, None)
    }

    pub(crate) fn run_op_until(
        &self,
        args: &Value,
        cancel: &dyn Fn() -> bool,
        watch: &dyn Fn(),
        warm: bool,
        session: Option<&str>,
    ) -> Result<Value, ApiError> {
        let given = required_folder(args, "checks.run")?;
        let name = set_name(args)?;
        let main = project_root(&given);
        let project = main.display().to_string();
        if name == "nightly" {
            return Err(ApiError::bad_request("use_nightly_run_now"));
        }
        let root = worktree_of(args, &given)?;
        let loaded = config::load(&root);
        let (set, hash) = find(&loaded, &name)?;
        let mut approved = self.sets.approvals()?.get(&project, &name, hash);
        if state_of(approved.as_ref(), hash) != "approved" && !self.inherit(&main).is_empty() {
            approved = self.sets.approvals()?.get(&project, &name, hash);
        }
        let lane = root != main;
        match state_of(approved.as_ref(), hash) {
            "approved" => {}
            "changed" => {
                return Err(ApiError::new(
                    ErrorCode::NeedsApproval,
                    format!(
                        "The {name} set changed since it was approved. {}",
                        how_to_approve(&name, lane, " again")
                    ),
                )
                .with_data(json!({"reason": "hash_changed", "set": name, "hash": hash})))
            }
            _ => {
                return Err(ApiError::new(
                    ErrorCode::NeedsApproval,
                    format!(
                        "The {name} set isn't approved on this Mac. {}",
                        how_to_approve(&name, lane, "")
                    ),
                )
                .with_data(json!({"reason": "not_approved", "set": name, "hash": hash})))
            }
        }
        if !self.sets.sandbox.load(Ordering::Relaxed) {
            return Err(ApiError::new(ErrorCode::Forbidden, NO_SANDBOX).with_reason("no_sandbox"));
        }
        let running_at = root.display().to_string();
        if !self
            .sets
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(running_at.clone())
        {
            return Err(
                ApiError::new(ErrorCode::Unavailable, "Checks are already running here.")
                    .with_data(json!({"reason": "busy"})),
            );
        }
        let _guard = RunningGuard {
            sets: &self.sets,
            project: running_at,
        };
        let _permit = if self.heavy_set(set, &root) {
            Some(self.cargo_permit(&root, cancel, session)?)
        } else {
            None
        };
        let id = format!(
            "{}-{}",
            std::process::id(),
            RUN_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let temp = self.sets.temp_root.join(&id);
        std::fs::create_dir_all(&temp).map_err(|e| ApiError::internal(e.to_string()))?;
        let env = |name: &str| match self.sets.env.get() {
            Some(given) => given(name),
            None => review_env(args, name),
        };
        let mut plan = RunPlan::new(root.clone(), temp.clone());
        plan.home = env("HOME").map(PathBuf::from);
        plan.deny = self.sets.deny.clone();
        plan.build = job_build(
            &build_target::shared_root(),
            &root,
            args.get("jobFolder").and_then(Value::as_str),
        );
        let at = self.now_iso();
        let still_approved = || -> Result<(), String> {
            let now = config::load(&root);
            match find(&now, &name) {
                Ok((_, h)) if h == hash => Ok(()),
                _ => Err(format!(
                    "The {name} set or a file it runs changed since it was approved. {}",
                    how_to_approve(&name, lane, " again")
                )),
            }
        };
        if warm {
            self.warm_note(&project, notchling_work::checks::warm::Event::Started);
        }
        let _ = self.sets.approvals()?.used(&project, &name, hash);
        let result = run_set_until(set, &plan, &env, &still_approved, &|| {
            watch();
            cancel()
        });
        let _ = std::fs::remove_dir_all(&temp);
        if cancel() {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "The run was stopped by a newer edit.",
            )
            .with_data(json!({"reason": "busy", "cancelled": true})));
        }
        let run = json!({"at": at, "hash": hash, "result": result});
        let mut reply = json!({"run": run});
        if let Some(error) = self
            .sets
            .keep_run(&project, &name, LastRun::of(&at, hash, &result))
        {
            reply["saveError"] = json!(error);
        }
        if result.verdict == notchling_work::checks::runner::Verdict::Pass
            && self.maybe_activate_pending_gate(&project, &name, hash)
        {
            reply["gateActivated"] = json!(true);
        }
        Ok(reply)
    }
}

fn same_place(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

pub(crate) fn worktree_of(args: &Value, main: &Path) -> Result<PathBuf, ApiError> {
    let Some(path) = args.get("in").and_then(Value::as_str) else {
        return Ok(main.to_path_buf());
    };
    let path = PathBuf::from(path);
    let main_of_main = crate::delegate_checks::main_project(main);
    let belongs = path.is_absolute()
        && crate::delegate_checks::main_project(&path).is_some_and(|m| {
            same_place(&m, main) || main_of_main.as_ref().is_some_and(|mm| same_place(&m, mm))
        });
    if !belongs {
        return Err(ApiError::bad_request(
            "checks.run takes `in` only for a worktree of `path`",
        ));
    }
    Ok(path)
}

pub(crate) fn job_build(shared: &Path, root: &Path, given: Option<&str>) -> Option<PathBuf> {
    let folder = std::fs::canonicalize(given?).ok()?;
    let root = std::fs::canonicalize(root).ok()?;
    if !folder.starts_with(&root) || !own_folder(shared) {
        return None;
    }
    let shared = std::fs::canonicalize(shared).ok()?;
    build_target::dir_in(&shared, &folder).filter(|dir| own_folder(dir))
}

#[cfg(unix)]
fn own_folder(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let mine = std::env::var_os("HOME")
        .and_then(|home| std::fs::metadata(home).ok())
        .map(|home| home.uid());
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && Some(m.uid()) == mine)
}

#[cfg(not(unix))]
fn own_folder(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
}

#[cfg(test)]
#[path = "sets_tests.rs"]
mod checks_sets_tests;
