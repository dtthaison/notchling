mod cards;
pub(crate) mod cli;
pub(crate) mod remote;
mod results;
mod store;
pub(crate) mod worker;

use crate::checks_ops::ChecksOps;
use crate::checks_sets::{find, required_path};
use notchling_engine::checks::config::{self, sha256_hex, Loaded, ResolvedSet};
use notchling_engine::checks::nightly::{self, Conditions, Machine, Window, SET};
use notchling_engine::checks::repo::repo_of;
use notchling_engine::cluster::jobs::job_id;
use notchling_engine::organizations::Organizations;
use notchling_engine::providers::http::HttpClient;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use store::{Run, Store};
use worker::Task;

pub(crate) struct Runtime {
    pub fleet: Arc<dyn remote::Fleet>,
    pub http: Arc<dyn HttpClient>,
    pub enabled: crate::checks_gate::Flag,
}

pub(crate) struct Nightly {
    store: Option<Store>,
    home: PathBuf,
    runtime: OnceLock<Runtime>,
    scheduling: AtomicBool,
}

#[derive(PartialEq, Eq)]
pub(crate) struct Scope {
    pub org: String,
    pub repo: String,
}

struct Scheduling<'a>(&'a AtomicBool);

impl Drop for Scheduling<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct Project {
    path: String,
    scope: Scope,
    set: ResolvedSet,
    hash: String,
    approval: String,
    window: Window,
}

fn error(reason: &'static str) -> ApiError {
    ApiError::new(ErrorCode::Unavailable, reason).with_reason(reason)
}

impl Nightly {
    pub fn new(data: Option<&Path>, home: Option<&Path>) -> Self {
        Self {
            store: data.map(Store::new),
            home: home.unwrap_or(Path::new("/")).to_owned(),
            runtime: OnceLock::new(),
            scheduling: AtomicBool::new(false),
        }
    }

    fn store(&self) -> Result<&Store, ApiError> {
        self.store.as_ref().ok_or_else(|| error("no_store"))
    }

    fn org(&self, root: &Path) -> Result<String, ApiError> {
        let view = Organizations::new(&self.store()?.data)
            .with_home(&self.home)
            .view();
        if view.is_closed() {
            return Err(error("organization_unavailable"));
        }
        let found = view.folder_here(root, &self.home);
        if !view.knows(&found.organization) {
            return Err(error("unknown_organization"));
        }
        Ok(found.organization)
    }

    fn org_name(&self, id: &str) -> String {
        let Ok(store) = self.store() else {
            return id.to_owned();
        };
        Organizations::new(&store.data)
            .with_home(&self.home)
            .view()
            .organizations()
            .iter()
            .find(|o| o.id == id)
            .map_or_else(|| id.to_owned(), |o| o.name.clone())
    }

    pub fn scope(&self, root: &Path) -> Result<Scope, ApiError> {
        Ok(Scope {
            org: self.org(root)?,
            repo: repo_of(root)
                .filter(|r| nightly::valid_repo(r))
                .ok_or_else(|| error("unknown_origin"))?,
        })
    }

    pub fn configuration(&self, root: &Path) -> (Loaded, Option<Scope>) {
        let mut loaded = config::load(root);
        let mut bound = None;
        for entry in &mut loaded.sets {
            let Ok((set, hash)) = entry else { continue };
            if set.name != SET {
                continue;
            }
            let Ok(scope) = self.scope(root) else {
                *entry = Err((SET.into(), "nightly_origin_or_organization".into()));
                continue;
            };
            if loaded.file.as_ref().is_some_and(|f| !f.vault.is_empty()) {
                *entry = Err((SET.into(), "nightly_vault_unavailable".into()));
                continue;
            }
            *hash = nightly::approval(hash, &scope.org, &scope.repo);
            bound = Some(scope);
        }
        (loaded, bound)
    }
}

impl ChecksOps {
    fn approved_nightly(&self, root: &Path) -> Result<Project, ApiError> {
        let path = root.display().to_string();
        let (loaded, scope) = self.nightly.configuration(root);
        let (set, approval) = find(&loaded, SET)?;
        let scope = scope.ok_or_else(|| error("unknown_origin"))?;
        let stored = self.sets.approvals_ref().and_then(|a| a.get(&path, SET));
        if !stored.is_some_and(|a| a.hash == approval) {
            return Err(ApiError::new(ErrorCode::NeedsApproval, "nightly_approval")
                .with_reason("nightly_approval"));
        }
        let window = self
            .nightly
            .store()?
            .window(&path, &scope.org)
            .map_err(ApiError::internal)?;
        Ok(Project {
            path,
            scope,
            set: set.clone(),
            hash: config::hash(set),
            approval: approval.into(),
            window,
        })
    }

    pub(crate) fn link_nightly(&self, runtime: Runtime) {
        if self.nightly.runtime.set(runtime).is_err() {
            return;
        }
        let weak = self.me.clone();
        let _ = std::thread::Builder::new()
            .name("checks-nightly".to_owned())
            .spawn(move || {
                while let Some(ops) = weak.upgrade() {
                    ops.nightly_tick();
                    drop(ops);
                    std::thread::park_timeout(Duration::from_secs(60));
                }
            });
    }

