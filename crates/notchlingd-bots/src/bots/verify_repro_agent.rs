use super::real::install_test;
use crate::agent_vault::DaemonVault;
use crate::bots_recipe::CancelToken;
use crate::bots_verify::ReproError;
use crate::bots_verify_repro::ReproWriter;
use notchling_agent::cli::{self, Deps};
use notchling_agent::defaults::Defaults;
use notchling_agent::endpoints::{Registry, FILE};
use notchling_agent::secrets::MapEnv;
use notchling_engine::delegate::switches;
use notchling_engine::delegate::target::keeps_tools_off;
use notchling_engine::providers::http_stream::HttpStream;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const TOOL: &str = "agent";
const WATCH_EVERY: Duration = Duration::from_secs(1);
const MAX_TURNS: &str = "4";
const CONTEXT: &str = "32768";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub endpoint: String,
    pub model: String,
}

pub fn pick_of(data_dir: &Path) -> Option<Pick> {
    let endpoint = Defaults::read(data_dir).endpoint?;
    let registry = Registry::load(&data_dir.join(FILE)).ok()?;
    let row = registry.get(&endpoint)?;
    let model = row
        .models
        .first()
        .cloned()
        .or_else(|| row.probe.as_ref().and_then(|p| p.model.clone()))
        .filter(|m| !m.trim().is_empty())?;
    Some(Pick {
        endpoint: row.name.clone(),
        model,
    })
}

pub fn agent_args(
    pick: &Pick,
    folder: &Path,
    home: &Path,
    brief: &str,
    budget: Duration,
) -> Vec<String> {
    [
        folder.to_string_lossy().as_ref(),
        "-p",
        brief,
        "--endpoint",
        &pick.endpoint,
        "--model",
        &pick.model,
        "--tools",
        "off",
        "--mode",
        "plan",
        "--no-mcp",
        "--no-instructions",
        "--no-shared-skills",
        "--isolated",
        "--context",
        CONTEXT,
        "--max-turns",
        MAX_TURNS,
        "--timeout",
        &budget.as_secs().max(1).to_string(),
        "--home",
        home.to_string_lossy().as_ref(),
        "--json",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

pub trait AgentRun: Send + Sync {
    fn run(&self, args: &[String], private: &Path, cancel: Arc<AtomicBool>) -> (i32, String);
}

pub struct InProcess {
    data_dir: PathBuf,
    socket: PathBuf,
    http: Arc<dyn HttpStream>,
}

impl InProcess {
    pub fn new(data_dir: PathBuf, socket: PathBuf, http: Arc<dyn HttpStream>) -> InProcess {
        InProcess {
            data_dir,
            socket,
            http,
        }
    }
}

impl AgentRun for InProcess {
    fn run(&self, args: &[String], private: &Path, cancel: Arc<AtomicBool>) -> (i32, String) {
        let env = BTreeMap::from([
            ("HOME".to_string(), private.to_string_lossy().into_owned()),
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        ]);
        let mut deps = Deps {
            env: Box::new(MapEnv(env)),
            http: self.http.clone(),
            cancel,
            default_home: private.join("agent"),
            retry: None,
            terminal: None,
            interactive: false,
            vault: Some(Arc::new(DaemonVault {
                socket: Some(self.socket.clone()),
            })),
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = cli::run_with_paths(
            args,
            &mut deps,
            &mut out,
            &mut err,
            Some((&self.data_dir, &self.socket)),
        );
        (code, String::from_utf8_lossy(&out).into_owned())
    }
}

pub struct AgentWriter {
    data_dir: PathBuf,
    run: Arc<dyn AgentRun>,
}

impl AgentWriter {
    pub fn new(data_dir: PathBuf, run: Arc<dyn AgentRun>) -> AgentWriter {
        AgentWriter { data_dir, run }
    }

    fn pick(&self) -> Option<Pick> {
        let settings = self.data_dir.join("settings.json");
        if switches::agent_is_off(Some(&settings)) {
            return None;
        }
        pick_of(&self.data_dir)
    }
}

pub fn reply_of(out: &str) -> Result<String, ReproError> {
    let line = out
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .ok_or(ReproError::Failed)?;
    let value: serde_json::Value = serde_json::from_str(line).map_err(|_| ReproError::Failed)?;
    let clean = value.get("stop").and_then(|v| v.as_str()) == Some("done")
        && value.get("error").is_none()
        && value.get("denied").and_then(|v| v.as_u64()) == Some(0);
    let text = value
        .get("text")
        .and_then(|v| v.as_str())
        .filter(|_| clean)
        .ok_or(ReproError::Failed)?;
    Ok(unfenced(text).to_string())
}

fn unfenced(text: &str) -> &str {
    let text = text.trim();
    let Some(rest) = text.strip_prefix("```") else {
        return text;
    };
    let rest = rest.split_once('\n').map_or("", |(_, body)| body);
    rest.trim_end().strip_suffix("```").unwrap_or(rest).trim()
}

impl ReproWriter for AgentWriter {
    fn enforced(&self) -> bool {
        keeps_tools_off(TOOL) && self.pick().is_some()
    }

    fn write(
        &self,
        dir: &Path,
        test: &str,
        brief: &str,
        budget: Duration,
        cancel: &CancelToken,
    ) -> Result<(), ReproError> {
        let Some(pick) = self.pick() else {
            return Err(ReproError::Unavailable);
        };
        let private = tempfile::tempdir().map_err(|_| ReproError::Failed)?;
        let empty = private.path().join("empty");
        let home = private.path().join("agent");
        std::fs::create_dir(&empty).map_err(|_| ReproError::Failed)?;
        std::fs::create_dir(&home).map_err(|_| ReproError::Failed)?;
        let started = Instant::now();
        let stop = Arc::new(AtomicBool::new(false));
        let done = AtomicBool::new(false);
        let over = AtomicBool::new(false);
        let args = agent_args(&pick, &empty, &home, brief, budget);
        let (code, out) = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::SeqCst) {
                    if cancel.wait(WATCH_EVERY) {
                        stop.store(true, Ordering::SeqCst);
                        break;
                    }
                    if started.elapsed() >= budget {
                        over.store(true, Ordering::SeqCst);
                        stop.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            });
            let ran = self.run.run(&args, private.path(), stop.clone());
            done.store(true, Ordering::SeqCst);
            ran
        });
        if cancel.is_cancelled() {
            return Err(ReproError::Cancelled);
        }
        if over.load(Ordering::SeqCst) || code != 0 {
            return Err(ReproError::Failed);
        }
        install_test(dir, test, &reply_of(&out)?)
    }
}

#[cfg(test)]
#[path = "verify_repro_agent_tests.rs"]
mod tests;
