use crate::checks_mistakes::{ledger_key, short_name};
use crate::checks_mistakes_build::{local_clone, no_clone, pick_of, Pick, ROLE};
use crate::checks_ops::{folder_path, ChecksOps};
use crate::checks_projects::project_root;
use crate::inbox_ops::{card_words_or, for_card, Responder, Why};
use notchling_engine::delegate::second_opinion::Answer;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State as CardState};
use notchling_local_api::{ApiError, Caller, ErrorCode, Tier};
use notchling_locale as t;
use notchling_work::checks::config::{self, sha256_hex};
use notchling_work::checks::evals::{
    self, ancestor_rules, eval_hash, expected_tokens, grade, judge_args, judge_brief, lay_fakes,
    prepare, read_subject, run_id, same_family, score_of, trial_args, trials_error, valid_trials,
    Arm, EvalDef, EvalRun, Judge, RunState, Store, Trial, Verdict, TOOL,
};
use notchling_work::checks::ledger::{guard_rule, tool_code, Example, Hit, Source};
use notchling_work::checks::runner::RunResult;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::JoinHandle;

pub const WORKTREES: &str = "checks/evals/worktrees";
pub const BRIEFS: &str = "checks/evals/tasks";
pub const CARD_PREFIX: &str = "checks-eval:";
pub const MAX_LISTED: usize = 20;
const CARD_DAYS_MS: i64 = 7 * 86_400_000;

pub trait Grader: Send + Sync {
    fn ready(&self, project: &Path, set: &str) -> Result<(), String>;
    fn grade(&self, project: &Path, worktree: &Path, set: &str) -> Result<RunResult, String>;
    fn grade_until(
        &self,
        project: &Path,
        worktree: &Path,
        set: &str,
        _cancel: &dyn Fn() -> bool,
    ) -> Result<RunResult, String> {
        self.grade(project, worktree, set)
    }
}

struct OpsGrader {
    ops: Weak<ChecksOps>,
}

impl Grader for OpsGrader {
    fn ready(&self, project: &Path, set: &str) -> Result<(), String> {
        let ops = self.ops.upgrade().ok_or("the daemon is stopping")?;
        let loaded = config::load(project);
        let (_, hash) = crate::checks_sets::find(&loaded, set).map_err(|e| e.message)?;
        let approved = ops
            .sets
            .approvals_ref()
            .ok_or("checks has no data folder")?
            .get(&project_root(project).display().to_string(), set, hash);
        match crate::checks_sets::state_of(approved.as_ref(), hash) {
            "approved" => Ok(()),
            _ => Err(t::settings::checks_evals_not_approved(set)),
        }
    }

    fn grade(&self, project: &Path, worktree: &Path, set: &str) -> Result<RunResult, String> {
        self.grade_until(project, worktree, set, &|| false)
    }

    fn grade_until(
        &self,
        project: &Path,
        worktree: &Path,
        set: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<RunResult, String> {
        let ops = self.ops.upgrade().ok_or("the daemon is stopping")?;
        let reply = ops
            .run_op_until(
                &json!({
                    "path": project.display().to_string(),
                    "set": set,
                    "in": worktree.display().to_string(),
                }),
                cancel,
                &|| {},
                false,
                None,
            )
            .map_err(|e| e.message)?;
        serde_json::from_value(reply["run"]["result"].clone()).map_err(|e| e.to_string())
    }
}

#[derive(Default)]
pub struct Evals {
    pub(crate) store: Option<Arc<Store>>,
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) grader: OnceLock<Arc<dyn Grader>>,
    pub(crate) jobs: Mutex<Vec<JoinHandle<()>>>,
    pub(crate) cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub(crate) trials_root: OnceLock<PathBuf>,
}

struct CancelGuard {
    ops: Weak<ChecksOps>,
    run: String,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        if let Some(ops) = self.ops.upgrade() {
            ops.evals
                .cancels
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.run);
        }
    }
}

pub fn default_trials_root() -> PathBuf {
    std::env::temp_dir().join(notchling_engine::sessions::own_runs::EVALS_ROOT)
}

