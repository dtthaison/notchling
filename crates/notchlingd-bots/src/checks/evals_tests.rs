use crate::acting_ops_tests::FakeRoom;
use crate::checks_evals::{card_id, judge_pick, print_of, Grader};
use crate::checks_mistakes_build::AddError;
use crate::checks_ops::ChecksOps;
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::inbox::{ActionId, State};
use notchling_local_api::{ops, Caller, ClientKind, ErrorCode, OpSpec, Tier};
use notchling_work::checks::runner::{RunResult, StepResult, Verdict};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const T0: i64 = 1_800_000_000_000;
pub(super) const SUBJECT: &str = ".claude/rules/no-borrow.md";

pub(super) fn caller(tier: Tier) -> Caller {
    Caller {
        tier,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(1),
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-checks-evals-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["project/.git", "data", "inbox", "home/.claude/rules"] {
        std::fs::create_dir_all(dir.join(sub)).ok();
    }
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

type OnCall = Box<dyn Fn(usize) + Send + Sync>;
type OnStop = Box<dyn Fn(Arc<AtomicBool>) + Send + Sync>;

#[derive(Default)]
pub(super) struct FakeBrain {
    pub(super) seen: Mutex<Vec<Vec<String>>>,
    judge_saw_subject: Mutex<Vec<bool>>,
    judge_model: Mutex<Option<String>>,
    on_call: Mutex<Option<OnCall>>,
    pub(super) on_stop: Mutex<Option<OnStop>>,
}

impl crate::cluster_dispatch_delegate::DelegateRunner for FakeBrain {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.run_stoppable(args, Arc::new(AtomicBool::new(false)))
    }

    fn run_stoppable(&self, args: &[String], stop: Arc<AtomicBool>) -> (i32, String, String) {
        let n = {
            let mut seen = self.seen.lock().unwrap();
            seen.push(args.to_vec());
            seen.len()
        };
        if let Some(hook) = self.on_call.lock().unwrap().as_ref() {
            hook(n);
        }
        if let Some(hook) = self.on_stop.lock().unwrap().as_ref() {
            hook(stop);
        }
        let out = if args.first().is_some_and(|a| a == "claude") {
            r#"{"tool":"claude","ok":true,"seconds":12,"tokens":1000}"#.to_string()
        } else {
            let folder = args
                .iter()
                .position(|a| a == "--folder")
                .and_then(|i| args.get(i + 1))
                .map(PathBuf::from);
            self.judge_saw_subject
                .lock()
                .unwrap()
                .push(folder.is_some_and(|f| f.join(SUBJECT).exists()));
            let model = match self.judge_model.lock().unwrap().as_ref() {
                Some(m) => format!(r#","model":"{m}""#),
                None => String::new(),
            };
            format!(
                r#"{{"tool":"agy","ok":true,"seconds":3,"tokens":200,"reply":"Reads well.\nScore: 8"{model}}}"#
            )
        };
        (0, out, String::new())
    }
}

#[derive(Default)]
struct FakeTrees {
    added: Mutex<Vec<(String, String)>>,
    removed: Mutex<Vec<String>>,
    user_home: Mutex<Option<PathBuf>>,
}

impl crate::checks_mistakes_build::Worktrees for FakeTrees {
    fn add(
        &self,
        _project: &Path,
        branch: &str,
        folder: &Path,
        base: &str,
    ) -> Result<(), AddError> {
        std::fs::create_dir_all(folder.join(".claude/rules")).map_err(|e| e.to_string())?;
        std::fs::write(folder.join(SUBJECT), "Never borrow needlessly.")
            .map_err(|e| e.to_string())?;
        self.added
            .lock()
            .unwrap()
            .push((branch.to_string(), base.to_string()));
        Ok(())
    }

    fn head(&self, _folder: &Path) -> Option<String> {
        None
    }

    fn remove(&self, _project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        let _ = std::fs::remove_dir_all(folder);
        self.removed.lock().unwrap().push(branch.to_string());
        Ok(())
    }
}

struct Pool;

impl crate::checks_mistakes_build::Picker for Pool {
    fn picks(&self, _role: &str) -> Vec<crate::checks_mistakes_build::Pick> {
        [
            ("agy", "gemini-4-carbon", "high"),
            ("claude", "opus", "high"),
        ]
        .iter()
        .map(|(t, m, e)| (t.to_string(), m.to_string(), e.to_string()))
        .collect()
    }
}

struct FakeGrader {
    approved: AtomicBool,
    fail: AtomicBool,
    graded: Mutex<Vec<(PathBuf, bool)>>,
    faked: Mutex<Vec<bool>>,
}

fn step(verdict: Verdict, output: &str) -> StepResult {
    StepResult {
        id: "clippy".to_string(),
        layer: None,
        verdict,
        exit: Some(if verdict == Verdict::Pass { 0 } else { 1 }),
        ms: 1,
        output: output.to_string(),
        output_cut: false,
    }
}

impl Grader for FakeGrader {
    fn ready(&self, _project: &Path, set: &str) -> Result<(), String> {
        if self.approved.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(format!("{set} is not approved"))
        }
    }

    fn grade(&self, _project: &Path, worktree: &Path, set: &str) -> Result<RunResult, String> {
        self.faked
            .lock()
            .unwrap()
            .push(worktree.join("tests/fakes/tool").exists());
        if self.fail.load(Ordering::SeqCst) {
            return Err("the gate is running checks".to_string());
        }
        let has = worktree.join(SUBJECT).exists();
        self.graded
            .lock()
            .unwrap()
            .push((worktree.to_path_buf(), has));
        let s = if has {
            step(Verdict::Pass, "ok")
        } else {
            step(
                Verdict::Fail,
                " --> src/a.rs:3:9\n  = note: `#[deny(clippy::needless_borrow)]` on by default\n",
            )
        };
        Ok(RunResult {
            set: set.to_string(),
            verdict: s.verdict,
            ms: 1,
            sandboxed: true,
            network: false,
            steps: vec![s],
        })
    }
}

pub(super) struct Rig {
    pub dir: PathBuf,
    pub(super) now: Arc<AtomicI64>,
    pub(super) checks: Arc<ChecksOps>,
    pub(super) inbox: Arc<InboxOps>,
    pub(super) brain: Arc<FakeBrain>,
    trees: Arc<FakeTrees>,
    grader: Arc<FakeGrader>,
}

impl Rig {
    pub(super) fn project(&self) -> String {
        self.dir.join("project").display().to_string()
    }

    pub(super) fn call(
        &self,
        tier: Tier,
        op: &str,
        args: Value,
    ) -> Result<Value, notchling_local_api::ApiError> {
        self.checks.call(&caller(tier), op, &args)
    }

    pub(super) fn wait(&self) {
        assert!(self.checks.wait_evals(std::time::Duration::from_secs(20)));
    }
}

pub(super) fn rig(name: &str, approved: bool) -> Rig {
    rig_in(name, approved, "trials")
}

fn rig_in(name: &str, approved: bool, trials: &str) -> Rig {
    rig_with(name, approved, trials, Arc::new(Pool), None)
}

pub(super) fn rig_with(
    name: &str,
    approved: bool,
    trials: &str,
    picker: Arc<dyn crate::checks_mistakes_build::Picker>,
    custom_grader: Option<Arc<dyn Grader>>,
) -> Rig {
    let dir = temp(name);
    let now = Arc::new(AtomicI64::new(T0));
    let n = now.clone();
    let clock: crate::checks_ops::Clock = Arc::new(move || n.load(Ordering::SeqCst));
    let checks = ChecksOps::with_data(clock.clone(), Some(&dir.join("data")), None);
    checks.offers.set_temp_roots(Vec::new());
    let inbox = InboxOps::with_clock(dir.join("inbox"), Arc::new(FakeRoom::default()), clock);
    checks.link_inbox(inbox.clone());
    let brain = Arc::new(FakeBrain::default());
    let trees = Arc::new(FakeTrees::default());
    *trees.user_home.lock().unwrap() = Some(dir.join("home"));
    checks.link_builder(brain.clone(), trees.clone(), picker);
    let grader = Arc::new(FakeGrader {
        approved: AtomicBool::new(approved),
        fail: AtomicBool::new(false),
        graded: Mutex::new(Vec::new()),
        faked: Mutex::new(Vec::new()),
    });
    checks.link_evals(custom_grader.unwrap_or_else(|| grader.clone()));
    let _ = checks.evals.trials_root.set(dir.join(trials));
    let project = dir.join("project");
    std::fs::create_dir_all(project.join(".claude/rules")).unwrap();
    std::fs::write(project.join(SUBJECT), "Never borrow needlessly.").unwrap();
    let eval = project.join(".notchling/evals/no-borrow");
    std::fs::create_dir_all(&eval).unwrap();
    std::fs::write(
        eval.join("eval.json"),
        format!(r#"{{"task":"Add a parser.","start":"main","subject":"{SUBJECT}","grade":{{"set":"fast"}},"trials":5}}"#),
    )
    .unwrap();
    std::fs::write(dir.join("home/.claude/CLAUDE.md"), "USER RULE").unwrap();
    Rig {
        dir,
        now,
        checks,
        inbox,
        brain,
        trees,
        grader,
    }
}

#[test]
fn evals_ops_have_their_tiers() {
    let r = rig("tiers", true);
    assert_eq!(
        r.checks.spec(ops::CHECKS_EVALS_LIST),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_EVALS_RUN),
        Some(OpSpec::AGENT_ACTS)
    );
}

#[test]
fn an_agent_run_waits_for_run_it_then_a_toolable_verdict_raises_the_check_card() {
    let r = rig("agent", true);
    let reply = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap();
    let run = reply["run"]["run"].as_str().unwrap().to_string();
    assert_eq!(reply["run"]["state"], "asked");
    assert_eq!(reply["run"]["model"], "opus");
    assert_eq!(reply["run"]["tool"], "claude");
    let card = card_id(&run);
    assert_eq!(reply["run"]["card"], json!(card));
    assert!(r.brain.seen.lock().unwrap().is_empty());
    r.inbox.decide(&card, ActionId::Choice1, "mac").unwrap();
    r.wait();
    let seen = r.brain.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 10);
    for args in &seen {
        assert_eq!(args[0], "claude");
        assert!(args.contains(&"--clean".to_string()));
        assert!(!args.join(" ").contains("USER RULE"));
    }
    let graded = r.grader.graded.lock().unwrap().clone();
    let with: Vec<bool> = graded
        .iter()
        .filter(|(p, _)| p.display().to_string().contains("-with-"))
        .map(|(_, has)| *has)
        .collect();
    let without: Vec<bool> = graded
        .iter()
        .filter(|(p, _)| p.display().to_string().contains("-without-"))
        .map(|(_, has)| *has)
        .collect();
    assert_eq!(with, vec![true; 5]);
    assert_eq!(without, vec![false; 5]);
    let added = r.trees.added.lock().unwrap().clone();
    assert!(added.iter().all(|(_, base)| base == "main"));
    assert_eq!(r.trees.removed.lock().unwrap().len(), 10);
    let list = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_LIST,
            json!({"path": r.project()}),
        )
        .unwrap();
    assert_eq!(list["evals"][0]["id"], "no-borrow");
    let done = &list["runs"][0];
    assert_eq!(done["state"], "done");
    assert_eq!(done["verdict"], "toolable");
    assert_eq!(done["fingerprint"], "clippy:needless_borrow");
    assert_eq!(done["results"]["with"]["pass"], 5);
    assert_eq!(done["results"]["without"]["pass"], 0);
    assert_eq!(done["cost"]["tokens"], 10_000);
    let rule_card = crate::checks_mistakes::card_id(&r.project(), "clippy:needless_borrow");
    assert_eq!(done["card"], json!(rule_card));
    assert!(r
        .inbox
        .items()
        .iter()
        .any(|i| i.id == rule_card && i.state == State::Open));
}

