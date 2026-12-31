use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notchling_engine::bridge::net::crypto::{base64_decode, sha256_hex};
use notchling_engine::control::{Command, Launcher};
use notchling_local_api::ApiError;
use notchling_work::bots::check_job::{
    out_name, runner_command, sha, BUNDLE_FILE, MAX_FILE, RESULT_FILE,
};
use notchling_work::bots::check_rows::CheckKey;
use notchling_work::bots::marks::MarkKind;
use notchling_work::bots::outputs::{Extra, NewOutput, OutputStore, Trust};
use notchling_work::bots::placement::{place, Machine};
use notchling_work::bots::proof::{
    CheckKind, CheckLock, CheckResult, CheckStep, CheckV1, ResultV1,
};
use notchling_work::bots::BotStore;
use serde_json::{json, Value};

use crate::bots_build_ports::{BuildFailure, CheckRequest, Checks, ChecksResult};
use crate::bots_checks_node::{
    NODE_CHECK_START, NODE_CHECK_STATUS, NODE_CHECK_STOP, NODE_CHECK_TOOLS,
};
use crate::bots_marks_ops::machines_of;
use crate::bots_recipe::CancelToken;

pub(crate) const BOT: &str = "builder";
pub(crate) const LOG_KIND: &str = "check_log";
const STATUS_FAILURES: u32 = 3;
const FILES_PER_CALL: usize = 8;
pub(crate) const WAIT_GRACE_S: u64 = 60;
const STOP_WAIT_S: u64 = 60;
const HOLD_GRACE_MS: i64 = 60_000;
const ZERO_SHA: &str = "0000000000000000000000000000000000000000";

pub trait Fleet: Send + Sync {
    fn status(&self) -> Value;
    fn call(&self, node: &str, op: &str, args: Value) -> Result<Value, ApiError>;
    fn push(&self, node: &str, transfer: &str, file: &Path) -> Result<(), ApiError>;
}

pub struct ClusterFleet {
    node: Arc<crate::cluster_node::ClusterNode>,
    peers: Arc<crate::cluster_workspace_send::NodePeers>,
    registry: notchling_engine::machines::registry::RegistryFiles,
}

impl ClusterFleet {
    pub fn new(
        node: Arc<crate::cluster_node::ClusterNode>,
        peers: Arc<crate::cluster_workspace_send::NodePeers>,
        registry: notchling_engine::machines::registry::RegistryFiles,
    ) -> Self {
        Self {
            node,
            peers,
            registry,
        }
    }

