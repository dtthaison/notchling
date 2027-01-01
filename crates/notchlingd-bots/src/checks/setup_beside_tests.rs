use super::setup_branch_tests::{builder, fill, job_in, set, subject, Set, FMT, PIN, POLICY};
use super::setup_commit_tests::{editor, folder_of, trees};
use super::setup_parts_review_tests::Pool;
use super::setup_queue::FILE;
use super::setup_queue_tests::{git, row};
use super::setup_room_tests::{linked_in, sweep, waiting};
use crate::checks_mistakes_build::Picker;
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::card_id;
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_engine::inbox::ActionId;
use notchling_local_api::{ops, ErrorCode};
use notchling_locale as t;
use notchling_work::checks::upgrades::{job, JobState, Jobs, Row};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(super) const LONG: Duration = Duration::from_secs(15);

pub(super) struct Held {
    job: String,
    then: Arc<dyn DelegateRunner>,
    entered: Mutex<Sender<()>>,
    go: Mutex<Receiver<()>>,
}

impl DelegateRunner for Held {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        if job_in(folder_of(args)) == self.job {
            self.entered.lock().unwrap().send(()).unwrap();
            self.go.lock().unwrap().recv_timeout(LONG).unwrap();
        }
        self.then.run(args)
    }
}

pub(super) struct Running {
    go: Sender<()>,
}

impl Running {
    pub(super) fn ends(self, s: &Set) {
        self.go.send(()).unwrap();
        settled(&s.ops);
    }
}

fn settled(ops: &ChecksOps) {
    let launcher = ops.mistakes.launcher.as_ref().unwrap();
    assert!(launcher.wait(LONG), "builder timed out");
}

pub(super) fn held(s: &Set, id: &str) -> (Arc<Held>, Receiver<()>, Running) {
    let (entered, enters) = channel();
    let (go, goes) = channel();
    let runner = Arc::new(Held {
        job: id.to_string(),
        then: builder(&s.plan),
        entered: Mutex::new(entered),
        go: Mutex::new(goes),
    });
    (runner, enters, Running { go })
}

fn until_runs(s: &mut Set, id: &str) -> Running {
    until_runs_on(s, id, Arc::new(Pool))
}

pub(super) fn until_runs_on(s: &mut Set, id: &str, pool: Arc<dyn Picker>) -> Running {
    let (runner, enters, running) = held(s, id);
    s.ops = linked_in(&s.r, runner, pool, trees(&s.r));
    s.ops.sweep_upgrades();
    enters.recv_timeout(LONG).expect("the job runs");
    running
}

pub(super) fn shown_waiting(s: &Set, id: &str) -> Value {
    let list = s.list();
    let shown = list["waiting"].as_array().unwrap();
    let found = shown.iter().find(|w| w["job"] == id);
    found.unwrap_or_else(|| panic!("{id} in {list}")).clone()
}

fn relinked(s: &mut Set, edit: impl Fn(&Path) -> i32 + Send + Sync + 'static) {
    s.ops = linked_in(&s.r, editor(edit), Arc::new(Pool), trees(&s.r));
}

pub(super) fn chain(s: &Set, ids: &[&String]) {
    let last = ids.last().unwrap();
    let want: Vec<String> = ids.iter().map(|id| subject(id)).collect();
    assert_eq!(s.commits(last), want);
    for id in ids {
        assert_eq!(row(&s.r, id).state, JobState::Filled, "{id}");
    }
    let setup = s.list()["setups"][0].clone();
    assert_eq!(setup["branch"], s.branch(last), "{setup}");
}

pub(super) fn waits(s: &Set, id: &str, reply: &Value) {
    assert_eq!(reply["upgrade"]["job"], id, "{reply}");
    assert_eq!(reply["upgrade"]["state"], "waiting", "{reply}");
    shown_waiting(s, id);
    assert_ne!(row_state(s, id), Some(JobState::Running));
}

pub(super) fn queued(s: &Set, id: &str) -> Vec<Value> {
    let kept = waiting(&s.r).into_iter().filter(|w| w.job == id);
    kept.map(|w| serde_json::to_value(w).unwrap()).collect()
}

pub(super) fn row_state(s: &Set, id: &str) -> Option<JobState> {
    let kept = Jobs::new(&s.r.data).get(&s.r.path(), id);
    kept.map(|row| row.state)
}