#[test]
fn not_now_declines_and_the_user_runs_at_once() {
    let r = rig("user", true);
    let asked = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow", "trials": 5}),
        )
        .unwrap();
    let card = asked["run"]["card"].as_str().unwrap().to_string();
    r.inbox.decide(&card, ActionId::Choice2, "mac").unwrap();
    let list = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_LIST,
            json!({"path": r.project()}),
        )
        .unwrap();
    assert_eq!(list["runs"][0]["state"], "declined");
    let started = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow", "trials": 5}),
        )
        .unwrap();
    assert_ne!(started["run"]["state"], "asked");
    r.wait();
    let list = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_LIST,
            json!({"path": r.project()}),
        )
        .unwrap();
    let done = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|run| run["state"] == "done")
        .unwrap()
        .clone();
    assert_eq!(done["verdict"], "toolable");
    assert_eq!(r.brain.seen.lock().unwrap().len(), 10);
}

#[test]
fn a_trial_of_an_eval_is_no_session_of_the_users() {
    use notchling_engine::sessions::own_runs::is_own_run;
    let root = crate::checks_evals::default_trials_root();
    let root = root.file_name().and_then(|n| n.to_str()).unwrap();
    let r = rig_in("own-run", true, root);
    r.call(
        Tier::App,
        ops::CHECKS_EVALS_RUN,
        json!({"path": r.project(), "eval": "no-borrow", "trials": 5}),
    )
    .unwrap();
    r.wait();
    let seen = r.brain.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 10);
    for args in &seen {
        let at = args.iter().position(|a| a == "--folder").unwrap();
        assert!(is_own_run(&args[at + 1]), "{}", args[at + 1]);
    }
}

