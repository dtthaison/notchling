use crate::bots_build_ports::{BuildFailure, BuildItem, CheckRequest, Checks, ChecksResult};
use crate::bots_recipe::CancelToken;
use crate::bots_verify::ReproRequest;
use crate::bots_verify_repro::{test_name, Place, ReproRemote, TestRun, DEADLINE};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::machines::runner::Runner;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_work::bots::check_job::MAX_FIRST_JOB;
use notchling_work::bots::marks::{Mark, MarkKind};
use notchling_work::bots::placement::Machine;
use notchling_work::bots::proof::{
    CheckKind, CheckLock, CheckResult, CheckTest, CheckV1, TestKind,
};
use notchling_work::bots::BotStore;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

const AUTHOR: &str = "Notchling Verifier";
const AUTHOR_ADDRESS: &str = "verifier@notchling.invalid";

pub type Organizations = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
pub type Machines = Arc<dyn Fn(&str) -> Vec<Machine> + Send + Sync>;

pub struct ClusterRemote {
    store: Arc<BotStore>,
    checks: Arc<dyn Checks>,
    organization_of: Organizations,
    machines: Machines,
    runner: Arc<dyn Runner>,
    logs: Logs,
    gate: super::real::GitGate,
}

pub const OUTSIDE: (&str, &str) = (
    "That machine is not in this project's organization.",
    "machine_outside",
);
pub const UNMARKED: (&str, &str) = (
    "That machine is not marked for checks. Mark it first with notchling bot mark <machine> checks on.",
    "machine_unmarked",
);

pub fn project_organization(store: &BotStore, project: &str) -> String {
    store
        .list_instances(Some(project), None)
        .unwrap_or_default()
        .into_iter()
        .map(|instance| instance.organization)
        .find(|organization| !organization.is_empty())
        .unwrap_or_else(|| PERSONAL_ID.to_string())
}

pub fn organization_from_bots(store: Arc<BotStore>) -> Organizations {
    Arc::new(move |project| Some(project_organization(&store, project)))
}

pub fn machine_refusal(
    status: &Value,
    marks: &[Mark],
    machine: &str,
) -> Option<(&'static str, &'static str)> {
    let member = status["members"]
        .as_array()
        .and_then(|members| members.iter().find(|m| m["id"] == json!(machine)));
    let Some(member) = member else {
        return Some(OUTSIDE);
    };
    let marked = marks
        .iter()
        .any(|mark| mark.node == machine && mark.kind == MarkKind::Checks);
    if !marked {
        return Some(UNMARKED);
    }
    let sandbox = member["sandbox"].as_u64().unwrap_or(0);
    (sandbox < u64::from(super::MIN_SANDBOX)).then_some(REMOTE_OFF)
}

pub const REMOTE_OFF: (&str, &str) = (
    "remote_reproduction_off",
    "Reproduction runs only on this Mac for now.",
);

pub fn package_of(dir: &Path, file: &str) -> Option<String> {
    let mut at = dir.join(file);
    while at.pop() && at.starts_with(dir) {
        let Ok(text) = std::fs::read_to_string(at.join("Cargo.toml")) else {
            continue;
        };
        return package_name(&text);
    }
    None
}

pub fn package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        let Some(rest) = line.strip_prefix("name") else {
            continue;
        };
        if !in_package {
            continue;
        }
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        return (!value.is_empty()).then(|| value.to_string());
    }
    None
}

pub type Logs = Arc<dyn Fn(&[String], &str) -> Option<String> + Send + Sync>;

pub fn no_logs() -> Logs {
    Arc::new(|_, _| None)
}

pub fn evidence_of(test: &str, package: &str, result: &str, log: &str) -> Option<String> {
    let value: Value = serde_json::from_str(log).ok()?;
    let field = |name: &str| value.get(name).and_then(Value::as_str);
    (field("test") == Some(test)
        && field("package") == Some(package)
        && field("kind") == Some("cargo")
        && field("step") == Some(CheckKind::ReproMain.as_str())
        && field("result") == Some(result))
    .then(|| field("output").unwrap_or_default().to_string())
}

fn source_of(dir: &Path, test: &str, files: &[String]) -> String {
    let named = format!("{test}.rs");
    files
        .iter()
        .find(|file| Path::new(file).file_name() == Some(named.as_ref()))
        .and_then(|file| std::fs::read_to_string(dir.join(file)).ok())
        .unwrap_or_default()
}

pub fn outcome_of(
    (test, source): (&str, &str),
    package: &str,
    machine: &str,
    result: Result<ChecksResult, BuildFailure>,
    logs: &Logs,
) -> Option<(TestRun, String)> {
    let (result, node, outputs) = match result {
        Ok(ChecksResult::Completed {
            result,
            node,
            outputs,
        }) => (result, node, outputs),
        Ok(ChecksResult::Lost | ChecksResult::NoMachine | ChecksResult::Short(_)) => return None,
        Err(_) => return Some((TestRun::Broken, machine.to_string())),
    };
    let Some(step) = result
        .steps
        .iter()
        .find(|step| step.name == CheckKind::ReproMain.as_str())
    else {
        return Some((TestRun::Broken, node));
    };
    let evidence = |status: &str| {
        logs(&outputs, &step.log).and_then(|log| evidence_of(test, package, status, &log))
    };
    let outcome = match step.result {
        CheckResult::Fail => match evidence("fail") {
            Some(output) => {
                let tail = super::failure_evidence(test, &output);
                super::past_set_up(test, source, &output, TestRun::Failed { tail })
            }
            None => TestRun::Broken,
        },
        CheckResult::Pass if evidence("pass").is_some() => TestRun::Passed,
        CheckResult::Timeout => TestRun::TimedOut,
        CheckResult::Pass | CheckResult::Skip => TestRun::Broken,
    };
    Some((outcome, node))
}

