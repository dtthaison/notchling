use super::setup_commit_tests::{editor, trees};
use super::setup_parts_review_tests::{FakeBuilder, Gate, Pool, Rig};
use super::setup_queue_tests::{allow, git, mark_started, real_rig, row};
use super::setup_room_tests::{linked_in, sweep, waiting};
use crate::checks_ops::ChecksOps;
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_local_api::ops;
use notchling_locale as t;
use notchling_work::checks::upgrades::{branch_for, job, JobState, Jobs, FILE};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

pub(super) const FMT: &str = "rust.rustfmt";
pub(super) const POLICY: &str = "rust.cargo-deny";
pub(super) const PIN: &str = "rust.toolchain-pin";

pub(super) fn fill(folder: &Path, id: &str) {
    let (name, text) = match id {
        PIN => ("rust-toolchain.toml", "[toolchain]\nchannel = \"1.99.1\"\n"),
        POLICY => ("deny.toml", "[bans]\n"),
        _ => ("rustfmt.toml", "max_width = 100\n"),
    };
    std::fs::write(folder.join(name), text).unwrap();
}

pub(super) fn job_in(folder: &Path) -> &'static str {
    let name = folder.file_name().unwrap().to_string_lossy().to_string();
    [FMT, POLICY, PIN]
        .into_iter()
        .find(|id| name.contains(&branch_for(id).replace('/', "-")))
        .unwrap()
}

#[derive(Default)]
pub(super) struct Plan {
    fail: Mutex<Vec<String>>,
    idle: Mutex<Vec<String>>,
    both: Mutex<Vec<String>>,
}

pub(super) fn builder(plan: &Arc<Plan>) -> Arc<dyn DelegateRunner> {
    let plan = plan.clone();
    editor(move |folder| {
        let id = job_in(folder);
        let told = |list: &Mutex<Vec<String>>| list.lock().unwrap().iter().any(|j| j == id);
        if told(&plan.idle) {
            return 0;
        }
        if told(&plan.fail) {
            return 1;
        }
        fill(folder, id);
        if told(&plan.both) {
            fill(folder, POLICY);
            fill(folder, PIN);
        }
        0
    })
}

pub(super) struct Set {
    pub(super) r: Rig,
    pub(super) ops: Arc<ChecksOps>,
    pub(super) plan: Arc<Plan>,
    pub(super) order: Vec<String>,
    pub(super) id: String,
}

pub(super) fn set(tag: &str, jobs: &[&str]) -> Set {
    let r = real_rig(tag, &[], &FakeBuilder::new(0, Gate::open()), false);
    git(&r.project, &["config", "user.name", "Ada"]);
    git(&r.project, &["config", "user.email", "ada@example.com"]);
    git(
        &r.project,
        &["remote", "add", "origin", "https://github.com/o/r.git"],
    );
    let (id, _) = allow(&r, jobs);
    let order = waiting(&r).into_iter().map(|w| w.job).collect();
    let plan = Arc::new(Plan::default());
    let ops = linked_in(&r, builder(&plan), Arc::new(Pool), trees(&r));
    Set {
        r,
        ops,
        plan,
        order,
        id,
    }
}

impl Set {
    pub(super) fn run_all(&self) {
        while !waiting(&self.r).is_empty() {
            self.run_one();
        }
    }

    pub(super) fn run_one(&self) {
        let left = waiting(&self.r).len();
        let acting = self.r.acting.clone();
        acting.store(true, Ordering::SeqCst);
        let runner = builder(&self.plan);
        let stop = acting.clone();
        let once = editor(move |folder| {
            stop.store(false, Ordering::SeqCst);
            let args = ["--folder".to_string(), folder.display().to_string()];
            runner.run(&args).0
        });
        let ops = self.r.linked(
            once,
            Arc::new(move || acting.load(Ordering::SeqCst)),
            trees(&self.r),
        );
        sweep(&ops);
        assert_eq!(waiting(&self.r).len(), left - 1, "one job at a time");
        self.r.clock.fetch_add(60_000, Ordering::SeqCst);
    }

    pub(super) fn plan_fails(&self, id: &str) {
        self.plan.fail.lock().unwrap().push(id.to_string());
    }