#[test]
fn an_unapproved_grade_set_or_a_missing_eval_is_refused() {
    let r = rig("refused", false);
    let err = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NeedsApproval);
    let err = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "missing"}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    let err = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow", "trials": 0}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    r.grader.approved.store(true, Ordering::SeqCst);
    let err = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow", "trials": 4}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(r.brain.seen.lock().unwrap().is_empty());
}

#[test]
fn only_known_fingerprints_become_prints() {
    assert_eq!(
        print_of("clippy:needless_borrow").map(|p| p.key),
        Some("clippy:needless_borrow".to_string())
    );
    assert!(print_of("nothing").is_none());
}

fn ask(r: &Rig) -> String {
    let reply = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap();
    reply["run"]["run"].as_str().unwrap().to_string()
}

fn run_row(r: &Rig, run: &str) -> Value {
    let list = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_LIST,
            json!({"path": r.project()}),
        )
        .unwrap();
    list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["run"] == run)
        .unwrap()
        .clone()
}

#[test]
fn a_failed_grade_keeps_the_trial_cost_and_makes_the_verdict_unclear() {
    let r = rig("grade-fails", true);
    r.grader.fail.store(true, Ordering::SeqCst);
    let reply = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap();
    let run = reply["run"]["run"].as_str().unwrap().to_string();
    r.wait();
    let done = run_row(&r, &run);
    assert_eq!(done["state"], "done");
    assert_eq!(done["verdict"], "unclear");
    assert_eq!(done["cost"]["tokens"], 10_000);
    assert_eq!(done["cost"]["runnerSecs"], 120.0);
}