    fn nightly_tick(&self) {
        let Some(runtime) = self.nightly.runtime.get() else {
            return;
        };
        if !(runtime.enabled)() || !remote::primary(&runtime.fleet.status()) {
            return;
        }
        self.gather(runtime.fleet.as_ref());
        let now = (self.clock)();
        if let Some(local) = worker::local_ms(now) {
            self.morning(now, local);
        }
        let Some(approvals) = self.sets.approvals_ref() else {
            return;
        };
        for approval in approvals.all().into_iter().filter(|a| a.set == SET) {
            let root = Path::new(&approval.project);
            if root.canonicalize().as_deref().ok() != Some(root) {
                continue;
            }
            let _ = self.schedule(root, false);
        }
    }

    pub(crate) fn nightly_status(&self, args: &Value) -> Result<Value, ApiError> {
        let root = required_path(args, "checks.nightly.status")?;
        let org = self.nightly.org(&root)?;
        let path = root.display().to_string();
        let store = self.nightly.store()?;
        let window = store.window(&path, &org).map_err(ApiError::internal)?;
        let runs = store.recent(&path, &org).map_err(ApiError::internal)?;
        let runtime = self.nightly.runtime.get().filter(|rt| (rt.enabled)());
        let machines = runtime
            .map(|rt| remote::machines(rt.fleet.as_ref(), &org))
            .unwrap_or_default();
        Ok(
            json!({"project":path,"organization":org,"enabled":runtime.is_some(),
            "approved":self.approved_nightly(&root).is_ok(),"window":window.times(),
            "machines":machines,"runs":runs.iter().take(20).collect::<Vec<_>>()}),
        )
    }

    pub(crate) fn nightly_run(&self, args: &Value) -> Result<Value, ApiError> {
        let root = required_path(args, "checks.nightly.run_now")?;
        if !args
            .as_object()
            .is_some_and(|m| m.keys().all(|k| k == "path"))
        {
            return Err(ApiError::bad_request("nightly_path_only"));
        }
        self.schedule(&root, true)
    }

    fn schedule(&self, root: &Path, manual: bool) -> Result<Value, ApiError> {
        if self.nightly.scheduling.swap(true, Ordering::AcqRel) {
            return Err(error("busy"));
        }
        let _guard = Scheduling(&self.nightly.scheduling);
        let runtime = self
            .nightly
            .runtime
            .get()
            .filter(|rt| (rt.enabled)())
            .ok_or_else(|| error("cluster_off"))?;
        let project = self.approved_nightly(root)?;
        let fleet = runtime.fleet.as_ref();
        let machines = remote::machines(fleet, &project.scope.org);
        let recent = self
            .nightly
            .store()?
            .recent(&project.path, &project.scope.org)
            .map_err(ApiError::internal)?;
        let jobs = nightly::assignments(
            &project.set,
            &project.scope.org,
            &machines,
            project.window,
            manual,
            |i, day| {
                recent
                    .iter()
                    .any(|r| !r.manual && r.night == day && r.indices.contains(&i))
            },
        );
        if jobs.is_empty() {
            return Ok(json!({"jobs":[],"reason":"no_eligible_machine"}));
        }
        let pin = remote::resolve(runtime.http.as_ref(), &project.scope.repo)
            .ok_or_else(|| error("unverified_default_branch"))?;
        let mut sent = Vec::new();
        let mut refused = 0;
        for (index, indices) in jobs {
            let m = &machines[index];
            if !fleet.verify(&m.name, &m.node)
                || fleet.organization(&m.name).as_deref() != Some(&project.scope.org)
                || !(runtime.enabled)()
                || !self
                    .approved_nightly(root)
                    .is_ok_and(|p| p.approval == project.approval && p.window == project.window)
            {
                refused += 1;
                continue;
            }
            let task = Task {
                pin: pin.clone(),
                hash: project.hash.clone(),
                indices,
                window: project.window,
                manual,
                machine: m.name.clone(),
            };
            if let Some(job) = self.send_nightly(fleet, &project, m, &task)? {
                sent.push(job)
            } else {
                refused += 1;
            }
        }
        Ok(json!({"jobs":sent,"commit":pin.commit,"refused":refused}))
    }

    fn send_nightly(
        &self,
        fleet: &dyn remote::Fleet,
        p: &Project,
        m: &Machine,
        task: &Task,
    ) -> Result<Option<String>, ApiError> {
        let store = self.nightly.store()?;
        let now = (self.clock)();
        let night = p.window.night(m.conditions.local_ms);
        let key = format!(
            "nightly-{}",
            sha256_hex(
                json!([
                    p.path,
                    p.scope.org,
                    night,
                    m.node,
                    task.indices,
                    task.manual.then_some(now)
                ])
                .to_string()
                .as_bytes()
            )
        );
        let mut run = Run {
            job: job_id(&key),
            project: p.path.clone(),
            organization: p.scope.org.clone(),
            repo: p.scope.repo.clone(),
            set: SET.into(),
            trigger: SET.into(),
            commit: task.pin.commit.clone(),
            machine: m.name.clone(),
            node: m.node.clone(),
            hash: p.hash.clone(),
            indices: task.indices.clone(),
            steps: task
                .indices
                .iter()
                .map(|&i| p.set.steps[i].id.clone())
                .collect(),
            manual: task.manual,
            night,
            started_ms: now,
            finished_ms: None,
            state: "running".into(),
            result: None,
            findings: vec![],
        };
        if !store.reserve(&run).map_err(ApiError::internal)? {
            return Ok(None);
        }
        if !fleet
            .dispatch(&m.node, &key, task)
            .is_ok_and(|v| v["job"] == run.job)
        {
            run.state = "dispatch_failed".into();
            run.finished_ms = Some((self.clock)());
            store.finish(&run).map_err(ApiError::internal)?;
            return Ok(None);
        }
        Ok(Some(run.job))
    }
}

#[cfg(test)]
mod tests;
