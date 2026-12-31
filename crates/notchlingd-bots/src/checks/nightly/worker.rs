use crate::acting_ops::now_ms;
use crate::checks_sets::{find, Sets};
use crate::shell_jobs::{NightlyRuns, Reporter};
use notchling_cluster::{blob, JobState};
use notchling_engine::bridge::net::crypto::base64;
use notchling_local_api::ApiError;
use notchling_work::checks::config::{self, sha256_hex, ResolvedSet, Step};
use notchling_work::checks::files::{probe_under, DiskFiles, Files, Probe};
use notchling_work::checks::last_runs::LastRun;
use notchling_work::checks::ledger::DAY_MS;
use notchling_work::checks::nightly::{
    self, Conditions, Finding, Pin, Window, MAX_CRASH, MAX_CRASHES, SET,
};
use notchling_work::checks::runner::{self, RunPlan, RunResult, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) use crate::cluster_dispatch::NIGHTLY_WORKER as WORKER;
pub(super) const MAX_FINDINGS: usize = 512;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Task {
    pub pin: Pin,
    pub hash: String,
    pub indices: Vec<usize>,
    pub window: Window,
    pub manual: bool,
    pub machine: String,
}

#[derive(Default)]
struct Finished {
    summary: Value,
    crashes: BTreeMap<String, Vec<u8>>,
}

struct Entry {
    owner: String,
    start: i64,
    result: Option<Finished>,
}

#[derive(Default)]
pub struct Worker {
    jobs: Mutex<BTreeMap<String, Entry>>,
}

pub(super) fn local_ms(now: i64) -> Option<i64> {
    notchling_platform::clock::local_offset_secs(now as f64 / 1000.0).map(|secs| now + secs * 1000)
}

fn conditions() -> Option<Conditions> {
    let mut sampler = notchling_platform::load::LoadSampler::new();
    sampler.sample().ok()?;
    std::thread::sleep(Duration::from_millis(300));
    let load = sampler.sample().ok()?;
    let power = notchling_platform::power::state();
    Some(Conditions {
        local_ms: local_ms(now_ms())?,
        idle: load.cpu_pct < 20 && !power.thermal_serious,
        on_power: !power.on_battery && !power.low_power,
        os: std::env::consts::OS.to_owned(),
    })
}

fn refused() -> ApiError {
    ApiError::bad_request("nightly_unavailable")
}

impl Worker {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Entry>> {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        jobs.retain(|_, e| now_ms().saturating_sub(e.start) < DAY_MS);
        jobs
    }

    pub(crate) fn query(&self, owner: &str, args: &Value, busy: bool) -> Result<Value, ApiError> {
        let Some(job) = args.get("job") else {
            let mut state = conditions().ok_or_else(refused)?;
            state.idle &= !busy && self.lock().values().all(|e| e.result.is_some());
            return Ok(json!(state));
        };
        let job = job.as_str().ok_or_else(refused)?;
        let mut jobs = self.lock();
        let entry = jobs
            .get(job)
            .filter(|e| e.owner == owner)
            .ok_or_else(refused)?;
        let Some(result) = entry.result.as_ref() else {
            return Ok(json!({"state":"running"}));
        };
        if args["ack"] == true {
            jobs.remove(job);
            return Ok(json!({"removed":true}));
        }
        if let Some(hash) = args["crash"].as_str() {
            let bytes = result.crashes.get(hash).ok_or_else(refused)?;
            let start = args["offset"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| n <= bytes.len())
                .ok_or_else(refused)?;
            let end = (start + blob::CHUNK).min(bytes.len());
            return Ok(json!({"data":base64(&bytes[start..end]),"size":bytes.len()}));
        }
        Ok(result.summary.clone())
    }