#[test]
fn run_it_refuses_a_changed_eval() {
    let r = rig("changed", true);
    let run = ask(&r);
    std::fs::write(
        r.dir.join("project").join(SUBJECT),
        "Borrow whenever you like.",
    )
    .unwrap();
    r.inbox
        .decide(&card_id(&run), ActionId::Choice1, "mac")
        .ok();
    r.wait();
    assert!(r.brain.seen.lock().unwrap().is_empty());
    let row = run_row(&r, &run);
    assert_eq!(row["state"], "failed");
    assert!(row["error"].as_str().unwrap().contains("changed"));
    let card = r.inbox.own_item(&card_id(&run)).unwrap();
    assert_eq!(
        card.note.as_deref(),
        Some(notchling_locale::inbox::refused_eval_changed())
    );
}

#[test]
fn not_now_closes_a_card_whose_run_was_refused() {
    let r = rig("changed-not-now", true);
    let run = ask(&r);
    let card = card_id(&run);
    std::fs::write(
        r.dir.join("project").join(SUBJECT),
        "Borrow whenever you like.",
    )
    .unwrap();
    r.inbox.decide(&card, ActionId::Choice1, "mac").ok();
    let reply = r.inbox.decide(&card, ActionId::Choice2, "mac").unwrap();
    assert!(reply.answered);
    assert_ne!(
        r.inbox.own_item(&card).unwrap().state,
        notchling_engine::inbox::State::Open
    );
    assert_eq!(run_row(&r, &run)["state"], "failed");
}

#[test]
fn run_it_refuses_a_set_no_longer_approved() {
    let r = rig("unapproved-later", true);
    let run = ask(&r);
    r.grader.approved.store(false, Ordering::SeqCst);
    let err = r.checks.start_eval(&run).unwrap_err();
    assert_eq!(err.code, ErrorCode::NeedsApproval);
    r.wait();
    assert!(r.brain.seen.lock().unwrap().is_empty());
}