    fn id(node: &str) -> Result<notchling_cluster::id::NodeId, ApiError> {
        notchling_cluster::id::NodeId::parse(node)
            .ok_or_else(|| ApiError::bad_request("bad node").with_reason("bad_node"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unmatched {
    Excluded,
    Inferred,
}

pub(crate) fn organized(
    mut status: Value,
    machines: &[notchling_engine::machines::registry::Machine],
    unmatched: Unmatched,
) -> Value {
    let Some(members) = status["members"].as_array_mut() else {
        return status;
    };
    let found: Vec<Option<String>> = members
        .iter()
        .map(|member| {
            let mut matches = machines.iter().filter(|m| member["name"] == m.name);
            match (matches.next(), matches.next()) {
                (Some(machine), None) => Some(machine.organization_id().to_string()),
                _ => None,
            }
        })
        .collect();
    let whole = match unmatched {
        Unmatched::Excluded => None,
        Unmatched::Inferred => {
            let owners: std::collections::BTreeSet<&str> =
                found.iter().flatten().map(String::as_str).collect();
            match owners.len() {
                0 => Some(notchling_engine::organizations::PERSONAL_ID.to_string()),
                1 => owners.first().map(|o| o.to_string()),
                _ => None,
            }
        }
    };
    for (member, own) in members.iter_mut().zip(found) {
        member["organization"] = match (&whole, own) {
            (Some(whole), _) => json!(whole),
            (None, Some(own)) => json!(own),
            (None, None) => Value::Null,
        };
    }
    status
}

pub(crate) fn of_organization(mut status: Value, organization: &str) -> Value {
    if let Some(members) = status["members"].as_array_mut() {
        members.retain(|m| match m.get("organization") {
            None => organization == notchling_engine::organizations::PERSONAL_ID,
            Some(Value::String(owner)) => owner == organization,
            Some(_) => false,
        });
    }
    status
}

impl Fleet for ClusterFleet {
    fn status(&self) -> Value {
        organized(
            self.node.status(),
            &self.registry.all(),
            Unmatched::Excluded,
        )
    }

    fn call(&self, node: &str, op: &str, args: Value) -> Result<Value, ApiError> {
        use crate::cluster_workspace_send::Peers;
        self.peers.call(&Self::id(node)?, op, args)
    }

    fn push(&self, node: &str, transfer: &str, file: &Path) -> Result<(), ApiError> {
        crate::cluster_workspace_send::push_blob(
            self.peers.as_ref(),
            &Self::id(node)?,
            transfer,
            file,
            Instant::now() + Duration::from_secs(600),
        )
    }
}

pub trait Bundler: Send + Sync {
    fn locks(&self, clone: &Path, sha: &str) -> Result<CheckLock, &'static str>;

    fn bundle(
        &self,
        clone: &Path,
        sha: &str,
        base: &str,
        job: &str,
        dest: &Path,
    ) -> Result<(), &'static str>;
}

pub struct GitBundler {
    launcher: Arc<dyn Launcher>,
    scratch: PathBuf,
}

impl GitBundler {
    pub fn new(launcher: Arc<dyn Launcher>, scratch: PathBuf) -> Self {
        Self { launcher, scratch }
    }

    fn git(&self, dir: &Path, args: &[&str]) -> Option<String> {
        let dir = dir.to_str()?;
        let mut argv = vec!["git", "-C", dir, "-c", "core.hooksPath=/dev/null"];
        argv.extend_from_slice(args);
        let out = self
            .launcher
            .run(
                &Command::new(&argv).with_env("GIT_NO_LAZY_FETCH", Some("1")),
                Duration::from_secs(120),
            )
            .ok()?;
        (out.code == 0).then_some(out.output)
    }
}

impl Bundler for GitBundler {
    fn locks(&self, clone: &Path, sha: &str) -> Result<CheckLock, &'static str> {
        let git_dir = self
            .git(clone, &["rev-parse", "--absolute-git-dir"])
            .ok_or("head_missing")?;
        let scratch = tempfile::tempdir().map_err(|_| "scratch_failed")?;
        let digest =
            |path| self.lockfile_hash(clone, sha, path, git_dir.trim_end(), scratch.path());
        Ok(CheckLock {
            cargo: digest("Cargo.lock")?,
            r#pub: digest("apps/flutter/pubspec.lock")?,
        })
    }

    fn bundle(
        &self,
        clone: &Path,
        sha: &str,
        base: &str,
        job: &str,
        dest: &Path,
    ) -> Result<(), &'static str> {
        for object in [sha, base] {
            let spec = format!("{object}^{{commit}}");
            self.git(clone, &["cat-file", "-e", &spec])
                .ok_or("head_missing")?;
        }
        let objects = self
            .git(
                clone,
                &[
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-path",
                    "objects",
                ],
            )
            .ok_or("bundle_failed")?;
        let work = self.scratch.join(format!("{job}.bundle-work"));
        let _ = std::fs::remove_dir_all(&work);
        let made = self.make(&work, objects.trim(), sha, base, dest);
        let _ = std::fs::remove_dir_all(&work);
        made.then_some(()).ok_or("bundle_failed")
    }
}

impl GitBundler {
    fn lockfile_hash(
        &self,
        clone: &Path,
        revision: &str,
        path: &str,
        git_dir: &str,
        scratch: &Path,
    ) -> Result<Option<String>, &'static str> {
        let entry = self
            .git(clone, &["ls-tree", revision, "--", path])
            .ok_or("head_missing")?;
        if entry.is_empty() {
            return Ok(None);
        }
        let (meta, _) = entry.split_once('\t').ok_or("bad_manifest")?;
        let object = meta
            .strip_prefix("100644 blob ")
            .or_else(|| meta.strip_prefix("100755 blob "))
            .filter(|object| sha(object))
            .ok_or("bad_manifest")?;
        let file = self
            .git(scratch, &["--git-dir", git_dir, "unpack-file", object])
            .ok_or("head_missing")?;
        let name = file.trim_end();
        if !name
            .strip_prefix(".merge_file_")
            .is_some_and(notchling_engine::text::safe_name)
        {
            return Err("bundle_failed");
        }
        crate::cluster_workspace::hash_file(&scratch.join(name))
            .map(Some)
            .map_err(|_| "bundle_failed")
    }

    fn make(&self, work: &Path, objects: &str, sha: &str, base: &str, dest: &Path) -> bool {
        let (Some(text), Some(target)) = (work.to_str(), dest.to_str()) else {
            return false;
        };
        let Some(parent) = work.parent() else {
            return false;
        };
        std::fs::create_dir_all(parent).is_ok()
            && self.git(parent, &["init", "-q", "--bare", text]).is_some()
            && std::fs::write(work.join("objects/info/alternates"), format!("{objects}\n")).is_ok()
            && self
                .git(work, &["update-ref", "refs/heads/notchling-head", sha])
                .is_some()
            && self
                .git(work, &["update-ref", "refs/heads/notchling-base", base])
                .is_some()
            && self
                .git(
                    work,
                    &[
                        "bundle",
                        "create",
                        target,
                        "notchling-head",
                        "notchling-base",
                    ],
                )
                .is_some()
    }
}

pub struct NodeChecks {
    store: Arc<BotStore>,
    fleet: Arc<dyn Fleet>,
    outputs: Arc<OutputStore>,
    bundler: Arc<dyn Bundler>,
    scratch: PathBuf,
    poll: Duration,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
}

pub(crate) fn failure(reason: &'static str) -> BuildFailure {
    BuildFailure { reason }
}

const EXCUSED: &str = "passed_excused";

fn state_of(result: CheckResult) -> &'static str {
    match result {
        CheckResult::Pass => "passed",
        CheckResult::Timeout => "timeout",
        _ => "failed",
    }
}