impl ClusterRemote {
    pub fn new(
        store: Arc<BotStore>,
        checks: Arc<dyn Checks>,
        organization_of: Organizations,
        machines: Machines,
        runner: Arc<dyn Runner>,
    ) -> ClusterRemote {
        ClusterRemote {
            store,
            checks,
            organization_of,
            machines,
            runner,
            logs: no_logs(),
            gate: super::real::GitGate::default(),
        }
    }

    pub fn with_logs(mut self, logs: Logs) -> ClusterRemote {
        self.logs = logs;
        self
    }

    fn marked(&self, organization: &str, machine: &str) -> bool {
        self.store
            .marks(organization)
            .unwrap_or_default()
            .iter()
            .any(|mark| mark.node == machine && mark.kind == MarkKind::Checks)
    }

    fn line(&self, dir: &Path, args: &[&str]) -> Option<String> {
        if !self.gate.allows(self.runner.as_ref()) {
            return None;
        }
        let argv = super::real::guarded(self.runner.as_ref(), dir, args)?;
        let ran = self.runner.run(&super::real::call(argv));
        (ran.code == 0).then(|| ran.out.trim().to_string())
    }

    fn commit(
        &self,
        dir: &Path,
        request: &ReproRequest,
        files: &[String],
    ) -> Option<(String, String)> {
        let mut add = vec!["add", "--"];
        add.extend(files.iter().map(String::as_str));
        self.line(dir, &add)?;
        let name = format!("user.name={AUTHOR}");
        let address = format!("user.email={AUTHOR_ADDRESS}");
        let message = format!("Reproduce issue {}", request.number);
        self.line(
            dir,
            &[
                "-c",
                &name,
                "-c",
                &address,
                "commit",
                "--no-verify",
                "-q",
                "-m",
                &message,
            ],
        )?;
        let fix = format!("No fix for issue {}", request.number);
        self.line(
            dir,
            &[
                "-c",
                &name,
                "-c",
                &address,
                "commit",
                "--allow-empty",
                "--no-verify",
                "-q",
                "-m",
                &fix,
            ],
        )?;
        let sha = self.line(dir, &["rev-parse", "HEAD"])?;
        let base = self.line(dir, &["rev-parse", "HEAD~2"])?;
        Some((sha, base))
    }

    pub fn manifest(
        organization: &str,
        request: &ReproRequest,
        package: &str,
        sha: &str,
        base: &str,
    ) -> CheckV1 {
        let identity = serde_json::json!([organization, request.project, request.number, sha]);
        let digest = sha256_hex(identity.to_string().as_bytes());
        CheckV1 {
            job: digest[..MAX_FIRST_JOB].to_string(),
            sha: sha.to_string(),
            base: base.to_string(),
            kinds: vec![CheckKind::ReproMain],
            test: Some(CheckTest {
                kind: TestKind::Cargo,
                package: package.to_string(),
                filter: test_name(request.number),
            }),
            timeout_s: DEADLINE.as_secs(),
            lock: CheckLock {
                cargo: None,
                r#pub: None,
            },
        }
    }
}

impl ReproRemote for ClusterRemote {
    fn place(&self, machine: &str, request: &ReproRequest) -> Place {
        let Some(organization) = (self.organization_of)(&request.project) else {
            return Place::Outside;
        };
        if !self.marked(&organization, machine) {
            return Place::Outside;
        }
        let online = (self.machines)(&organization)
            .iter()
            .any(|m| m.id == machine && m.online && m.worker);
        if online {
            Place::Machine
        } else {
            Place::Offline
        }
    }

    fn run(
        &self,
        machine: &str,
        dir: &Path,
        request: &ReproRequest,
        files: &[String],
        cancel: &CancelToken,
    ) -> Option<(TestRun, String)> {
        if cancel.is_cancelled() {
            return None;
        }
        let organization = (self.organization_of)(&request.project)?;
        let package = files.iter().find_map(|file| package_of(dir, file))?;
        let (sha, base) = self.commit(dir, request, files)?;
        let manifest = Self::manifest(&organization, request, &package, &sha, &base);
        let item = BuildItem {
            organization,
            project: request.project.clone(),
            item: format!("verify-{}", request.number),
            run: None,
        };
        let test = test_name(request.number);
        let source = source_of(dir, &test, files);
        outcome_of(
            (&test, &source),
            &package,
            machine,
            self.checks.check_until(
                CheckRequest {
                    item,
                    repo: request.repo.clone(),
                    clone: dir.to_path_buf(),
                    attempt: 1,
                    manifest,
                    only: Some(machine.to_string()),
                },
                cancel,
            ),
            &self.logs,
        )
    }
}

#[cfg(test)]
#[path = "verify_repro_remote_tests.rs"]
mod tests;