#[test]
fn a_run_starts_once() {
    let r = rig("once", true);
    let run = ask(&r);
    r.checks.start_eval(&run).unwrap();
    assert!(r.checks.start_eval(&run).is_err());
    r.wait();
    assert!(r.checks.start_eval(&run).is_err());
    r.wait();
    assert_eq!(r.brain.seen.lock().unwrap().len(), 10);
}

#[test]
fn an_app_run_that_cannot_start_is_marked_failed() {
    let r = rig("no-clone", true);
    std::fs::remove_dir_all(r.dir.join("project/.git")).unwrap();
    let err = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    let list = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_LIST,
            json!({"path": r.project()}),
        )
        .unwrap();
    let runs = list["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["state"], "failed");
    assert!(runs[0]["error"].is_string());
}

#[test]
fn trials_never_run_under_a_folder_with_rule_files() {
    let r = rig("ancestor-rule", true);
    let parent = r.dir.join("rules-above");
    std::fs::create_dir_all(&parent).unwrap();
    std::fs::write(parent.join("CLAUDE.md"), "PARENT RULE").unwrap();
    let checks = ChecksOps::with_data(Arc::new(|| T0), Some(&r.dir.join("data-above")), None);
    checks.link_builder(r.brain.clone(), r.trees.clone(), Arc::new(Pool));
    checks.link_evals(r.grader.clone());
    let _ = checks.evals.trials_root.set(parent.join("trials"));
    let reply = checks
        .call(
            &caller(Tier::App),
            ops::CHECKS_EVALS_RUN,
            &json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap();
    let run = reply["run"]["run"].as_str().unwrap().to_string();
    assert!(checks.wait_evals(std::time::Duration::from_secs(20)));
    assert!(r.brain.seen.lock().unwrap().is_empty());
    let list = checks
        .call(
            &caller(Tier::Agent),
            ops::CHECKS_EVALS_LIST,
            &json!({"path": r.project()}),
        )
        .unwrap();
    let done = &list["runs"][0];
    assert_eq!(done["run"], json!(run));
    assert_eq!(done["verdict"], "unclear");
    assert!(done["trialRows"][0]["error"]
        .as_str()
        .unwrap()
        .contains("CLAUDE.md"));
}

#[cfg(unix)]
#[test]
fn the_default_trials_folder_is_outside_home() {
    let root = crate::checks_evals::default_trials_root();
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        assert!(!root.starts_with(PathBuf::from(home)));
    }
    assert!(notchling_work::checks::evals::ancestor_rules(&root.join("x")).is_empty());
}

#[test]
fn an_agent_asking_twice_gets_one_card() {
    let r = rig("dedupe", true);
    let first = ask(&r);
    let second = ask(&r);
    assert_eq!(first, second);
    let cards = r
        .inbox
        .items()
        .iter()
        .filter(|i| i.id.starts_with(crate::checks_evals::CARD_PREFIX))
        .count();
    assert_eq!(cards, 1);
}