    pub(crate) fn start(
        self: &Arc<Self>,
        owner: &str,
        args: &Value,
        data: PathBuf,
        reporter: Arc<dyn Reporter>,
    ) -> Result<Value, ApiError> {
        let job = args["job"]
            .as_str()
            .filter(|s| notchling_engine::text::safe_name(s))
            .ok_or_else(refused)?
            .to_owned();
        let task: Task = serde_json::from_value(args["nightly"].clone()).map_err(|_| refused())?;
        if !task.pin.valid()
            || task.indices.is_empty()
            || task.indices.len() > config::MAX_STEPS
            || task.hash.len() != 64
            || !conditions().is_some_and(|c| c.ready(task.window, task.manual))
        {
            return Err(refused());
        }
        {
            let mut jobs = self.lock();
            if jobs.len() >= 8
                || jobs.contains_key(&job)
                || jobs.values().any(|e| e.result.is_none())
            {
                return Err(refused());
            }
            jobs.insert(
                job.clone(),
                Entry {
                    owner: owner.to_owned(),
                    start: now_ms(),
                    result: None,
                },
            );
        }
        let worker = self.clone();
        let id = job.clone();
        std::thread::Builder::new()
            .name("nightly-check".into())
            .spawn(move || {
                let result = execute(&task, &data).unwrap_or_else(|reason| Finished {
                    summary: json!({"state":reason}),
                    ..Default::default()
                });
                let state = if result.summary["result"]["verdict"] == "pass" {
                    JobState::Done
                } else {
                    JobState::Failed
                };
                if let Some(entry) = worker.lock().get_mut(&id) {
                    entry.result = Some(result)
                }
                reporter.report(&id, state, None);
            })
            .map_err(|_| {
                self.lock().remove(&job);
                refused()
            })?;
        let session = format!("shell:{job}");
        Ok(json!({"id":session,"session":session,"job":job}))
    }
}

fn checkout(pin: &Pin, plan: &RunPlan) -> Option<()> {
    let commands = pin.checkout()?;
    let git = ResolvedSet {
        name: SET.into(),
        budget_seconds: 300,
        env_pass: [
            "PATH",
            "GIT_TERMINAL_PROMPT",
            "GIT_CONFIG_NOSYSTEM",
            "GIT_CONFIG_GLOBAL",
            "GIT_ALLOW_PROTOCOL",
        ]
        .map(String::from)
        .to_vec(),
        steps: commands
            .into_iter()
            .map(|args| {
                let mut run = vec![
                    "git".into(),
                    "-c".into(),
                    "http.followRedirects=false".into(),
                    "-c".into(),
                    "core.hooksPath=/dev/null".into(),
                ];
                run.extend(args);
                Step {
                    id: "git".into(),
                    run,
                    layer: None,
                    timeout_seconds: None,
                    machines: None,
                }
            })
            .collect(),
        network: true,
        loopback: false,
        writes: vec![],
        scripts: BTreeMap::new(),
        ci: BTreeMap::new(),
    };
    for index in 0..git.steps.len() {
        let step =
            runner::run_step(
                &git,
                index,
                plan,
                &[],
                Duration::from_secs(120),
                &|key| match key {
                    "PATH" => std::env::var("PATH").ok(),
                    "GIT_TERMINAL_PROMPT" => Some("0".into()),
                    "GIT_CONFIG_NOSYSTEM" => Some("1".into()),
                    "GIT_CONFIG_GLOBAL" => Some("/dev/null".into()),
                    "GIT_ALLOW_PROTOCOL" => Some("https".into()),
                    _ => None,
                },
            );
        if step.verdict != Verdict::Pass {
            return None;
        }
    }
    let head = std::fs::read_to_string(plan.project.join(".git/HEAD")).ok()?;
    (head.trim() == pin.commit).then_some(())
}

fn approved(root: &Path, task: &Task, os: &str) -> Option<ResolvedSet> {
    let loaded = config::load(root);
    if !loaded.file.as_ref()?.vault.is_empty() {
        return None;
    }
    let (set, hash) = find(&loaded, SET).ok()?;
    if hash != task.hash || task.indices.windows(2).any(|w| w[0] >= w[1]) {
        return None;
    }
    let mut selected = set.clone();
    selected.steps = task
        .indices
        .iter()
        .map(|&i| set.steps.get(i).cloned())
        .collect::<Option<_>>()?;
    selected
        .steps
        .iter()
        .all(|s| nightly::matches(s.machines.as_deref(), &task.machine, os))
        .then_some(selected)
}