pub(crate) fn logs_of(result: &ResultV1) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for step in &result.steps {
        if out_name(&step.log) && !names.contains(&step.log) {
            names.push(step.log.clone());
        }
    }
    names
}

pub(crate) struct Kept<'a> {
    pub store: &'a BotStore,
    pub outputs: &'a OutputStore,
    pub now: i64,
}

impl Kept<'_> {
    pub fn log(
        &self,
        request: &CheckRequest,
        name: &str,
        bytes: &[u8],
        check_id: Option<&str>,
    ) -> Result<String, &'static str> {
        let item = &request.item;
        let new = NewOutput {
            kind: LOG_KIND,
            mime: "text/plain",
            run: item.run.as_deref().unwrap_or(&item.item),
            item: Some(&item.item),
            bot: BOT,
            project: &item.project,
            trust: Trust::Bot,
            created_ms: self.now,
        };
        let extra = Extra {
            trigger: None,
            name: Some(name),
            step: None,
            check_id,
            generated: false,
        };
        let text = String::from_utf8_lossy(bytes);
        let saved = self.outputs.save(self.store, &new, &extra, text.as_bytes());
        saved.map(|row| row.id()).map_err(|_| "save_failed")
    }

    pub fn logs(
        &self,
        request: &CheckRequest,
        manifest: &CheckV1,
        result: &ResultV1,
        logs: Vec<(String, Vec<u8>)>,
    ) -> Result<Vec<String>, &'static str> {
        let item = &request.item;
        let mut ids = Vec::new();
        for (name, bytes) in logs {
            let check_id = result
                .steps
                .iter()
                .find(|step| step.log == name)
                .filter(|step| manifest.kinds.iter().any(|k| k.as_str() == step.name))
                .map(|step| {
                    format!(
                        "{}:{}:{}:{}",
                        item.item, manifest.sha, step.name, request.attempt
                    )
                });
            ids.push(self.log(request, &name, &bytes, check_id.as_deref())?);
        }
        Ok(ids)
    }
}