#[test]
fn fakes_are_laid_into_both_arms() {
    let r = rig("fakes", true);
    let project = r.dir.join("project");
    std::fs::create_dir_all(project.join("tests/fakes")).unwrap();
    std::fs::write(project.join("tests/fakes/tool"), "#!/bin/sh\n").unwrap();
    std::fs::write(
        project.join(".notchling/evals/no-borrow/eval.json"),
        format!(r#"{{"task":"Add a parser.","start":"main","subject":"{SUBJECT}","grade":{{"set":"fast"}},"fakes":["tests/fakes"]}}"#),
    )
    .unwrap();
    r.call(
        Tier::App,
        ops::CHECKS_EVALS_RUN,
        json!({"path": r.project(), "eval": "no-borrow"}),
    )
    .unwrap();
    r.wait();
    let faked = r.grader.faked.lock().unwrap().clone();
    assert_eq!(faked, vec![true; 10]);
}

#[test]
fn an_agent_asking_after_the_card_expired_gets_a_new_card() {
    let r = rig("expired", true);
    let first = ask(&r);
    r.now
        .fetch_add(7 * 86_400_000 + 1, std::sync::atomic::Ordering::SeqCst);
    let second = ask(&r);
    assert_ne!(first, second);
    let open = r
        .inbox
        .items()
        .iter()
        .any(|i| i.id == card_id(&second) && i.state == State::Open);
    assert!(open);
}

#[cfg(unix)]
fn set_mode(dir: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
fn rule_card_open(r: &Rig) -> bool {
    let rule_card = crate::checks_mistakes::card_id(&r.project(), "clippy:needless_borrow");
    r.inbox
        .items()
        .iter()
        .any(|i| i.id == rule_card && i.state == State::Open)
}

#[cfg(unix)]
#[test]
fn a_lost_trial_row_fails_the_run_and_raises_no_check_card() {
    let r = rig("lost-row", true);
    let store_dir = r.dir.join("data/checks");
    let hooked = store_dir.clone();
    *r.brain.on_call.lock().unwrap() = Some(Box::new(move |n| match n {
        1 => set_mode(&hooked, 0o555),
        10 => set_mode(&hooked, 0o755),
        _ => {}
    }));
    let reply = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap();
    let run = reply["run"]["run"].as_str().unwrap().to_string();
    r.wait();
    set_mode(&store_dir, 0o755);
    let row = run_row(&r, &run);
    assert_eq!(row["state"], "failed");
    assert!(row["error"].is_string());
    assert_eq!(row["trialRows"].as_array().unwrap().len(), 10);
    assert!(!rule_card_open(&r));
}

#[cfg(unix)]
#[test]
fn a_store_that_refuses_every_write_leaves_no_card_and_a_restart_fails_the_run() {
    let r = rig("store-down", true);
    let store_dir = r.dir.join("data/checks");
    let hooked = store_dir.clone();
    *r.brain.on_call.lock().unwrap() = Some(Box::new(move |n| {
        if n == 1 {
            set_mode(&hooked, 0o555);
        }
    }));
    let reply = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "no-borrow"}),
        )
        .unwrap();
    let run = reply["run"]["run"].as_str().unwrap().to_string();
    r.wait();
    set_mode(&store_dir, 0o755);
    assert_eq!(run_row(&r, &run)["state"], "running");
    assert!(!rule_card_open(&r));
    r.checks
        .evals_store()
        .unwrap()
        .stop_running("restarted")
        .unwrap();
    assert_eq!(run_row(&r, &run)["state"], "failed");
}

#[test]
fn a_judge_from_another_family_scores_each_trial_and_show_returns_the_run() {
    let r = rig("judge", true);
    let eval = r.dir.join("project/.notchling/evals/prose");
    std::fs::create_dir_all(&eval).unwrap();
    std::fs::write(
        eval.join("eval.json"),
        format!(r#"{{"task":"Add a parser.","subject":"{SUBJECT}","grade":{{"set":"fast"}},"judge":{{"tool":"agy","prompt":"Plain words."}}}}"#),
    )
    .unwrap();
    let started = r
        .call(
            Tier::App,
            ops::CHECKS_EVALS_RUN,
            json!({"path": r.project(), "eval": "prose"}),
        )
        .unwrap();
    let run = started["run"]["run"].as_str().unwrap().to_string();
    r.wait();
    let seen = r.brain.seen.lock().unwrap().clone();
    let judges: Vec<&Vec<String>> = seen.iter().filter(|a| a[0] == "agy").collect();
    assert_eq!(judges.len(), 10);
    assert_eq!(seen.iter().filter(|a| a[0] == "claude").count(), 10);
    for args in &judges {
        assert!(!args.contains(&"--write".to_string()));
        assert!(args.contains(&"gemini-4-carbon".to_string()));
    }
    let shown = r
        .call(Tier::Agent, ops::CHECKS_EVALS_SHOW, json!({"run": run}))
        .unwrap();
    let done = &shown["run"];
    assert_eq!(done["state"], "done");
    assert_eq!(done["judgeModel"], "agy gemini-4-carbon");
    assert_eq!(done["results"]["with"]["score"], 8.0);
    assert_eq!(done["results"]["without"]["score"], 8.0);
    assert_eq!(done["results"]["with"]["tokens"], 5_000);
    assert_eq!(done["cost"]["tokens"], 12_000);
    assert_eq!(done["verdict"], "toolable");
    assert_eq!(
        r.checks.spec(ops::CHECKS_EVALS_SHOW),
        Some(OpSpec::AGENT_READ)
    );
    assert!(r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_SHOW,
            json!({"run": "ev_nope"})
        )
        .is_err());
    assert!(r
        .call(Tier::Agent, ops::CHECKS_EVALS_SHOW, json!({}))
        .is_err());
}