pub(super) fn change(s: &Set, id: &str, change: impl FnOnce(&mut Row)) {
    Jobs::new(&s.r.data)
        .put(&s.r.path(), job(id).unwrap(), |row| {
            change(row);
            Ok(())
        })
        .unwrap();
}

fn ask_alone(s: &Set, id: &str) -> String {
    let asked = s
        .ops
        .call(
            &agent_caller(),
            ops::CHECKS_UPGRADES_START,
            &json!({"path": s.r.path(), "job": id}),
        )
        .expect("a card");
    let card = asked["card"].as_str().unwrap().to_string();
    assert_eq!(card, card_id(&s.r.path(), id));
    card
}

fn says_start(s: &Set, card: &str) {
    let said = s.inbox().decide(card, ActionId::Choice1, "mac").unwrap();
    let kept = s.inbox().own_item(card).unwrap();
    assert!(said.answered, "{:?}", kept.note);
}

#[test]
fn a_retry_beside_a_running_job_waits_and_stands_on_it() {
    let mut s = set("beside-retry", &[PIN, POLICY, FMT]);
    let [first, failed, third] = [&s.order[0], &s.order[1], &s.order[2]].map(String::clone);
    s.plan_fails(&failed);
    let running = until_runs(&mut s, &third);
    assert_eq!(row(&s.r, &failed).state, JobState::Failed);
    s.plan_works();
    let reply = s.answer(&failed, "start").expect("it waits");
    waits(&s, &failed, &reply);
    let again = s.answer(&failed, "start").expect("it still waits");
    waits(&s, &failed, &again);
    assert_eq!(queued(&s, &failed).len(), 1);
    running.ends(&s);
    chain(&s, &[&first, &third, &failed]);
    assert_eq!(row(&s.r, &failed).setup.as_deref(), Some(s.id.as_str()));
}

#[test]
fn a_waiting_job_started_by_hand_beside_a_running_one_keeps_waiting() {
    let mut s = set("beside-waiting", &[PIN, POLICY, FMT]);
    let [first, second, third] = [&s.order[0], &s.order[1], &s.order[2]].map(String::clone);
    let running = until_runs(&mut s, &first);
    let reply = s.answer(&third, "start").expect("it waits");
    waits(&s, &third, &reply);
    let left: Vec<String> = waiting(&s.r).into_iter().map(|w| w.job).collect();
    assert!(left.contains(&second) && left.contains(&third), "{left:?}");
    running.ends(&s);
    chain(&s, &[&first, &second, &third]);
}

#[test]
fn a_job_started_by_hand_from_the_queue_holds_back_the_others() {
    let mut s = set("beside-by-hand", &[PIN, POLICY]);
    let [first, second] = [&s.order[0], &s.order[1]].map(String::clone);
    let (runner, enters, running) = held(&s, &second);
    s.ops = linked_in(&s.r, runner, Arc::new(Pool), trees(&s.r));
    s.answer(&second, "start").expect("started");
    enters.recv_timeout(LONG).expect("the job runs");
    let reply = s.answer(&first, "start").expect("it waits");
    waits(&s, &first, &reply);
    running.ends(&s);
    chain(&s, &[&second, &first]);
}

#[test]
fn a_start_card_allowed_beside_a_running_job_waits_too() {
    let mut s = set("beside-card", &[PIN, POLICY, FMT]);
    let [first, failed, third] = [&s.order[0], &s.order[1], &s.order[2]].map(String::clone);
    s.plan_fails(&failed);
    let running = until_runs(&mut s, &third);
    s.plan_works();
    let card = ask_alone(&s, &failed);
    says_start(&s, &card);
    assert_ne!(row_state(&s, &failed), Some(JobState::Running));
    assert_eq!(queued(&s, &failed).len(), 1);
    running.ends(&s);
    chain(&s, &[&first, &third, &failed]);
}

#[test]
fn a_retry_waits_until_the_commit_before_it_is_read() {
    let s = set("beside-unread", &[PIN, POLICY]);
    let [first, failed] = [&s.order[0], &s.order[1]];
    s.plan_fails(failed);
    s.run_all();
    s.plan_works();
    let parent = git(&s.r.project, &["rev-parse", "origin/HEAD"]);
    change(&s, first, |row| {
        row.state = JobState::Failed;
        row.unread = serde_json::from_value(json!({ "base": parent })).unwrap();
    });
    let reply = s.answer(failed, "start").expect("it waits");
    waits(&s, failed, &reply);
    sweep(&s.ops);
    chain(&s, &[first, failed]);
}

