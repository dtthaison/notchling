use crate::bots_first_asks::on_job;
use crate::bots_tool_free::never_started;
use crate::checks_mistakes::{ledger_key, print_of};
use crate::checks_mistakes_build::{Pick, Picker, TOOLS};
use crate::checks_ops::{project_path, ChecksOps};
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::setup_cards::forbidden;
use notchling_engine::delegate::second_opinion::Answer;
use notchling_engine::sessions::Agent;
use notchling_engine::transcript::model::Conversation;
use notchling_local_api::{ApiError, Caller, Tier};
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::corrections::{
    parse_reply, prompt, unnamed, Candidate, Chats, Classifier, ProjectState, Scan, Scanned, Store,
    Verdict, PREFIX, READER_CHANGED, ROLE,
};
use notchling_work::checks::ledger::Source;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

pub const SCAN_EVERY: std::time::Duration = std::time::Duration::from_secs(3_600);
pub const TICK: std::time::Duration = std::time::Duration::from_secs(1);
pub const FOLDER: &str = "checks/corrections";
pub const READ_SECS: u64 = 600;
const USAGE: &str =
    "checks.corrections.set takes {\"path\": an absolute project folder, \"on\": true or false}";
const STATUS_USAGE: &str = "checks.corrections takes {\"path\": an absolute project folder}";
const SOURCE_USAGE: &str = "source is one of gate, ci, review, guard, eval, nightly, correction";
pub const NO_READER: &str =
    "No tool is set for the read role, so nothing can read chat corrections yet.";
pub const OTHER_READER: &str =
    "The tool for the read role changed since this was asked, so ask again to name the new one.";
const NOT_OWN_MISTAKE: &str =
    "An agent may propose or record chat corrections only for the project it runs in.";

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
        let folder = data_dir.join(FOLDER);
        clear_prompts(&folder);
        DelegateClassifier {
            runner,
            picker,
            folder,
        }
    }

    pub fn pick(&self) -> Option<Pick> {
        reader_of(self.picker.as_ref())
    }
}

pub fn reader_key(pick: &Pick) -> String {
    format!("{} {}", pick.0, pick.1)
}

pub const NO_PICK: &str = "no_pick";
pub const PROMPT_NOT_WRITTEN: &str = "prompt_not_written";
pub const NO_ANSWER: &str = "no_answer";
pub const DELEGATE_FAILED: &str = "delegate_failed";
pub const REPLY_UNREADABLE: &str = notchling_work::checks::corrections::REPLY_UNREADABLE;

pub fn reader_of(picker: &dyn Picker) -> Option<Pick> {
    picker
        .picks(ROLE)
        .into_iter()
        .find(|(tool, _, _)| TOOLS.contains(&tool.as_str()))
}

pub fn reader_title(pick: &Pick) -> String {
    let tool = notchling_engine::delegate::options::Tool::from_name(&pick.0)
        .map(|t| t.title().to_string())
        .unwrap_or_else(|| pick.0.clone());
    if pick.1.is_empty() {
        tool
    } else {
        format!("{tool} ({})", pick.1)
    }
}

pub fn clear_prompts(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "md") {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(file)?;
    #[cfg(unix)]
    std::fs::set_permissions(
        file,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
    )?;
    out.write_all(text.as_bytes())
}

impl Classifier for DelegateClassifier {
    fn reader(&self) -> Option<String> {
        self.pick().as_ref().map(reader_key)
    }

    fn classify(
        &self,
        project: &str,
        reader: &str,
        batch: &[Candidate],
        known: &[String],
    ) -> Result<Vec<Verdict>, String> {
        let pick = self.pick().ok_or_else(|| NO_PICK.to_string())?;
        if reader_key(&pick) != reader {
            return Err(READER_CHANGED.to_string());
        }
        std::fs::create_dir_all(&self.folder).map_err(|_| PROMPT_NOT_WRITTEN.to_string())?;
        let file = self
            .folder
            .join(format!("{}.md", &sha256_hex(project.as_bytes())[..16]));
        if write_private(&file, &prompt(batch, known)).is_err() {
            let _ = std::fs::remove_file(&file);
            return Err(PROMPT_NOT_WRITTEN.to_string());
        }
        let mut args = delegate_args(&pick, &self.folder, &file);
        args.extend(self.picker.first_ask(ROLE));
        let (code, out, _) = self.runner.run(&args);
        if !never_started(out.as_bytes()) {
            self.picker.started();
        }
        let _ = std::fs::remove_file(&file);
        let answer = Answer::parse(&out).ok_or_else(|| NO_ANSWER.to_string())?;
        if code != 0 || !answer.ok {
            return Err(DELEGATE_FAILED.to_string());
        }
        parse_reply(&answer.reply, batch).map_err(|_| REPLY_UNREADABLE.to_string())
    }
}

pub struct LiveChats<'a> {
    pub agents: &'a [Agent],
}

fn conversation_of(agent: &Agent) -> Option<Conversation> {
    let path = agent.transcript_path.as_deref()?;
    notchling_engine::contract::transcripts::sourced(&agent.id, path)
}