fn judged(r: &Rig, judge: &str) -> Result<Value, notchling_local_api::ApiError> {
    let eval = r.dir.join("project/.notchling/evals/prose");
    std::fs::create_dir_all(&eval).unwrap();
    std::fs::write(
        eval.join("eval.json"),
        format!(r#"{{"task":"Add a parser.","subject":"{SUBJECT}","judge":{judge}}}"#),
    )
    .unwrap();
    r.call(
        Tier::App,
        ops::CHECKS_EVALS_RUN,
        json!({"path": r.project(), "eval": "prose"}),
    )
}

#[test]
fn a_judge_pick_never_keeps_a_model_or_effort_from_the_agent_family() {
    let eval = |judge: &str| {
        notchling_work::checks::evals::parse(
            "p",
            &format!(r#"{{"task":"t","subject":"a.md","judge":{judge}}}"#),
        )
        .unwrap()
    };
    let pick = |t: &str, m: &str, e: &str| (t.to_string(), m.to_string(), e.to_string());
    let claude = vec![pick("agy", "claude-sonnet-5-5", "high")];
    assert!(judge_pick(&eval(r#"{"tool":"agy"}"#), &claude).is_err());
    assert!(judge_pick(&eval(r#"{"tool":"agy"}"#), &[]).is_err());
    assert!(judge_pick(
        &eval(r#"{"tool":"codex"}"#),
        &[pick("agy", "gemini-4-carbon", "high")]
    )
    .is_err());
    let (_, model, effort) = judge_pick(
        &eval(r#"{"tool":"agy"}"#),
        &[pick("agy", "gemini-4-carbon", "high")],
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        (model.as_str(), effort.as_str()),
        ("gemini-4-carbon", "high")
    );
    let (_, model, effort) = judge_pick(&eval(r#"{"tool":"agy","model":"gpt-6.2-sol"}"#), &claude)
        .unwrap()
        .unwrap();
    assert_eq!((model.as_str(), effort.as_str()), ("gpt-6.2-sol", ""));
    assert!(judge_pick(
        &notchling_work::checks::evals::parse(
            "p",
            r#"{"task":"t","subject":"a.md","grade":{"set":"fast"}}"#
        )
        .unwrap(),
        &claude
    )
    .unwrap()
    .is_none());
}

#[test]
fn an_eval_whose_judge_has_no_other_family_model_is_refused_before_any_run() {
    let r = rig("judge-none", true);
    let err = judged(&r, r#"{"tool":"codex"}"#).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err
        .message
        .contains(&notchling_locale::settings::checks_evals_judge_none(
            "codex"
        )));
    assert!(r.brain.seen.lock().unwrap().is_empty());
    assert!(r.trees.added.lock().unwrap().is_empty());
    let listed = r
        .call(
            Tier::Agent,
            ops::CHECKS_EVALS_LIST,
            json!({"path": r.project()}),
        )
        .unwrap();
    assert!(listed["runs"].as_array().unwrap().is_empty());
}

#[test]
fn the_judge_never_sees_the_subject_file() {
    let r = rig("judge-blind", true);
    judged(&r, r#"{"tool":"agy"}"#).unwrap();
    r.wait();
    let saw = r.brain.judge_saw_subject.lock().unwrap().clone();
    assert_eq!(saw.len(), 10);
    assert!(saw.iter().all(|s| !s));
}

#[test]
fn a_score_from_a_judge_in_the_agent_family_is_dropped() {
    let r = rig("judge-family", true);
    *r.brain.judge_model.lock().unwrap() = Some("claude-sonnet-5-5".to_string());
    let started = judged(&r, r#"{"tool":"agy"}"#).unwrap();
    let run = started["run"]["run"].as_str().unwrap().to_string();
    r.wait();
    let shown = r
        .call(Tier::Agent, ops::CHECKS_EVALS_SHOW, json!({"run": run}))
        .unwrap();
    assert!(shown["run"]["results"]["with"]["score"].is_null());
    assert!(shown["run"]["results"]["without"]["score"].is_null());
}

#[test]
fn a_judge_brief_that_cannot_be_written_fails_the_start() {
    let r = rig("judge-file", true);
    let id = notchling_work::checks::evals::run_id("prose", T0);
    let blocker = r
        .dir
        .join("data")
        .join(crate::checks_evals::BRIEFS)
        .join(format!("{id}-judge.md"));
    std::fs::create_dir_all(&blocker).unwrap();
    let err = judged(&r, r#"{"tool":"agy"}"#).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert!(r.brain.seen.lock().unwrap().is_empty());
}