    pub(super) fn plan_does_all(&self, id: &str) {
        self.plan.both.lock().unwrap().push(id.to_string());
    }

    pub(super) fn plan_works(&self) {
        self.plan.fail.lock().unwrap().clear();
    }

    pub(super) fn head(&self, id: &str) -> String {
        row(&self.r, id).builder.unwrap().head.unwrap()
    }

    pub(super) fn branch(&self, id: &str) -> String {
        row(&self.r, id).builder.unwrap().branch
    }

    pub(super) fn commits(&self, id: &str) -> Vec<String> {
        let range = format!("origin/HEAD..{}", self.branch(id));
        let out = git(
            &self.r.project,
            &["log", "--reverse", "--format=%s", &range],
        );
        out.lines().map(str::to_string).collect()
    }

    fn parent(&self, id: &str) -> String {
        let own = format!("{}^", self.head(id));
        git(&self.r.project, &["rev-parse", &own])
    }

    fn saved(&self, id: &str) -> Value {
        let bytes = std::fs::read(self.r.data.join(FILE)).unwrap();
        let rows: Vec<Value> = serde_json::from_slice(&bytes).unwrap();
        rows.into_iter().find(|r| r["job"] == id).unwrap()
    }

    pub(super) fn forget_bases(&self) {
        let file = self.r.data.join(FILE);
        let mut rows: Vec<Value> = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        for row in &mut rows {
            row.as_object_mut().unwrap().remove("base");
        }
        std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
    }

    pub(super) fn list(&self) -> Value {
        self.ops
            .call(
                &agent_caller(),
                ops::CHECKS_UPGRADES_LIST,
                &json!({"path": self.r.path()}),
            )
            .expect("a list")
    }

    fn run_of(&self, id: &str) -> Value {
        let runs = self.list()["runs"].clone();
        let mut runs = runs.as_array().unwrap().iter();
        runs.find(|r| r["job"] == id).unwrap().clone()
    }

    pub(super) fn answer(
        &self,
        id: &str,
        with: &str,
    ) -> Result<Value, notchling_local_api::ApiError> {
        self.ops.call(
            &app_caller(),
            ops::CHECKS_UPGRADES_ANSWER,
            &json!({"path": self.r.path(), "job": id, "answer": with}),
        )
    }

    pub(super) fn inbox(&self) -> &Arc<InboxOps> {
        self.ops.gate.inbox.get().unwrap()
    }

    pub(super) fn notice(&self) -> String {
        self.ops.note_setup_ends();
        let id = format!("checks-setup:{}", self.id);
        self.inbox().own_item(&id).expect("a notice").detail
    }

    fn drop_branch(&self, id: &str) {
        let built = row(&self.r, id).builder.unwrap();
        let folder = built.folder.as_str();
        git(&self.r.project, &["worktree", "remove", "--force", folder]);
        git(&self.r.project, &["branch", "-q", "-D", &built.branch]);
    }

    fn has_branch(&self, branch: &str) -> bool {
        !git(&self.r.project, &["branch", "--list", branch]).is_empty()
    }

    pub(super) fn says_pull(&self, ids: &[&str], number: u64) {
        let jobs = Jobs::new(&self.r.data);
        for id in ids {
            jobs.put(&self.r.path(), job(id).unwrap(), |row| {
                row.pull_url = Some(format!("https://github.com/o/r/pull/{number}"));
                if let Some(builder) = row.builder.as_mut() {
                    builder.pull = Some(number);
                }
                Ok(())
            })
            .unwrap();
        }
    }
}

pub(super) fn subject(id: &str) -> String {
    format!("upgrade {id}")
}

#[test]
fn the_second_ready_job_starts_from_the_first_and_its_branch_holds_both() {
    let s = set("branch-two", &[PIN, POLICY]);
    sweep(&s.ops);
    let [first, second] = [&s.order[0], &s.order[1]];
    for id in &s.order {
        let built = row(&s.r, id);
        assert_eq!(built.state, JobState::Filled, "{:?}", built.builder);
    }
    assert_eq!(s.commits(first), [subject(first)]);
    assert_eq!(s.commits(second), [subject(first), subject(second)]);
    assert_eq!(s.saved(second)["base"]["commit"], s.head(first));
    let range = format!("{}..{}", s.head(first), s.head(second));
    let own = git(&s.r.project, &["diff", "--name-only", &range]);
    assert_eq!(own.lines().count(), 1, "{own}");
}