impl Chats for LiveChats<'_> {
    fn sessions(&self, project: &str) -> Vec<(String, Conversation)> {
        let root = ledger_key(project);
        self.agents
            .iter()
            .filter(|a| !a.cwd.is_empty() && ledger_key(&a.cwd) == root)
            .filter_map(|a| Some((a.id.clone(), conversation_of(a)?)))
            .collect()
    }
}

fn is_correction(row: &Value) -> bool {
    row["fingerprint"]
        .as_str()
        .is_some_and(|f| f.starts_with(PREFIX))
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

    pub(crate) fn corrections_reader(&self) -> Option<Pick> {
        let picker = self.mistakes.launcher.as_ref()?.picker.get()?;
        reader_of(picker.as_ref())
    }

    pub(crate) fn corrections_reader_key(&self) -> Option<String> {
        self.corrections_reader().as_ref().map(reader_key)
    }

    fn own_scope(&self, caller: &Caller) -> Option<Option<String>> {
        match caller.tier {
            Tier::App => None,
            _ => Some(
                self.upgrades
                    .asks
                    .get()
                    .and_then(Weak::upgrade)
                    .and_then(|asks| asks.own_project(caller)),
            ),
        }
    }

    pub(crate) fn mistake_for(
        &self,
        caller: &Caller,
        args: &Value,
        record: bool,
    ) -> Result<Value, ApiError> {
        if let Some(own) = self.own_scope(caller) {
            let key = if record {
                print_of(args)?.0.key
            } else {
                args["fingerprint"].as_str().unwrap_or_default().to_string()
            };
            let project = project_path(args)?.map(|p| ledger_key(&p.display().to_string()));
            if key.starts_with(PREFIX) && (own.is_none() || own != project) {
                return Err(forbidden(NOT_OWN_MISTAKE, "not_own_project"));
            }
        }
        if record {
            self.mistakes_record(args)
        } else {
            self.mistakes_propose(args)
        }
    }

    pub(crate) fn mistakes_list_for(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let mut out = self.mistakes_list(args)?;
        let own = self.own_scope(caller);
        let names = self.correction_names();
        if let Some(rows) = out["mistakes"].as_array_mut() {
            rows.retain(|row| match &own {
                _ if !is_correction(row) => true,
                None => true,
                Some(own) => own.is_some() && *own == row["project"].as_str().map(ledger_key),
            });
            for row in rows.iter_mut().filter(|row| is_correction(row)) {
                let key = (
                    row["project"].as_str().map(ledger_key).unwrap_or_default(),
                    row["fingerprint"].as_str().unwrap_or_default().to_string(),
                );
                row["label"] = json!(names.get(&key).cloned().unwrap_or_else(unnamed));
            }
        }
        Ok(out)
    }

    fn correction_names(&self) -> BTreeMap<(String, String), String> {
        let Ok(store) = self.corrections_store() else {
            return BTreeMap::new();
        };
        store
            .all()
            .into_iter()
            .flat_map(|(project, state)| {
                let key = ledger_key(&project);
                state
                    .names
                    .into_iter()
                    .map(move |(fp, named)| ((key.clone(), fp), named.label))
            })
            .collect()
    }

    fn corrections_row(&self, project: &str, state: &ProjectState, now: i64) -> Value {
        let mut row = state.json(project, now);
        row["reader"] = json!(self.corrections_reader().as_ref().map(reader_title));
        row["readerChanged"] = json!(
            state.on && state.reader.is_some() && state.reader != self.corrections_reader_key()
        );
        row["notScanned"] = json!(notchling_engine::contract::transcripts::unread());
        row
    }

    pub(crate) fn corrections_status(&self, args: &Value, all: bool) -> Result<Value, ApiError> {
        let store = self.corrections_store()?;
        let now = (self.clock)();
        let rows: Vec<Value> = match project_path(args)? {
            Some(root) => {
                let project = root.display().to_string();
                vec![self.corrections_row(&project, &store.get(&project), now)]
            }
            None if all => store
                .all()
                .iter()
                .map(|(project, state)| self.corrections_row(project, state, now))
                .collect(),
            None => return Err(ApiError::bad_request(STATUS_USAGE)),
        };
        Ok(json!({"corrections": rows}))
    }

    pub(crate) fn corrections_set(&self, args: &Value) -> Result<Value, ApiError> {
        let root = project_path(args)?.ok_or_else(|| ApiError::bad_request(USAGE))?;
        let on = on_arg(args)?;
        let project = root.display().to_string();
        let store = self.corrections_store()?;
        let state = if on {
            let current = self
                .corrections_reader_key()
                .ok_or_else(|| ApiError::bad_request(NO_READER).with_reason("no_reader"))?;
            let asked = args.get("reader").and_then(Value::as_str);
            if asked.is_some_and(|a| a != current) {
                return Err(ApiError::bad_request(OTHER_READER).with_reason(READER_CHANGED));
            }
            store.approve(&project, &current)
        } else {
            store.set_on(&project, false)
        }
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
            let _job = on_job(format!("corrections {project}"));
            let scanned = scan.project(&project, &ledger_key(&project));
            if store.get(&project).on {
                for row in &scanned.raised {
                    self.raise_rule(row);
                }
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
#[path = "corrections_tests.rs"]
mod checks_corrections_tests;