impl Evals {
    pub fn new(data_dir: Option<&Path>) -> Evals {
        Evals {
            store: data_dir.map(|d| Arc::new(Store::new(d))),
            data_dir: data_dir.map(Path::to_path_buf),
            ..Evals::default()
        }
    }
}

pub fn card_id(run: &str) -> String {
    format!("{CARD_PREFIX}{}", &sha256_hex(run.as_bytes())[..16])
}

pub fn card_item(eval: &EvalDef, run: &EvalRun, now_ms: i64) -> Item {
    Item {
        id: card_id(&run.run),
        kind: Kind::Notice,
        title: t::inbox::evals_title(&eval.id),
        detail: t::inbox::evals_detail(
            run.trials as i64,
            &eval.subject,
            &run.model,
            expected_tokens(run.trials) as i64,
        ),
        created_ms: now_ms,
        expires_ms: Some(now_ms + CARD_DAYS_MS),
        actions: vec![
            Action {
                id: ActionId::Choice1,
                label: t::inbox::evals_run().to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Choice2,
                label: t::inbox::evals_not_now().to_string(),
                primary: false,
            },
        ],
        state: CardState::Open,
        ..Default::default()
    }
}

struct CardAnswer {
    ops: Weak<ChecksOps>,
    run: String,
    why: Why,
}

impl Responder for CardAnswer {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        let Some(ops) = self.ops.upgrade() else {
            return self.why.refuse(t::inbox::refused_stopping());
        };
        match action {
            ActionId::Choice1 => match ops.start_eval(&self.run) {
                Ok(()) => true,
                Err(error) => self
                    .why
                    .refuse(card_words_or(&error, t::inbox::refused_not_started())),
            },
            ActionId::Choice2 => match ops.decline_eval(&self.run) {
                Ok(closed) => self.why.done_or(closed, t::inbox::refused_building()),
                Err(_) => self.why.refuse(t::inbox::refused_not_saved()),
            },
            _ => false,
        }
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

pub fn print_of(fingerprint: &str) -> Option<notchling_work::checks::ledger::Print> {
    let (tool, code) = fingerprint.split_once(':')?;
    let print = if tool == "guard" {
        guard_rule(code)
    } else {
        tool_code(tool, code)
    };
    (print.key == fingerprint).then_some(print)
}

fn trial_of(arm: Arm, n: u32, code: i32, out: &str, err: &str) -> Trial {
    let answer = Answer::parse(out);
    let mut trial = Trial {
        arm: Some(arm),
        n,
        tokens: answer.as_ref().and_then(|a| a.tokens),
        secs: answer.as_ref().map(|a| a.seconds).unwrap_or(0.0),
        ..Trial::default()
    };
    let failed = code != 0 || answer.as_ref().is_none_or(|a| !a.ok);
    if failed {
        let said = answer
            .as_ref()
            .and_then(|a| a.error.clone())
            .or_else(|| err.lines().last().map(str::to_string))
            .unwrap_or_else(|| format!("the delegate exited with {code}"));
        trial.error = Some(said.chars().take(300).collect());
    }
    trial
}

fn tasks_file(data_dir: &Path, run: &EvalRun, eval: &EvalDef) -> Result<PathBuf, String> {
    let dir = data_dir.join(BRIEFS);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.md", run.run));
    std::fs::write(&path, &eval.task).map_err(|e| e.to_string())?;
    Ok(path)
}

struct Job {
    eval: EvalDef,
    body: Vec<u8>,
    root: PathBuf,
    clone: PathBuf,
    prompt: PathBuf,
    model: String,
    effort: String,
    runner: Arc<dyn crate::cluster_dispatch_delegate::DelegateRunner>,
    worktrees: Arc<dyn crate::checks_mistakes_build::Worktrees>,
    grader: Arc<dyn Grader>,
    judge: Option<JudgeRun>,
    cancel: Arc<AtomicBool>,
}

struct JudgeRun {
    judge: Judge,
    model: String,
    effort: String,
    brief: PathBuf,
}

pub const JUDGE_ROLE: &str = "review";

pub(crate) fn judge_pick(
    eval: &EvalDef,
    picks: &[Pick],
) -> Result<Option<(Judge, String, String)>, String> {
    let Some(judge) = eval.judge.clone() else {
        return Ok(None);
    };
    let pick = pick_of(picks, Some(&judge.tool)).ok();
    if let Some(model) = judge.model.clone() {
        let effort = judge.effort.clone().unwrap_or_default();
        return Ok(Some((judge, model, effort)));
    }
    match pick {
        Some((_, model, effort)) if !model.is_empty() && !same_family(&model) => {
            let effort = judge.effort.clone().unwrap_or(effort);
            Ok(Some((judge, model, effort)))
        }
        _ => Err(t::settings::checks_evals_judge_none(&judge.tool)),
    }
}

fn judge_file(data_dir: &Path, run: &EvalRun, eval: &EvalDef) -> Result<PathBuf, String> {
    let dir = data_dir.join(BRIEFS);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}-judge.md", run.run));
    std::fs::write(&path, judge_brief(eval)).map_err(|e| e.to_string())?;
    Ok(path)
}