#[test]
fn a_job_gets_no_credit_for_the_commits_of_the_one_before_it() {
    let s = set("branch-credit", &[PIN, POLICY]);
    let [first, second] = [&s.order[0], &s.order[1]];
    s.plan.idle.lock().unwrap().push(second.clone());
    sweep(&s.ops);
    let idle = row(&s.r, second);
    assert_eq!(idle.state, JobState::Unfilled);
    let built = idle.builder.unwrap();
    assert_eq!(built.head, Some(s.head(first)));
    assert_eq!(
        built.error.as_deref(),
        Some(t::settings::checks_upgrades_no_commit())
    );
}

#[test]
fn a_job_judged_later_is_compared_with_what_it_started_from() {
    let s = set("branch-judged-later", &[PIN, POLICY]);
    s.run_one();
    let [first, second] = [&s.order[0], &s.order[1]];
    s.plan.idle.lock().unwrap().push(second.clone());
    s.run_one();
    let spec = job(second).unwrap();
    let head = s.head(first);
    let ended = row(&s.r, second).builder.unwrap();
    let again = [
        "worktree",
        "add",
        "-q",
        "-b",
        &ended.branch,
        &ended.folder,
        &head,
    ];
    git(&s.r.project, &again);
    Jobs::new(&s.r.data)
        .put(&s.r.path(), spec, |row| {
            row.state = JobState::Failed;
            row.unread = serde_json::from_value(json!({})).unwrap();
            Ok(())
        })
        .unwrap();
    sweep(&s.ops);
    let judged = row(&s.r, second);
    assert_eq!(judged.state, JobState::Unfilled);
    let built = judged.builder.unwrap();
    assert_eq!(built.head, Some(head));
    assert_eq!(
        built.error.as_deref(),
        Some(t::settings::checks_upgrades_no_commit())
    );
}

#[test]
fn a_failed_job_adds_nothing_to_the_ones_after_it() {
    let s = set("branch-gap", &[PIN, POLICY, FMT]);
    let [first, failed, third] = [&s.order[0], &s.order[1], &s.order[2]];
    s.plan_fails(failed);
    sweep(&s.ops);
    assert_eq!(row(&s.r, failed).state, JobState::Failed);
    assert_eq!(s.parent(third), s.head(first));
    assert_eq!(s.commits(third), [subject(first), subject(third)]);
    let setup = s.list()["setups"][0].clone();
    assert_eq!(setup["branch"], s.branch(third), "{setup}");
    assert!(setup.get("pull").is_none(), "{setup}");
}

#[test]
fn a_gone_branch_starts_the_next_job_from_the_project_and_says_so() {
    let s = set("branch-gone", &[PIN, POLICY]);
    let [first, second] = [&s.order[0], &s.order[1]];
    s.run_one();
    let gone = s.branch(first);
    s.drop_branch(first);
    s.run_one();
    let built = row(&s.r, second);
    assert_eq!(built.state, JobState::Filled, "{:?}", built.builder);
    assert_eq!(s.commits(second), [subject(second)]);
    let said = t::settings::checks_upgrades_gone(&gone);
    assert_eq!(built.error.as_deref(), Some(said.as_str()));
    assert_eq!(s.run_of(second)["error"], said);
    assert!(s.notice().contains(&said), "{}", s.notice());
}

#[test]
fn a_merged_branch_starts_the_next_job_from_the_project() {
    for how in ["merge", "landed"] {
        let s = set(&format!("branch-merged-{how}"), &[PIN, POLICY]);
        let [first, second] = [&s.order[0], &s.order[1]];
        s.run_one();
        let head = s.head(first);
        match how {
            "merge" => {
                git(
                    &s.r.project,
                    &["update-ref", "refs/remotes/origin/main", &head],
                );
            }
            _ => {
                let landed = Jobs::new(&s.r.data)
                    .landed(&|_| true, &[(5, head.clone())], 9)
                    .unwrap();
                assert_eq!(landed.len(), 1);
            }
        }
        s.run_one();
        assert_eq!(s.commits(second), [subject(second)], "{how}");
        let said = t::settings::checks_upgrades_gone(&s.branch(first));
        assert_eq!(row(&s.r, second).error, Some(said), "{how}");
    }
}

