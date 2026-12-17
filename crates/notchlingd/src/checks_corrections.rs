use crate::checks_mistakes::{ledger_key, root_of_cwd};
use crate::checks_mistakes_build::{Picker, TOOLS};
use crate::checks_ops::{project_path, ChecksOps};
use crate::cluster_dispatch_delegate::DelegateRunner;
use notchling_engine::checks::config::sha256_hex;
use notchling_engine::checks::corrections::{
    parse_reply, prompt, Candidate, Chats, Classifier, ProjectState, Scan, Scanned, Store, Verdict,
    ROLE,
};
use notchling_engine::checks::ledger::Source;
use notchling_engine::delegate::second_opinion::Answer;
use notchling_engine::sessions::Agent;
use notchling_engine::transcript::model::Conversation;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

pub const SCAN_EVERY: std::time::Duration = std::time::Duration::from_secs(3_600);
pub const TICK: std::time::Duration = std::time::Duration::from_secs(1);
pub const FOLDER: &str = "checks/corrections";
pub const READ_SECS: u64 = 600;
const USAGE: &str =
    "checks.corrections.set takes {\"path\": an absolute project folder, \"on\": true or false}";
const SOURCE_USAGE: &str = "source is one of gate, ci, review, guard, eval, nightly, correction";

pub type AgentsNow = Arc<dyn Fn() -> Vec<Agent> + Send + Sync>;
pub type Enabled = Arc<dyn Fn() -> bool + Send + Sync>;

pub fn source_filter(args: &Value) -> Result<Option<Source>, ApiError> {
    match args.get("source") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Source::parse(s.trim())
            .map(Some)
            .ok_or_else(|| ApiError::bad_request(SOURCE_USAGE)),
        Some(_) => Err(ApiError::bad_request(SOURCE_USAGE)),
    }
}

pub fn delegate_args(pick: &(String, String, String), folder: &Path, file: &Path) -> Vec<String> {
    let (tool, model, effort) = pick;
    let mut args = vec![tool.clone()];
    if !model.is_empty() {
        args.extend(["--model".to_string(), model.clone()]);
    }
    if !effort.is_empty() {
        args.extend(["--effort".to_string(), effort.clone()]);
    }
    args.extend(notchling_engine::delegate::claude_account::auto_args(tool));
    args.extend([
        "--json".to_string(),
        "--folder".to_string(),
        folder.display().to_string(),
        "--reason".to_string(),
        "chat corrections".to_string(),
        "--prompt-file".to_string(),
        file.display().to_string(),
        "--timeout".to_string(),
        READ_SECS.to_string(),
    ]);
    args
}

pub struct DelegateClassifier {
    runner: Arc<dyn DelegateRunner>,
    picker: Arc<dyn Picker>,
    folder: PathBuf,
}

impl DelegateClassifier {
    pub fn new(
        runner: Arc<dyn DelegateRunner>,
        picker: Arc<dyn Picker>,
        data_dir: &Path,
    ) -> DelegateClassifier {
        DelegateClassifier {
            runner,
            picker,
            folder: data_dir.join(FOLDER),
        }
    }
}

impl Classifier for DelegateClassifier {
    fn classify(
        &self,
        project: &str,
        batch: &[Candidate],
        known: &[String],
    ) -> Result<Vec<Verdict>, String> {
        let pick = self
            .picker
            .picks(ROLE)
            .into_iter()
            .find(|(tool, _, _)| TOOLS.contains(&tool.as_str()))
            .ok_or_else(|| format!("the Delegation pool has no pick for {ROLE}"))?;
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let file = self
            .folder
            .join(format!("{}.md", &sha256_hex(project.as_bytes())[..16]));
        std::fs::write(&file, prompt(batch, known)).map_err(|e| e.to_string())?;
        let (code, out, err) = self.runner.run(&delegate_args(&pick, &self.folder, &file));
        let _ = std::fs::remove_file(&file);
        let answer = Answer::parse(&out).ok_or_else(|| {
            err.lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("the delegate gave no answer")
                .to_string()
        })?;
        if code != 0 || !answer.ok {
            return Err(answer
                .error
                .unwrap_or_else(|| format!("the delegate ended with {code}")));
        }
        parse_reply(&answer.reply, batch)
    }
}