impl Job {
    fn score(&self, folder: &Path, reason: &str, trial: &mut Trial) {
        let Some(j) = &self.judge else {
            return;
        };
        if prepare(folder, Arm::Without, &self.eval.subject, &self.body).is_err() {
            return;
        }
        let args = judge_args(
            &j.judge,
            &j.model,
            &j.effort,
            folder,
            &j.brief,
            &format!("{reason} judge"),
        );
        let (code, out, _) = self.runner.run_stoppable(&args, self.cancel.clone());
        let Some(answer) = Answer::parse(&out) else {
            return;
        };
        trial.judge_tokens = answer.tokens;
        let own_family = answer.model.as_deref().is_some_and(same_family);
        if code == 0 && answer.ok && !own_family {
            trial.score = score_of(&answer.reply);
        }
    }

    fn trial(&self, arm: Arm, n: u32, folder: &Path, branch: &str) -> Result<Trial, String> {
        if let Some(parent) = folder.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if let Some(rule) = ancestor_rules(folder).first() {
            return Err(format!(
                "{} sits above the trial folder and would load into both arms",
                rule.display()
            ));
        }
        self.worktrees
            .add(&self.clone, branch, folder, &self.eval.start)?;
        lay_fakes(&self.root, folder, &self.eval.fakes)?;
        prepare(folder, arm, &self.eval.subject, &self.body)?;
        let reason = format!("eval {} {} {n}", self.eval.id, arm.as_str());
        let args = trial_args(&self.model, &self.effort, folder, &self.prompt, &reason);
        let (code, out, err) = self.runner.run_stoppable(&args, self.cancel.clone());
        if self.cancel.load(Ordering::SeqCst) {
            return Err("stopped".to_string());
        }
        let mut trial = trial_of(arm, n, code, &out, &err);
        if trial.error.is_none() {
            if let Some(set) = &self.eval.grade_set {
                match self.grader.grade_until(&self.root, folder, set, &|| {
                    self.cancel.load(Ordering::SeqCst)
                }) {
                    Ok(result) => {
                        let graded = grade(&result, &self.eval.measure);
                        trial.pass = graded.pass;
                        trial.prints = graded.prints;
                        trial.measures = graded.measures;
                    }
                    Err(e) => trial.error = Some(e.chars().take(300).collect()),
                }
                if self.cancel.load(Ordering::SeqCst) {
                    return Err("stopped".to_string());
                }
            }
            if !self.cancel.load(Ordering::SeqCst) {
                self.score(folder, &reason, &mut trial);
            }
        }
        Ok(trial)
    }
}

impl ChecksOps {
    pub(crate) fn evals_store(&self) -> Result<Arc<Store>, ApiError> {
        self.evals
            .store
            .clone()
            .ok_or_else(|| ApiError::internal("checks has no data folder"))
    }

    pub fn link_evals(&self, grader: Arc<dyn Grader>) {
        let _ = self.evals.grader.set(grader);
    }

    fn own_grader(&self) -> Arc<dyn Grader> {
        Arc::new(OpsGrader {
            ops: self.me.clone(),
        })
    }

    fn grader(&self) -> Arc<dyn Grader> {
        self.evals.grader.get_or_init(|| self.own_grader()).clone()
    }