pub(crate) fn keep_result(
    store: &BotStore,
    key: CheckKey<'_>,
    job: &str,
    result: &ResultV1,
    ids: &[String],
    now: i64,
) -> Result<(), BuildFailure> {
    let pass = |kind: CheckKind| {
        result
            .steps
            .iter()
            .find(|s| s.name == kind.as_str())
            .map_or("failed", |s| match state_of(s.result) {
                "passed" if !s.excused.is_empty() => EXCUSED,
                state => state,
            })
    };
    store
        .finish_checks(key, job, pass, &result.steps, ids, now)
        .map_err(|_| failure("store_failed"))
}

enum Waited {
    Done,
    Timeout,
    Failed,
    Lost,
    Unconfirmed,
}

impl NodeChecks {
    pub fn new(
        store: Arc<BotStore>,
        fleet: Arc<dyn Fleet>,
        outputs: Arc<OutputStore>,
        bundler: Arc<dyn Bundler>,
        scratch: PathBuf,
        now: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        Self {
            store,
            fleet,
            outputs,
            bundler,
            scratch,
            poll: Duration::from_secs(3),
            now,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_poll(mut self, poll: Duration) -> Self {
        self.poll = poll;
        self
    }

    pub(crate) fn fleet(&self) -> Arc<dyn Fleet> {
        self.fleet.clone()
    }

    pub(crate) fn status(&self, organization: &str) -> Value {
        of_organization(self.fleet.status(), organization)
    }

    pub fn machines(&self, organization: &str) -> Vec<Machine> {
        let marks = self.store.marks(organization).unwrap_or_default();
        machines_of(
            &self.status(organization),
            &marks,
            |node| {
                self.fleet
                    .call(node, NODE_CHECK_TOOLS, json!({}))
                    .ok()
                    .and_then(|reply| serde_json::from_value(reply["tools"].clone()).ok())
                    .unwrap_or_default()
            },
            |node| self.store.busy_checks(node, (self.now)()).unwrap_or(0),
        )
    }

    pub(crate) fn free_stopped_holds(&self) -> usize {
        let held = self.store.held_jobs((self.now)()).unwrap_or_default();
        held.iter()
            .filter(|(node, job)| {
                self.fleet
                    .call(node, NODE_CHECK_STATUS, json!({"job": job}))
                    .is_ok_and(|reply| {
                        matches!(
                            reply["state"].as_str(),
                            Some("stopped" | "done" | "failed" | "timeout")
                        )
                    })
            })
            .filter(|(node, job)| self.store.free_hold(node, job).unwrap_or(false))
            .count()
    }

    fn reserve(
        &self,
        key: CheckKey<'_>,
        job: &str,
        only: Option<&str>,
    ) -> Result<Option<String>, BuildFailure> {
        self.free_stopped_holds();
        let marks = self
            .store
            .marks(key.organization)
            .map_err(|_| failure("store_failed"))?;
        let mut machines = self.machines(key.organization);
        if let Some(only) = only {
            machines.retain(|machine| machine.id == only);
        }
        let mut tools = vec!["runner"];
        if key.kinds.contains(&CheckKind::Flutter) {
            tools.push("flutter");
        }
        while let Some(node) = place(MarkKind::Checks, &marks, &machines, &tools, None).node {
            if self
                .store
                .begin_checks(key, Some((&node, job)), (self.now)())
                .map_err(|_| failure("store_failed"))?
            {
                return Ok(Some(node));
            }
            machines.retain(|machine| machine.id != node);
        }
        self.store
            .begin_checks(key, None, (self.now)())
            .map_err(|_| failure("store_failed"))?;
        Ok(None)
    }

    fn wait(&self, node: &str, job: &str, timeout_s: u64, cancel: Option<&CancelToken>) -> Waited {
        let mut deadline = Instant::now() + Duration::from_secs(timeout_s + WAIT_GRACE_S);
        let mut failures = 0;
        let mut stop_sent = false;
        loop {
            if !stop_sent && cancel.is_some_and(CancelToken::is_cancelled) {
                if let Ok(reply) = self.fleet.call(node, NODE_CHECK_STOP, json!({"job": job})) {
                    stop_sent = true;
                    deadline = deadline.min(Instant::now() + Duration::from_secs(STOP_WAIT_S));
                    match reply["state"].as_str() {
                        Some("stopped") => return Waited::Lost,
                        Some("lost") => return Waited::Unconfirmed,
                        _ => {}
                    }
                }
            }
            match self
                .fleet
                .call(node, NODE_CHECK_STATUS, json!({"job": job}))
            {
                Ok(reply) => {
                    failures = 0;
                    match reply["state"].as_str() {
                        Some("done") => return Waited::Done,
                        Some("timeout") => return Waited::Timeout,
                        Some("failed") => return Waited::Failed,
                        Some("stopped") => return Waited::Lost,
                        Some("lost") if cancel.is_some_and(CancelToken::is_cancelled) => {
                            return Waited::Unconfirmed
                        }
                        Some("lost") => return Waited::Lost,
                        _ => {}
                    }
                }
                Err(_) => {
                    failures += 1;
                    if failures >= STATUS_FAILURES && !cancel.is_some_and(CancelToken::is_cancelled)
                    {
                        return Waited::Lost;
                    }
                }
            }
            if Instant::now() >= deadline {
                if cancel.is_some_and(CancelToken::is_cancelled) {
                    return Waited::Unconfirmed;
                }
                return Waited::Timeout;
            }
            if let Some(token) = cancel.filter(|t| !t.is_cancelled()) {
                token.wait(self.poll);
            } else {
                std::thread::sleep(self.poll);
            }
        }
    }

    fn pull(&self, node: &str, job: &str, entry: &Value) -> Result<Vec<u8>, &'static str> {
        let digest = entry["sha"]
            .as_str()
            .filter(|s| notchling_work::bots::check_job::hash(s, 64));
        let (Some(digest), Some(size)) = (digest, entry["size"].as_u64()) else {
            return Err("bad_files");
        };
        if size > MAX_FILE {
            return Err("file_too_big");
        }
        let mut bytes = Vec::new();
        while (bytes.len() as u64) < size {
            let reply = self
                .fleet
                .call(
                    node,
                    "cluster.job.files",
                    json!({"job": job, "sha": digest, "from": bytes.len()}),
                )
                .map_err(|_| "files_failed")?;
            let chunk = reply["data"]
                .as_str()
                .and_then(base64_decode)
                .ok_or("bad_files")?;
            if chunk.is_empty() || bytes.len() + chunk.len() > size as usize {
                return Err("bad_files");
            }
            bytes.extend_from_slice(&chunk);
        }
        if sha256_hex(&bytes) != digest {
            return Err("hash_mismatch");
        }
        Ok(bytes)
    }

    fn fetch(
        &self,
        node: &str,
        job: &str,
        names: &[String],
    ) -> Result<Vec<(String, Vec<u8>)>, &'static str> {
        let mut out = Vec::new();
        for names in names.chunks(FILES_PER_CALL) {
            let paths: Vec<String> = names.iter().map(|name| format!("out/{name}")).collect();
            let reply = self
                .fleet
                .call(
                    node,
                    "cluster.job.files",
                    json!({"job": job, "paths": paths}),
                )
                .map_err(|_| "files_failed")?;
            let files = reply["files"].as_array().ok_or("bad_files")?;
            if files.len() != names.len() {
                return Err("bad_files");
            }
            for (name, entry) in names.iter().zip(files) {
                if entry["path"] != json!(format!("out/{name}")) {
                    return Err("bad_files");
                }
                out.push((name.clone(), self.pull(node, job, entry)?));
            }
        }
        Ok(out)
    }