fn execute(task: &Task, data: &Path) -> Result<Finished, &'static str> {
    let scratch = tempfile::tempdir().map_err(|_| "scratch")?;
    let mut plan = RunPlan {
        project: scratch.path().join("tree"),
        temp: scratch.path().join("tmp"),
        home: std::env::var_os("HOME").map(PathBuf::from),
        sandbox: false,
        deny: vec![],
        build: None,
        pids: crate::bots_verify_repro::real::programs(),
    };
    for path in [&plan.project, &plan.temp] {
        std::fs::create_dir(path).map_err(|_| "scratch")?;
    }
    plan.sandbox = runner::sandbox_available();
    isolation(plan.sandbox, plan.sandbox, true)?;
    checkout(&task.pin, &plan).ok_or("checkout_failed")?;
    let os = std::env::consts::OS;
    let mut set = approved(&plan.project, task, os).ok_or("hash_changed")?;
    isolation(plan.sandbox, plan.sandbox, set.network)?;
    plan.deny = Sets::new(Some(data), None, plan.home.as_deref()).deny;
    conditions()
        .filter(|c| c.ready(task.window, task.manual))
        .ok_or("not_ready")?;
    let deadline = budget(task, &mut set, now_ms(), offset)?;
    let result = runner::run_set(&set, &plan, &|key| std::env::var(key).ok(), &|| {
        if deadline.is_some_and(|end| now_ms() >= end) {
            return Err("outside_window".into());
        }
        if notchling_platform::power::state().on_battery {
            return Err("on_battery".into());
        }
        approved(&plan.project, task, os)
            .map(|_| ())
            .ok_or_else(|| "hash_changed".into())
    });
    Ok(collect(&plan.project, &task.hash, &result))
}

impl NightlyRuns for Worker {
    fn query(&self, owner: &str, args: &Value, busy: bool) -> Result<Value, ApiError> {
        Worker::query(self, owner, args, busy)
    }

    fn start(
        self: Arc<Self>,
        owner: &str,
        args: &Value,
        data: PathBuf,
        reporter: Arc<dyn Reporter>,
    ) -> Result<Value, ApiError> {
        Worker::start(&self, owner, args, data, reporter)
    }
}

pub(super) fn isolation(
    sandbox: bool,
    isolates_network: bool,
    network: bool,
) -> Result<(), &'static str> {
    if !sandbox {
        return Err("no_sandbox");
    }
    if !network && !isolates_network {
        return Err("no_network_isolation");
    }
    Ok(())
}

fn offset(utc_ms: i64) -> Option<i64> {
    notchling_platform::clock::local_offset_secs(utc_ms as f64 / 1000.0)
}

pub(super) fn budget(
    task: &Task,
    set: &mut ResolvedSet,
    now: i64,
    offset: impl Fn(i64) -> Option<i64>,
) -> Result<Option<i64>, &'static str> {
    if task.manual {
        return Ok(None);
    }
    let end = task
        .window
        .end_instant(now, offset)
        .ok_or("outside_window")?;
    let left = u64::try_from((end - now) / 1000).map_err(|_| "outside_window")?;
    set.budget_seconds = set.budget_seconds.min(left);
    Ok(Some(end))
}

fn collect(root: &Path, hash: &str, result: &RunResult) -> Finished {
    let mut findings = BTreeSet::new();
    let mut crashes = BTreeMap::new();
    if let Probe::File(bytes) = probe_under(root, "mutants.out/missed.txt", MAX_CRASH) {
        findings.extend(
            String::from_utf8_lossy(&bytes)
                .lines()
                .filter_map(nightly::mutant)
                .take(MAX_FINDINGS),
        );
    }
    for step in &result.steps {
        findings.extend(
            step.output
                .lines()
                .filter(|l| l.trim_start().starts_with("MISSED "))
                .filter_map(nightly::mutant)
                .take(MAX_FINDINGS - findings.len()),
        );
    }
    for path in DiskFiles::new(root).list().paths {
        if crashes.len() >= MAX_CRASHES || findings.len() >= MAX_FINDINGS {
            break;
        }
        let Some((target, file)) = path
            .strip_prefix("fuzz/artifacts/")
            .and_then(|p| p.split_once('/'))
        else {
            continue;
        };
        if !nightly::identifier(target) || !file.starts_with("crash-") || !nightly::identifier(file)
        {
            continue;
        }
        let Probe::File(bytes) = probe_under(root, &path, MAX_CRASH) else {
            continue;
        };
        let digest = sha256_hex(&bytes);
        let finding = Finding::Fuzz {
            target: target.into(),
            hash: digest.clone(),
        };
        if finding.print().is_some() {
            crashes.insert(digest, bytes);
            findings.insert(finding);
        }
    }
    let summary =
        json!({"state":"finished","result":LastRun::of("",hash,result),"findings":findings});
    Finished { summary, crashes }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