#[test]
fn a_crash_between_two_jobs_keeps_the_second_on_the_first() {
    for started in [false, true] {
        let s = set(&format!("branch-crash-{started}"), &[PIN, POLICY]);
        let [first, second] = [&s.order[0], &s.order[1]];
        s.run_one();
        if started {
            mark_started(&s.r);
        }
        let ops = linked_in(&s.r, builder(&s.plan), Arc::new(Pool), trees(&s.r));
        sweep(&ops);
        assert!(waiting(&s.r).is_empty());
        assert_eq!(s.commits(second), [subject(first), subject(second)]);
    }
}

#[test]
fn a_retry_starts_from_the_last_ready_job_of_its_setup() {
    let s = set("branch-retry", &[PIN, POLICY, FMT]);
    let [first, failed, third] = [&s.order[0], &s.order[1], &s.order[2]];
    s.plan_fails(failed);
    s.run_all();
    s.plan_works();
    s.answer(failed, "start").expect("again");
    sweep(&s.ops);
    assert_eq!(row(&s.r, failed).state, JobState::Filled);
    assert_eq!(
        s.commits(failed),
        [subject(first), subject(third), subject(failed)]
    );
    assert_eq!(s.list()["setups"][0]["branch"], s.branch(failed));
}

#[test]
fn a_job_the_one_before_already_did_says_so() {
    let s = set("branch-both", &[PIN, POLICY]);
    let [first, second] = [&s.order[0], &s.order[1]];
    s.plan.both.lock().unwrap().push(first.clone());
    sweep(&s.ops);
    assert_eq!(row(&s.r, first).state, JobState::Filled);
    let refused = row(&s.r, second);
    assert_eq!(refused.state, JobState::Failed);
    let error = refused.error.unwrap_or_default();
    let start = t::settings::checks_upgrades_in_setup("");
    assert!(error.starts_with(start.trim_end_matches('.')), "{error}");
    assert!(!s.has_branch(&branch_for(second)));
}

#[test]
fn the_next_job_waits_until_the_commit_before_it_is_read() {
    let s = set("branch-unread", &[PIN, POLICY]);
    let [first, second] = [&s.order[0], &s.order[1]];
    s.run_one();
    let mut head = String::new();
    Jobs::new(&s.r.data)
        .put(&s.r.path(), job(first).unwrap(), |row| {
            let parent = git(&s.r.project, &["rev-parse", "origin/HEAD"]);
            row.state = JobState::Failed;
            row.unread = serde_json::from_value(json!({ "base": parent })).unwrap();
            head = row.builder.as_ref().and_then(|b| b.head.clone()).unwrap();
            Ok(())
        })
        .unwrap();
    s.ops.resume_setup_queues();
    let left: Vec<String> = waiting(&s.r).into_iter().map(|w| w.job).collect();
    assert_eq!(&left, std::slice::from_ref(second), "started on nothing");
    sweep(&s.ops);
    assert_eq!(row(&s.r, first).state, JobState::Filled);
    assert_eq!(s.parent(second), head);
}

#[test]
fn rows_saved_before_this_keep_their_own_branches() {
    let s = set("branch-old", &[PIN, POLICY]);
    s.run_one();
    s.forget_bases();
    let [first, second] = [&s.order[0], &s.order[1]];
    let before = row(&s.r, first);
    assert_eq!(before.state, JobState::Filled);
    s.run_one();
    assert_eq!(s.commits(second), [subject(first), subject(second)]);
    s.forget_bases();
    let notice = s.notice();
    assert!(notice.contains(&s.branch(first)), "{notice}");
    assert!(notice.contains(&s.branch(second)), "{notice}");
}