    fn bring_home(
        &self,
        request: &CheckRequest,
        manifest: &CheckV1,
        node: &str,
        job: &str,
    ) -> Result<(ResultV1, Vec<String>), &'static str> {
        let mut first = self.fetch(node, job, &[RESULT_FILE.to_string()])?;
        let (_, bytes) = first.pop().ok_or("bad_files")?;
        let result: ResultV1 = serde_json::from_slice(&bytes).map_err(|_| "bad_result")?;
        result.validate_for(manifest).map_err(|_| "bad_result")?;
        let logs = self.fetch(node, job, &logs_of(&result))?;
        let ids = Kept {
            store: &self.store,
            outputs: &self.outputs,
            now: (self.now)(),
        }
        .logs(request, manifest, &result, logs)?;
        Ok((result, ids))
    }

    fn stage(
        &self,
        request: &CheckRequest,
        node: &str,
        manifest: &CheckV1,
    ) -> Result<(), BuildFailure> {
        let mut manifest = manifest.clone();
        manifest.lock = self
            .bundler
            .locks(&request.clone, &manifest.sha)
            .map_err(failure)?;
        std::fs::create_dir_all(&self.scratch).map_err(|_| failure("scratch_failed"))?;
        let file = self.scratch.join(format!("{}.{BUNDLE_FILE}", manifest.job));
        let made = self.bundler.bundle(
            &request.clone,
            &manifest.sha,
            &manifest.base,
            &manifest.job,
            &file,
        );
        let pushed = made.map_err(failure).and_then(|()| {
            self.fleet
                .push(node, &manifest.job, &file)
                .map_err(|_| failure("push_failed"))
        });
        let _ = std::fs::remove_file(&file);
        pushed?;
        self.fleet
            .call(
                node,
                NODE_CHECK_START,
                json!({"manifest": manifest, "transfer": manifest.job}),
            )
            .map(|_| ())
            .map_err(|_| failure("start_failed"))
    }

    fn attempt(
        &self,
        request: &CheckRequest,
        manifest: &CheckV1,
        cancel: Option<&CancelToken>,
    ) -> Result<ChecksResult, BuildFailure> {
        let item = &request.item;
        let key = CheckKey {
            organization: &item.organization,
            project: &item.project,
            item: &item.item,
            run: item.run.as_deref(),
            sha: &manifest.sha,
            attempt: request.attempt,
            kinds: &manifest.kinds,
        };
        let Some(node) = self.reserve(key, &manifest.job, request.only.as_deref())? else {
            return Ok(ChecksResult::NoMachine);
        };
        let lost = |this: &Self| -> Result<ChecksResult, BuildFailure> {
            this.store
                .finish_checks(key, &manifest.job, |_| "lost", &[], &[], (this.now)())
                .map_err(|_| failure("store_failed"))?;
            let _ = this
                .fleet
                .call(&node, "workspace.remove", json!({"job": manifest.job}));
            Ok(ChecksResult::Lost)
        };
        if self.stage(request, &node, manifest).is_err() {
            return lost(self);
        }
        let _ = self
            .store
            .set_checks_running(&item.organization, &manifest.job);
        let waited = self.wait(&node, &manifest.job, manifest.timeout_s, cancel);
        if matches!(waited, Waited::Unconfirmed) {
            let now = (self.now)();
            let run_ms = i64::try_from(manifest.timeout_s)
                .unwrap_or(i64::MAX)
                .saturating_mul(1000);
            let _ = self.store.hold_checks(
                &node,
                &manifest.job,
                now,
                now.saturating_add(run_ms).saturating_add(HOLD_GRACE_MS),
            );
            let _ =
                self.store
                    .finish_checks(key, &manifest.job, |_| "lost", &[], &[], (self.now)());
            return Err(failure("worker_unconfirmed"));
        }
        if matches!(waited, Waited::Lost) || cancel.is_some_and(CancelToken::is_cancelled) {
            return lost(self);
        }
        let brought = if matches!(waited, Waited::Done) {
            self.bring_home(request, manifest, &node, &manifest.job)
        } else {
            Err("not_done")
        };
        let _ = self
            .fleet
            .call(&node, "workspace.remove", json!({"job": manifest.job}));
        match brought {
            Ok((result, ids)) => {
                keep_result(&self.store, key, &manifest.job, &result, &ids, (self.now)())?;
                Ok(ChecksResult::Completed {
                    node,
                    result,
                    outputs: ids,
                })
            }
            Err(reason) => {
                let state = if matches!(waited, Waited::Timeout) {
                    "timeout"
                } else {
                    "failed"
                };
                self.store
                    .finish_checks(key, &manifest.job, |_| state, &[], &[], (self.now)())
                    .map_err(|_| failure("store_failed"))?;
                Err(failure(match waited {
                    Waited::Timeout => "check_timeout",
                    Waited::Failed => "runner_failed",
                    _ => reason_of(reason),
                }))
            }
        }
    }

    pub(crate) fn probe(&self, organization: &str, node: &str) -> Result<Value, ApiError> {
        let manifest = CheckV1 {
            job: format!(
                "probe-{}",
                sha256_hex(node.as_bytes()).get(..16).unwrap_or("0")
            ),
            sha: ZERO_SHA.into(),
            base: ZERO_SHA.into(),
            kinds: vec![CheckKind::SelfTest],
            test: None,
            timeout_s: crate::bots_checks_node::SELF_TEST_S,
            lock: CheckLock {
                cargo: None,
                r#pub: None,
            },
        };
        runner_command(&manifest).map_err(|r| ApiError::bad_request(r).with_reason(r))?;
        let marks = self.store.marks(organization).unwrap_or_default();
        if !self.status(organization)["members"]
            .as_array()
            .is_some_and(|members| members.iter().any(|m| m["id"] == node))
            || !marks
                .iter()
                .any(|m| m.node == node && m.kind == MarkKind::Checks)
        {
            return Err(
                ApiError::bad_request("That machine is not marked for checks.")
                    .with_reason("not_marked"),
            );
        }
        let _ = self
            .fleet
            .call(node, "workspace.remove", json!({"job": manifest.job}));
        self.fleet
            .call(node, NODE_CHECK_START, json!({"manifest": manifest}))
            .map_err(|e| e.with_reason("probe_failed"))?;
        let state = match self.wait(node, &manifest.job, manifest.timeout_s, None) {
            Waited::Done => "done",
            Waited::Timeout => "timeout",
            Waited::Failed => "failed",
            Waited::Lost | Waited::Unconfirmed => "lost",
        };
        let steps: Vec<CheckStep> = if state == "done" {
            self.fetch(node, &manifest.job, &[RESULT_FILE.to_string()])
                .ok()
                .and_then(|mut f| f.pop())
                .and_then(|(_, bytes)| serde_json::from_slice::<ResultV1>(&bytes).ok())
                .map(|r| r.steps)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let _ = self
            .fleet
            .call(node, "workspace.remove", json!({"job": manifest.job}));
        let passed = state == "done" && steps.iter().all(|s| s.result == CheckResult::Pass);
        Ok(json!({"node": node, "state": state, "passed": passed, "steps": steps}))
    }
}

fn reason_of(reason: &'static str) -> &'static str {
    match reason {
        "files_failed" | "bad_files" | "hash_mismatch" | "file_too_big" => "files_failed",
        "bad_result" => "bad_result",
        _ => "check_failed",
    }
}

impl NodeChecks {
    fn run_check(
        &self,
        request: CheckRequest,
        cancel: Option<&CancelToken>,
    ) -> Result<ChecksResult, BuildFailure> {
        request.manifest.validate_first().map_err(failure)?;
        let first = self.attempt(&request, &request.manifest, cancel)?;
        if !matches!(first, ChecksResult::Lost) || cancel.is_some_and(CancelToken::is_cancelled) {
            return Ok(first);
        }
        let mut again = request.manifest.clone();
        again.job = format!("{}-r", again.job);
        again.validate().map_err(failure)?;
        self.attempt(&request, &again, cancel)
    }
}

impl Checks for NodeChecks {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        self.run_check(request, None)
    }

    fn check_until(
        &self,
        request: CheckRequest,
        cancel: &CancelToken,
    ) -> Result<ChecksResult, BuildFailure> {
        self.run_check(request, Some(cancel))
    }
}

#[cfg(test)]
#[path = "checks_tests.rs"]
pub(crate) mod tests;