pub struct LiveChats<'a> {
    pub agents: &'a [Agent],
}

fn conversation_of(agent: &Agent) -> Option<Conversation> {
    let path = agent.transcript_path.as_deref()?;
    notchling_engine::contract::transcripts::conversation(&agent.id, path)
}

impl Chats for LiveChats<'_> {
    fn sessions(&self, project: &str) -> Vec<(String, Conversation)> {
        let root = ledger_key(project);
        self.agents
            .iter()
            .filter(|a| {
                !a.cwd.is_empty()
                    && root_of_cwd(Path::new(&a.cwd))
                        .is_some_and(|r| r.display().to_string() == root)
            })
            .filter_map(|a| Some((a.id.clone(), conversation_of(a)?)))
            .collect()
    }
}

fn on_arg(args: &Value) -> Result<bool, ApiError> {
    args.get("on")
        .and_then(Value::as_bool)
        .ok_or_else(|| ApiError::bad_request(USAGE))
}

impl ChecksOps {
    pub(crate) fn corrections_store(&self) -> Result<Store, ApiError> {
        self.mistakes
            .data_dir
            .as_deref()
            .map(Store::new)
            .ok_or_else(|| ApiError::internal("checks has no data folder"))
    }

    pub(crate) fn corrections_state(&self, project: &str) -> Result<ProjectState, ApiError> {
        Ok(self.corrections_store()?.get(project))
    }

    pub(crate) fn corrections_on_any(&self) -> bool {
        self.corrections_store()
            .is_ok_and(|store| store.all().values().any(|s| s.on))
    }

    pub(crate) fn corrections_status(&self, args: &Value) -> Result<Value, ApiError> {
        let store = self.corrections_store()?;
        let now = (self.clock)();
        let rows: Vec<Value> = match project_path(args)? {
            Some(root) => {
                let project = root.display().to_string();
                vec![store.get(&project).json(&project, now)]
            }
            None => store
                .all()
                .iter()
                .map(|(project, state)| state.json(project, now))
                .collect(),
        };
        Ok(json!({"corrections": rows}))
    }

    pub(crate) fn corrections_set(&self, args: &Value) -> Result<Value, ApiError> {
        let root = project_path(args)?.ok_or_else(|| ApiError::bad_request(USAGE))?;
        let on = on_arg(args)?;
        let project = root.display().to_string();
        let state = self
            .corrections_store()?
            .set_on(&project, on)
            .map_err(ApiError::internal)?;
        Ok(json!({"project": state.json(&project, (self.clock)())}))
    }

    pub(crate) fn scan_corrections(
        &self,
        agents: &[Agent],
        classifier: &dyn Classifier,
    ) -> Vec<Scanned> {
        let (Ok(store), Some(ledger)) = (self.corrections_store(), self.mistakes.ledger.clone())
        else {
            return Vec::new();
        };
        let chats = LiveChats { agents };
        let mut out = Vec::new();
        for (project, state) in store.all() {
            if !state.on {
                continue;
            }
            let scan = Scan {
                store: &store,
                ledger: &ledger,
                classifier,
                chats: &chats,
                now_ms: (self.clock)(),
            };
            let scanned = scan.project(&project, &ledger_key(&project));
            for row in &scanned.raised {
                self.raise_rule(row);
            }
            out.push(scanned);
        }
        out
    }
}

pub fn spawn_scan(
    checks: Weak<ChecksOps>,
    classifier: Arc<dyn Classifier>,
    agents: AgentsNow,
    enabled: Enabled,
) {
    let _ = std::thread::Builder::new()
        .name("checks-corrections".to_string())
        .spawn(move || {
            let mut waited = std::time::Duration::ZERO;
            loop {
                std::thread::sleep(TICK);
                if checks.strong_count() == 0 {
                    return;
                }
                waited += TICK;
                if waited < SCAN_EVERY {
                    continue;
                }
                waited = std::time::Duration::ZERO;
                let Some(checks) = checks.upgrade() else {
                    return;
                };
                if enabled() && checks.corrections_on_any() {
                    checks.scan_corrections(&agents(), classifier.as_ref());
                }
            }
        });
}

#[cfg(test)]
#[path = "checks_corrections_tests.rs"]
mod checks_corrections_tests;