#[test]
fn the_notice_names_the_one_branch_once_without_any_remote() {
    let s = set("branch-notice", &[PIN, POLICY]);
    git(&s.r.project, &["remote", "remove", "origin"]);
    git(
        &s.r.project,
        &["update-ref", "refs/remotes/origin/main", "main"],
    );
    git(
        &s.r.project,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    sweep(&s.ops);
    let [first, second] = [&s.order[0], &s.order[1]];
    let notice = s.notice();
    let line = t::inbox::checks_setup_branch(&s.branch(second));
    assert!(notice.lines().any(|l| l == line), "{notice}");
    assert_eq!(notice.matches(&s.branch(second)).count(), 1, "{notice}");
    assert!(!notice.contains(&s.branch(first)), "{notice}");
    assert_eq!(
        notice
            .matches(t::settings::checks_upgrades_filled())
            .count(),
        2,
        "{notice}"
    );
}

#[test]
fn the_list_and_its_text_name_the_branch_and_the_pull() {
    let s = set("branch-json", &[PIN, POLICY]);
    sweep(&s.ops);
    let [first, second] = [&s.order[0], &s.order[1]];
    let jobs = |id: &str| json!({"job": id, "state": "filled", "branch": s.branch(id)});
    let want = json!({
        "consentId": s.id,
        "project": s.r.path(),
        "ended": true,
        "branch": s.branch(second),
        "jobs": [jobs(first), jobs(second)],
    });
    let mut setup = s.list()["setups"][0].clone();
    let sort = |setup: &mut Value| {
        let list = setup["jobs"].as_array_mut().unwrap();
        list.sort_by_key(|j| j["job"].to_string());
    };
    let mut want_sorted = want.clone();
    sort(&mut want_sorted);
    sort(&mut setup);
    assert_eq!(setup, want_sorted);
    s.says_pull(&[first, second], 77);
    let list = s.list();
    assert_eq!(list["setups"][0]["pull"], 77);
    let text = crate::checks_upgrades_cli::text_for(&list);
    let last = text.lines().last().unwrap();
    assert!(last.contains(&s.branch(second)), "{last}");
    assert!(last.contains("#77"), "{last}");
}

#[test]
fn cleaning_up_an_attempt_keeps_the_branches_a_setup_stands_on() {
    let s = set("branch-clean", &[PIN, POLICY]);
    s.run_all();
    let [first, second] = [&s.order[0], &s.order[1]];
    let branches = [s.branch(first), s.branch(second)];
    s.says_pull(&[first, second], 77);
    let pushed = format!("refs/remotes/origin/{}", branches[1]);
    git(&s.r.project, &["update-ref", &pushed, &branches[1]]);
    for id in [first, second] {
        s.answer(id, "not_now").expect("put off");
    }
    for branch in &branches {
        assert!(s.has_branch(branch), "{branch} is gone");
    }
    s.answer(first, "start").expect("again");
    sweep(&s.ops);
    for branch in &branches {
        assert!(s.has_branch(branch), "{branch} is gone after a retry");
    }
}

#[test]
fn a_leftover_that_a_setup_stands_on_is_not_undone() {
    let s = set("branch-leftover", &[PIN, POLICY]);
    s.run_one();
    let [first, _] = [&s.order[0], &s.order[1]];
    let queue = s.ops.upgrades.setup_queue.clone().unwrap();
    let next = queue.claim_next(&s.r.path(), true).unwrap().unwrap();
    let kept = Some(s.branch(first));
    queue.put_back(&s.r.path(), &next.job, None, kept).unwrap();
    s.run_one();
    assert!(s.has_branch(&s.branch(first)));
    assert!(Path::new(&row(&s.r, first).builder.unwrap().folder).is_dir());
}

#[test]
fn a_branch_with_put_off_work_says_so_and_nothing_starts_from_it() {
    let s = set("branch-stale", &[PIN, POLICY]);
    s.run_all();
    let [first, second] = [&s.order[0], &s.order[1]];
    s.says_pull(&[first], 77);
    s.answer(first, "not_now").expect("put off");
    let start = t::settings::checks_upgrades_also_holds(&s.branch(second), "");
    let said = |text: &str| text.contains(start.split(':').next().unwrap());
    let error = s.run_of(second)["error"].as_str().unwrap_or("").to_string();
    assert!(said(&error), "{error}");
    let setup = s.list()["setups"][0].clone();
    assert!(said(&setup.to_string()), "{setup}");
    assert!(said(&s.notice()), "{}", s.notice());

    s.answer(first, "start").expect("again");
    sweep(&s.ops);
    assert_eq!(row(&s.r, first).state, JobState::Filled);
    assert_eq!(s.commits(first), [subject(first)]);
}