    fn eval_pick(&self) -> Result<Pick, String> {
        let launcher = self
            .mistakes
            .launcher
            .as_ref()
            .ok_or("no Delegation pool on this daemon")?;
        let picker = launcher
            .picker
            .get()
            .ok_or("no Delegation pool on this daemon")?;
        pick_of(&picker.picks(ROLE), Some(TOOL))
    }

    pub(crate) fn evals_list(&self, args: &Value) -> Result<Value, ApiError> {
        let root = folder_path(args)?;
        let store = self.evals_store()?;
        let project = root.as_deref().map(project_root);
        let project = project.map(|r| r.display().to_string());
        let mut runs = store.runs(project.as_deref());
        runs.truncate(MAX_LISTED);
        let found = root.as_deref().map(evals::discover).unwrap_or_default();
        Ok(json!({"evals": found, "runs": runs}))
    }

    pub(crate) fn evals_show(&self, args: &Value) -> Result<Value, ApiError> {
        let id = args
            .get("run")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::bad_request("checks.evals.show takes run: the run's id"))?;
        let run = self
            .evals_store()?
            .get(id)
            .ok_or_else(|| ApiError::bad_request(format!("no eval run {id}")))?;
        Ok(json!({"run": run}))
    }

    pub(crate) fn evals_stop(&self, args: &Value) -> Result<Value, ApiError> {
        let id = args
            .get("run")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::bad_request("checks.evals.stop takes run: the run's id"))?;
        self.stop_run(id, || {})
    }

    pub(crate) fn stop_run(
        &self,
        id: &str,
        before_update: impl FnOnce(),
    ) -> Result<Value, ApiError> {
        let store = self.evals_store()?;
        let run = store
            .get(id)
            .ok_or_else(|| ApiError::bad_request(format!("no eval run {id}")))?;
        match run.state {
            RunState::Asked | RunState::Running => {
                if let Some(flag) = self
                    .evals
                    .cancels
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(id)
                    .cloned()
                {
                    flag.store(true, Ordering::SeqCst);
                }
                before_update();
                let mut changed = false;
                let mut prev = run.state;
                let updated = store
                    .update(id, |r| {
                        prev = r.state;
                        if matches!(r.state, RunState::Asked | RunState::Running) {
                            r.finish_stopped();
                            changed = true;
                        }
                        Ok(())
                    })
                    .map_err(ApiError::internal)?;
                if changed {
                    if prev == RunState::Running {
                        if let Some(flag) = self
                            .evals
                            .cancels
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(id)
                            .cloned()
                        {
                            flag.store(true, Ordering::SeqCst);
                        }
                    }
                    if prev == RunState::Asked {
                        let own_card = card_id(id);
                        if let (Some(inbox), Some(card)) =
                            (self.gate.inbox.get(), updated.card.as_deref())
                        {
                            if card == own_card {
                                inbox.withdraw(card);
                            }
                        }
                    }
                    Ok(json!({"run": updated, "stopped": true, "alreadyEnded": false}))
                } else {
                    Ok(json!({"run": updated, "stopped": false, "alreadyEnded": true}))
                }
            }
            RunState::Done | RunState::Failed | RunState::Declined | RunState::Stopped => {
                Ok(json!({"run": run, "stopped": false, "alreadyEnded": true}))
            }
        }
    }

    pub(crate) fn evals_run(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let root = folder_path(args)?.ok_or_else(|| {
            ApiError::bad_request(
                "checks.evals.run takes {\"path\": the project, \"eval\": its id}",
            )
        })?;
        let id = args
            .get("eval")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::bad_request("checks.evals.run takes eval: the eval's id"))?;
        let eval = evals::find(&root, id).map_err(ApiError::bad_request)?;
        let trials = match args.get("trials") {
            None | Some(Value::Null) => eval.trials,
            Some(v) => match v.as_u64() {
                Some(n) if valid_trials(n) => n as u32,
                _ => return Err(ApiError::bad_request(trials_error())),
            },
        };
        let main = project_root(&root);
        let project = main.display().to_string();
        let folder = (root != main).then(|| root.display().to_string());
        if let Some(set) = &eval.grade_set {
            self.grader().ready(&root, set).map_err(|e| {
                ApiError::new(ErrorCode::NeedsApproval, e)
                    .with_data(json!({"reason": "not_approved", "set": set}))
            })?;
        }
        let body = read_subject(&root, &eval.subject).map_err(ApiError::bad_request)?;
        let hash = eval_hash(&eval, &body);
        let store = self.evals_store()?;
        let runs = store.runs(Some(&project));
        if caller.tier != Tier::App {
            let now = (self.clock)();
            let items = self
                .gate
                .inbox
                .get()
                .map(|inbox| inbox.items())
                .unwrap_or_default();
            let open = |card: Option<&String>| {
                card.is_some_and(|card| {
                    items.iter().any(|i| {
                        &i.id == card
                            && i.state == CardState::Open
                            && i.expires_ms.is_none_or(|at| at > now)
                    })
                })
            };
            if let Some(asked) = runs.iter().find(|r| {
                r.state == RunState::Asked
                    && r.eval == eval.id
                    && r.folder == folder
                    && r.trials == trials
                    && r.eval_hash.as_deref() == Some(hash.as_str())
                    && now - r.at_ms < CARD_DAYS_MS
                    && open(r.card.as_ref())
            }) {
                return Ok(json!({"run": asked, "existing": true}));
            }
        }
        if runs.iter().any(|r| r.state == RunState::Running) {
            return Err(
                ApiError::new(ErrorCode::Unavailable, t::settings::checks_evals_busy())
                    .with_data(json!({"reason": "busy"})),
            );
        }
        let pick = self
            .eval_pick()
            .map_err(|e| ApiError::new(ErrorCode::Unavailable, e))?;
        self.eval_judge(&eval)?;
        let now = (self.clock)();
        let mut run = EvalRun::new(&project, &eval, &run_id(&eval.id, now), trials, now);
        run.tool = Some(pick.0.clone());
        run.model = pick.1.clone();
        run.eval_hash = Some(hash);
        run.folder = folder;
        if caller.tier == Tier::App {
            store.put(run.clone()).map_err(ApiError::internal)?;
            if let Err(e) = self.start_eval(&run.run) {
                let _ = store.update(&run.run, |r| {
                    if matches!(r.state, RunState::Asked | RunState::Declined) {
                        r.state = RunState::Failed;
                        r.error = Some(e.message.clone());
                    }
                    Ok(())
                });
                return Err(e);
            }
        } else {
            let item = card_item(&eval, &run, now);
            run.card = Some(item.id.clone());
            store.put(run.clone()).map_err(ApiError::internal)?;
            if let Some(inbox) = self.gate.inbox.get() {
                inbox.raise(
                    item,
                    Some(Arc::new(CardAnswer {
                        ops: self.me.clone(),
                        run: run.run.clone(),
                        why: Why::default(),
                    })),
                );
            }
        }
        let kept = store.get(&run.run).unwrap_or(run);
        Ok(json!({"run": kept}))
    }

    fn eval_judge(&self, eval: &EvalDef) -> Result<Option<(Judge, String, String)>, ApiError> {
        let picks = self
            .mistakes
            .launcher
            .as_ref()
            .and_then(|l| l.picker.get().map(|p| p.picks(JUDGE_ROLE)))
            .unwrap_or_default();
        judge_pick(eval, &picks).map_err(ApiError::bad_request)
    }

    fn decline_eval(&self, run_id: &str) -> Result<bool, ApiError> {
        let store = self.evals_store()?;
        if store.get(run_id).is_none() {
            return Ok(true);
        }
        let mut running = false;
        store
            .update(run_id, |r| {
                match r.state {
                    RunState::Asked => r.state = RunState::Declined,
                    RunState::Running => running = true,
                    _ => {}
                }
                Ok(())
            })
            .map_err(ApiError::internal)?;
        Ok(!running)
    }

    pub(crate) fn start_eval(&self, run_id: &str) -> Result<(), ApiError> {
        let store = self.evals_store()?;
        let run = store
            .get(run_id)
            .ok_or_else(|| ApiError::bad_request(format!("no eval run {run_id}")))?;
        let startable = |state: RunState| matches!(state, RunState::Asked | RunState::Declined);
        let not_startable = |state: RunState| format!("eval run {run_id} is {}", state.as_str());
        if !startable(run.state) {
            let error = ApiError::bad_request(not_startable(run.state));
            return Err(for_card(error, t::inbox::refused_settled()));
        }
        let root = PathBuf::from(run.folder.as_ref().unwrap_or(&run.project));
        let eval = evals::find(&root, &run.eval).map_err(ApiError::bad_request)?;
        let body = read_subject(&root, &eval.subject).map_err(ApiError::bad_request)?;
        if run.eval_hash.as_deref() != Some(eval_hash(&eval, &body).as_str()) {
            let changed = format!(
                "the eval {} or its subject changed since it was asked",
                run.eval
            );
            let _ = store.update(run_id, |r| {
                if startable(r.state) {
                    r.state = RunState::Failed;
                    r.error = Some(changed.clone());
                }
                Ok(())
            });
            let error = ApiError::bad_request(changed);
            return Err(for_card(error, t::inbox::refused_eval_changed()));
        }
        if let Some(set) = &eval.grade_set {
            self.grader().ready(&root, set).map_err(|e| {
                let error = ApiError::new(ErrorCode::NeedsApproval, e)
                    .with_data(json!({"reason": "not_approved", "set": set}));
                for_card(error, t::inbox::refused_eval_approve())
            })?;
        }
        let launcher = self
            .mistakes
            .launcher
            .clone()
            .ok_or_else(|| ApiError::internal("no delegate on this daemon"))?;
        let none = |what: &str| {
            let error = ApiError::new(ErrorCode::Unavailable, what);
            for_card(error, t::inbox::refused_no_tool())
        };
        let runner = launcher
            .runner
            .get()
            .cloned()
            .ok_or_else(|| none("no delegate on this daemon"))?;
        let worktrees = launcher
            .worktrees
            .get()
            .cloned()
            .ok_or_else(|| none("no worktrees on this daemon"))?;
        let data_dir = self
            .evals
            .data_dir
            .clone()
            .ok_or_else(|| ApiError::internal("checks has no data folder"))?;
        let clone = local_clone(&root).ok_or_else(|| {
            let words = t::inbox::refused_no_clone(short_name(&run.project));
            for_card(ApiError::bad_request(no_clone(&run.project)), words)
        })?;
        let prompt = tasks_file(&data_dir, &run, &eval).map_err(ApiError::internal)?;
        let me = self
            .me
            .upgrade()
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))?;
        let grader = self.grader();
        let judge_parts = match self.eval_judge(&eval)? {
            Some(pick) => {
                let brief = judge_file(&data_dir, &run, &eval).map_err(ApiError::internal)?;
                Some((pick, brief))
            }
            None => None,
        };
        let run_name = run.run.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.evals
            .cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(run_name.clone(), cancel.clone());
        let cancel_guard = CancelGuard {
            ops: self.me.clone(),
            run: run_name.clone(),
        };
        store
            .update(run_id, |r| {
                if !startable(r.state) {
                    return Err(not_startable(r.state));
                }
                r.state = RunState::Running;
                Ok(())
            })
            .map_err(ApiError::bad_request)?;
        let trials_root = self
            .evals
            .trials_root
            .get_or_init(default_trials_root)
            .clone();
        let effort = launcher.pick(Some(TOOL)).map(|p| p.2).unwrap_or_default();
        if cancel.load(Ordering::SeqCst) {
            let _ = store.update(&run_name, |r| {
                if matches!(r.state, RunState::Running | RunState::Stopped) {
                    r.finish_stopped();
                }
                Ok(())
            });
            return Ok(());
        }
        let judge = judge_parts.map(|((judge, model, effort), brief)| {
            let shown = format!("{} {model}", judge.tool);
            let _ = store.update(run_id, |r| {
                if r.state == RunState::Running {
                    r.judge_model = Some(shown.clone());
                }
                Ok(())
            });
            JudgeRun {
                judge,
                model,
                effort,
                brief,
            }
        });
        let job = Job {
            judge,
            eval,
            body,
            root,
            clone,
            prompt,
            model: run.model.clone(),
            effort,
            runner,
            worktrees,
            grader,
            cancel: cancel.clone(),
        };
        let handle = std::thread::spawn(move || {
            let _cancel_guard = cancel_guard;
            let mut rows: Vec<Trial> = Vec::new();
            let mut lost: Option<String> = None;
            'trials: for n in 0..run.trials {
                for arm in Arm::BOTH {
                    if cancel.load(Ordering::SeqCst) {
                        break 'trials;
                    }
                    let slot = format!("{}-{}-{n}", run_name, arm.as_str());
                    let folder = trials_root.join(&slot);
                    let branch = format!("notchling-eval/{slot}");
                    let trial = job.trial(arm, n, &folder, &branch);
                    let _ = job.worktrees.discard(&job.clone, &branch, &folder);
                    if cancel.load(Ordering::SeqCst) && matches!(&trial, Err(e) if e == "stopped") {
                        break 'trials;
                    }
                    let trial = trial.unwrap_or_else(|e| Trial {
                        arm: Some(arm),
                        n,
                        error: Some(e.chars().take(300).collect()),
                        ..Trial::default()
                    });
                    rows.push(trial.clone());
                    if let Err(e) = store.update(&run_name, |r| {
                        r.trial_rows.push(trial);
                        Ok(())
                    }) {
                        lost.get_or_insert(e);
                    }
                }
            }
            let stopped = cancel.load(Ordering::SeqCst);
            let finished = store.update(&run_name, |r| {
                r.trial_rows = rows;
                if matches!(r.state, RunState::Running | RunState::Stopped) {
                    if stopped || r.state == RunState::Stopped {
                        r.finish_stopped();
                    } else {
                        r.finish();
                    }
                    if let Some(e) = &lost {
                        if r.state != RunState::Stopped {
                            r.state = RunState::Failed;
                            r.error = Some(e.clone());
                        }
                    }
                }
                Ok(())
            });
            let done = match finished {
                Ok(done) => done,
                Err(e) => {
                    let _ = store.update(&run_name, |r| {
                        if r.state == RunState::Running {
                            r.state = RunState::Failed;
                            r.error = Some(e);
                        }
                        Ok(())
                    });
                    return;
                }
            };
            if done.state == RunState::Done && done.verdict == Some(Verdict::Toolable) {
                if let Some(card) = done
                    .fingerprint
                    .as_deref()
                    .and_then(|fp| me.raise_toolable(&done, fp))
                {
                    let _ = store.update(&run_name, |r| {
                        r.card = Some(card);
                        Ok(())
                    });
                }
            }
        });
        self.evals
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(handle);
        Ok(())
    }

    fn raise_toolable(&self, run: &EvalRun, fingerprint: &str) -> Option<String> {
        let ledger = self.mistakes.ledger.clone()?;
        let print = print_of(fingerprint)?;
        let project = ledger_key(&run.project);
        let now = (self.clock)();
        let hit = Hit {
            at_ms: now,
            session: run.run.clone(),
            source: Source::Eval,
            example: Example {
                run: Some(run.run.clone()),
                ..Example::default()
            },
        };
        ledger.record_quiet(&project, &print, hit).ok()?;
        let row = ledger.propose(&project, fingerprint, now).ok()?;
        self.raise_rule(&row)
    }

    pub fn evals_running(&self) -> usize {
        let mut jobs = self.evals.jobs.lock().unwrap_or_else(|e| e.into_inner());
        jobs.retain(|h| !h.is_finished());
        jobs.len()
    }

    pub fn wait_evals(&self, within: std::time::Duration) -> bool {
        let until = std::time::Instant::now() + within;
        loop {
            let done = self
                .evals
                .jobs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .all(JoinHandle::is_finished);
            if done {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
#[path = "evals_tests.rs"]
mod checks_evals_tests;

#[cfg(all(test, unix))]
#[path = "evals_lanes_tests.rs"]
mod checks_evals_lanes_tests;

#[cfg(test)]
#[path = "evals_stop_tests.rs"]
mod checks_evals_stop_tests;