#[test]
fn a_retry_the_queue_cannot_take_is_refused_in_plain_words() {
    let mut s = set("beside-refused", &[PIN, POLICY, FMT]);
    let [_, failed, third] = [&s.order[0], &s.order[1], &s.order[2]].map(String::clone);
    s.plan_fails(&failed);
    let running = until_runs(&mut s, &third);
    s.plan_works();
    for id in [&failed, &third] {
        change(&s, id, |row| row.setup = Some("a-card-long-gone".into()));
    }
    let before = row(&s.r, &failed);
    let refused = s.answer(&failed, "start").unwrap_err();
    let gone = "that waiting job's consent card was not found";
    let said = t::settings::checks_upgrades_cannot_wait(gone);
    assert_eq!(
        (refused.code, refused.message),
        (ErrorCode::BadRequest, said)
    );
    assert_eq!(row(&s.r, &failed), before);
    assert!(queued(&s, &failed).is_empty());
    let file = s.r.data.join(FILE);
    std::fs::write(&file, "damaged").unwrap();
    let spec = job(&failed).unwrap();
    let unread = s.ops.wait_behind(&s.r.path(), spec, None, (&s.id, None));
    let unread = unread.expect_err("the queue cannot be read");
    assert_eq!(unread.code, ErrorCode::Internal);
    assert!(unread.message.contains("does not parse"), "{unread:?}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "damaged");
    std::fs::write(&file, "[]").unwrap();
    running.ends(&s);
}

#[test]
fn the_tool_named_for_a_start_that_waits_is_kept() {
    let mut s = set("beside-tool", &[PIN, POLICY]);
    let [first, failed] = [&s.order[1], &s.order[0]].map(String::clone);
    s.plan_fails(&failed);
    let running = until_runs(&mut s, &first);
    let start = |tool: &str| {
        let args = json!({"path": s.r.path(), "job": failed, "answer": "start", "tool": tool});
        s.ops
            .call(&app_caller(), ops::CHECKS_UPGRADES_ANSWER, &args)
    };
    let refused = start("nothing-we-know").unwrap_err();
    assert!(refused.message.contains("nothing-we-know"), "{refused:?}");
    assert!(queued(&s, &failed).is_empty());
    let reply = start("codex").expect("it waits");
    waits(&s, &failed, &reply);
    assert_eq!(queued(&s, &failed)[0]["tool"], "codex");
    running.ends(&s);
}

fn not_ready(s: &Set, id: &str, stands_on: &str) {
    let ended = row(&s.r, id);
    assert_eq!(ended.state, JobState::Unfilled);
    let said = ended.builder.unwrap().error.unwrap_or_default();
    assert_eq!(said, t::settings::checks_upgrades_lost(stands_on));
    let setup = s.list()["setups"][0].clone();
    assert_eq!(setup["branch"], s.branch(stands_on), "{setup}");
}

#[test]
fn a_commit_that_left_the_earlier_work_behind_is_not_ready() {
    let mut s = set("beside-reset", &[PIN, POLICY, FMT]);
    let [first, second, third] = [&s.order[0], &s.order[1], &s.order[2]].map(String::clone);
    let resets = second.clone();
    relinked(&mut s, move |folder| {
        let id = job_in(folder);
        if id == resets {
            git(folder, &["reset", "-q", "--hard", "origin/HEAD"]);
        }
        fill(folder, id);
        if id == resets {
            git(folder, &["add", "-A"]);
            git(folder, &["commit", "-q", "-m", "all by itself"]);
        }
        0
    });
    sweep(&s.ops);
    let ended = row(&s.r, &second);
    assert_eq!(ended.state, JobState::Unfilled);
    let said = ended.builder.unwrap().error.unwrap_or_default();
    let base = &s.head(&first)[..7];
    assert_eq!(
        said,
        t::settings::checks_upgrades_off_base_held(base, &first)
    );
    chain(&s, &[&first, &third]);
    let head = s.head(&second);
    let landed = Jobs::new(&s.r.data).landed(&|_| true, &[(5, head)], 9);
    assert_eq!(landed, Ok(Vec::new()));
}

#[test]
fn an_edit_that_removes_an_earlier_item_is_not_ready() {
    let mut s = set("beside-removes", &[PIN, POLICY]);
    let [first, second] = [&s.order[0], &s.order[1]].map(String::clone);
    let removes = second.clone();
    relinked(&mut s, move |folder| {
        let id = job_in(folder);
        if id == removes {
            for name in ["rust-toolchain.toml", "deny.toml"] {
                let _ = std::fs::remove_file(folder.join(name));
            }
        }
        fill(folder, id);
        0
    });
    sweep(&s.ops);
    not_ready(&s, &second, &first);
}

#[test]
fn work_that_was_put_off_may_be_missing_from_the_next_commit() {
    let mut s = set("beside-put-off", &[PIN, POLICY]);
    let [first, second] = [&s.order[0], &s.order[1]].map(String::clone);
    let (data, path, gone) = (s.r.data.clone(), s.r.path(), first.clone());
    relinked(&mut s, move |folder| {
        let id = job_in(folder);
        if id != gone {
            for name in ["rust-toolchain.toml", "deny.toml"] {
                let _ = std::fs::remove_file(folder.join(name));
            }
            let put_off = |row: &mut Row| {
                row.state = JobState::Declined;
                Ok(())
            };
            Jobs::new(&data)
                .put(&path, job(&gone).unwrap(), put_off)
                .unwrap();
        }
        fill(folder, id);
        0
    });
    sweep(&s.ops);
    let ended = row(&s.r, &second);
    assert_eq!(ended.state, JobState::Filled, "{:?}", ended.builder);
}

#[test]
fn a_job_alone_that_lost_the_commit_it_started_from_names_it() {
    let mut s = set("beside-alone-reset", &[PIN]);
    let root = git(&s.r.project, &["rev-parse", "origin/HEAD"]);
    let tree = format!("{root}^{{tree}}");
    let other = git(&s.r.project, &["commit-tree", &tree, "-m", "elsewhere"]);
    relinked(&mut s, move |folder| {
        git(folder, &["reset", "-q", "--hard", &other]);
        fill(folder, job_in(folder));
        0
    });
    sweep(&s.ops);
    let ended = row(&s.r, PIN);
    assert_eq!(ended.state, JobState::Unfilled);
    let said = ended.builder.unwrap().error.unwrap_or_default();
    assert_eq!(said, t::settings::checks_upgrades_off_base(&root[..7]));
}

#[test]
fn a_branch_from_a_commit_the_project_dropped_is_not_built_on() {
    let s = set("beside-force-move", &[PIN, POLICY, FMT]);
    let [first, second, third] = [&s.order[0], &s.order[1], &s.order[2]];
    s.run_one();
    s.run_one();
    let dropped = git(&s.r.project, &["rev-parse", "origin/HEAD"]);
    let tree = format!("{dropped}^{{tree}}");
    let moved = git(&s.r.project, &["commit-tree", &tree, "-m", "rewritten"]);
    git(
        &s.r.project,
        &["update-ref", "refs/remotes/origin/main", &moved],
    );
    s.run_one();
    assert_eq!(s.commits(third), [subject(third)]);
    let built = row(&s.r, third);
    assert_eq!(built.state, JobState::Filled, "{:?}", built.builder);
    let said = t::settings::checks_upgrades_gone(&s.branch(second));
    assert_eq!(built.error, Some(said));
    assert!(s.commits(second).contains(&subject(first)));
}

#[test]
fn a_job_asked_for_alone_after_its_setup_belongs_to_no_setup() {
    let s = set("beside-alone", &[PIN, POLICY]);
    let [first, failed] = [&s.order[0], &s.order[1]];
    s.plan_fails(failed);
    s.run_all();
    s.plan_works();
    let card = ask_alone(&s, failed);
    says_start(&s, &card);
    settled(&s.ops);
    let alone = row(&s.r, failed);
    assert_eq!(alone.state, JobState::Filled, "{:?}", alone.builder);
    assert_eq!(alone.setup, None);
    assert_eq!(s.commits(failed), [subject(failed)]);
    let setup = s.list()["setups"][0].clone();
    assert_eq!(setup["branch"], s.branch(first), "{setup}");
    let jobs = setup["jobs"].as_array().unwrap();
    let old = jobs.iter().find(|j| j["job"] == failed.as_str()).unwrap();
    assert_eq!(old["state"], "replaced", "{setup}");
    assert_eq!(old["error"], t::inbox::checks_setup_alone(), "{setup}");
    let notice = s.notice();
    assert!(notice.contains(t::inbox::checks_setup_alone()), "{notice}");
}
