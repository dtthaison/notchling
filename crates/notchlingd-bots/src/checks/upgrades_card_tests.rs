use super::*;
use crate::checks_upgrades::pull::{pull_card_id, Pulls};
use notchling_locale as t;
use notchling_work::checks::ledger::{BuildState, Builder};
use notchling_work::checks::upgrades::{job, JobState, Jobs};

const JOB: &str = "rust.cargo-deny";

fn asked(r: &Rig) -> String {
    r.call(
        ops::CHECKS_UPGRADES_START,
        json!({"path": r.project(), "job": JOB}),
    )
    .unwrap();
    card_id(&r.project(), JOB)
}

fn now_is(r: &Rig, state: JobState) {
    r.checks
        .upgrade_jobs()
        .unwrap()
        .put(&r.project(), job(JOB).unwrap(), |row| {
            row.state = state;
            Ok(())
        })
        .unwrap();
}

#[test]
fn not_now_closes_a_card_whose_job_has_already_run() {
    for (name, state) in [
        ("card-filled", JobState::Filled),
        ("card-landed", JobState::Landed),
    ] {
        let r = rig(name, None, 0, false);
        let id = asked(&r);
        now_is(&r, state);
        let reply = r.inbox.decide(&id, ActionId::Choice2, "mac").unwrap();
        assert!(reply.answered, "{name}");
        assert_ne!(r.inbox.own_item(&id).unwrap().state, State::Open);
        assert_eq!(r.run()["state"], state.as_str());
    }
}

#[test]
fn not_now_on_an_old_card_keeps_the_open_pull_of_its_job() {
    let r = rig("card-filled-pull", None, 0, false);
    let id = asked(&r);
    let url = "https://github.com/o/r/pull/8";
    let jobs = r.checks.upgrade_jobs().unwrap();
    jobs.put(&r.project(), job(JOB).unwrap(), |row| {
        row.state = JobState::Filled;
        row.pull_url = Some(url.to_string());
        row.builder = Some(Builder {
            tool: "codex".to_string(),
            branch: "agent/checks-x".to_string(),
            folder: "w".to_string(),
            started_ms: T0,
            state: BuildState::Done,
            model: None,
            code: Some(0),
            error: None,
            head: Some(HEAD.to_string()),
            pull: Some(8),
        });
        Ok(())
    })
    .unwrap();
    let reply = r.inbox.decide(&id, ActionId::Choice2, "mac").unwrap();
    assert!(reply.answered);
    let run = r.run();
    assert_eq!(run["state"], "filled", "{run}");
    assert_eq!(run["builder"]["pull"], 8);
    assert_eq!(run["pullUrl"], url);
}

#[test]
fn not_now_on_a_running_job_says_it_is_being_built() {
    let r = rig("card-running", None, 0, false);
    let id = asked(&r);
    now_is(&r, JobState::Running);
    let reply = r.inbox.decide(&id, ActionId::Choice2, "mac").unwrap();
    assert!(!reply.answered);
    assert_eq!(
        r.inbox.own_item(&id).unwrap().note.as_deref(),
        Some(t::inbox::refused_building())
    );
}

struct RecordIsLost {
    pulls: Arc<FakePulls>,
    jobs: Arc<Jobs>,
    project: String,
}

fn head_is(jobs: &Jobs, project: &str, head: &str) {
    jobs.put(project, job(JOB).unwrap(), |row| {
        if let Some(builder) = row.builder.as_mut() {
            builder.head = Some(head.to_string());
        }
        Ok(())
    })
    .unwrap();
}

impl Pulls for RecordIsLost {
    fn configuration(
        &self,
        clone: &Path,
        rev: &str,
    ) -> Result<notchling_work::checks::config::Loaded, String> {
        self.pulls.configuration(clone, rev)
    }

    fn changes(
        &self,
        clone: &Path,
        head: &str,
    ) -> Result<(String, Vec<notchling_work::delivery::pull_tree::TreeFile>), String> {
        self.pulls.changes(clone, head)
    }

    fn open(
        &self,
        repo: &notchling_work::github::Repo,
        pull: &notchling_work::delivery::pull_tree::TreePull,
    ) -> Result<notchling_work::delivery::pull::Opened, notchling_work::delivery::pull::Failure>
    {
        let opened = self.pulls.open(repo, pull);
        head_is(&self.jobs, &self.project, "moved");
        opened
    }
}

const PULL_URL: &str = "https://github.com/o/r/pull/77";

fn unrecorded(name: &str) -> (Rig, Arc<FakePulls>, Arc<Jobs>) {
    let r = filled(name);
    let pulls = Arc::new(FakePulls::default());
    let jobs = r.checks.upgrade_jobs().unwrap().clone();
    r.checks.link_pulls(Arc::new(RecordIsLost {
        pulls: pulls.clone(),
        jobs: jobs.clone(),
        project: r.project(),
    }));
    (r, pulls, jobs)
}

fn answer_open(r: &Rig) -> Result<Value, notchling_local_api::ApiError> {
    let mut args = pull_args(r);
    args["answer"] = json!("open");
    r.call(ops::CHECKS_UPGRADES_ANSWER, args)
}

fn assert_recorded_once(r: &Rig, pulls: &FakePulls) {
    let run = r.run();
    assert_eq!(run["builder"]["pull"], 77, "{run}");
    assert_eq!(run["pullUrl"], PULL_URL);
    assert_eq!(pulls.opened.lock().unwrap().len(), 1);
}

#[test]
fn a_pull_that_opened_but_was_not_recorded_is_recorded_by_the_next_press() {
    let (r, pulls, jobs) = unrecorded("card-pull-unsaved");
    r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).unwrap();
    let id = pull_card_id(&r.project(), JOB);
    let words = t::inbox::upgrade_pull_unsaved(PULL_URL);
    for _ in 0..2 {
        let reply = r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
        assert!(!reply.answered);
        assert_eq!(r.inbox.own_item(&id).unwrap().note, Some(words.clone()));
    }
    head_is(&jobs, &r.project(), HEAD);
    let reply = r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    assert!(reply.answered);
    assert_recorded_once(&r, &pulls);
}

#[test]
fn a_new_card_or_a_command_never_opens_a_second_pull() {
    let (r, pulls, jobs) = unrecorded("card-pull-again");
    r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).unwrap();
    let id = pull_card_id(&r.project(), JOB);
    r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    head_is(&jobs, &r.project(), HEAD);
    r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).unwrap();
    assert!(
        r.inbox
            .decide(&id, ActionId::Choice1, "mac")
            .unwrap()
            .answered
    );
    assert_recorded_once(&r, &pulls);

    let (r, pulls, jobs) = unrecorded("card-pull-command");
    let words = t::inbox::upgrade_pull_unsaved(PULL_URL);
    assert_eq!(answer_open(&r).unwrap_err().message, words);
    assert_eq!(answer_open(&r).unwrap_err().message, words);
    head_is(&jobs, &r.project(), HEAD);
    answer_open(&r).unwrap();
    assert_recorded_once(&r, &pulls);
}

struct RecordedFirst {
    pulls: Arc<FakePulls>,
    jobs: Arc<Jobs>,
    project: String,
}

impl Pulls for RecordedFirst {
    fn configuration(
        &self,
        clone: &Path,
        rev: &str,
    ) -> Result<notchling_work::checks::config::Loaded, String> {
        self.pulls.configuration(clone, rev)
    }

    fn changes(
        &self,
        clone: &Path,
        head: &str,
    ) -> Result<(String, Vec<notchling_work::delivery::pull_tree::TreeFile>), String> {
        self.pulls.changes(clone, head)
    }

    fn open(
        &self,
        repo: &notchling_work::github::Repo,
        pull: &notchling_work::delivery::pull_tree::TreePull,
    ) -> Result<notchling_work::delivery::pull::Opened, notchling_work::delivery::pull::Failure>
    {
        let opened = self.pulls.open(repo, pull)?;
        let same = (opened.number, opened.url.as_str());
        let other = job(JOB).unwrap();
        self.jobs
            .opened(&self.project, other, HEAD, same, Vec::new(), T0)
            .unwrap();
        Ok(opened)
    }
}

#[test]
fn a_pull_the_other_open_recorded_first_counts_as_recorded() {
    for by_card in [true, false] {
        let r = filled(&format!("card-pull-raced-{by_card}"));
        let pulls = Arc::new(FakePulls::default());
        r.checks.link_pulls(Arc::new(RecordedFirst {
            pulls: pulls.clone(),
            jobs: r.checks.upgrade_jobs().unwrap().clone(),
            project: r.project(),
        }));
        if by_card {
            r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).unwrap();
            let id = pull_card_id(&r.project(), JOB);
            let reply = r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
            assert!(reply.answered, "{:?}", r.inbox.own_item(&id).unwrap().note);
        } else {
            answer_open(&r).unwrap();
        }
        assert_recorded_once(&r, &pulls);
        assert_eq!(
            answer_open(&r).unwrap_err().message,
            t::settings::checks_upgrades_pull_open()
        );
    }
}

#[test]
fn a_job_built_again_opens_its_own_pull() {
    let (r, pulls, jobs) = unrecorded("card-pull-rebuilt");
    answer_open(&r).unwrap_err();
    jobs.put(&r.project(), job(JOB).unwrap(), |row| {
        if let Some(builder) = row.builder.as_mut() {
            builder.branch = "agent/checks-again".to_string();
        }
        Ok(())
    })
    .unwrap();
    head_is(&jobs, &r.project(), HEAD);
    answer_open(&r).unwrap_err();
    let branches: Vec<String> = pulls
        .opened
        .lock()
        .unwrap()
        .iter()
        .map(|(_, branch, _, _)| branch.clone())
        .collect();
    assert_eq!(
        branches,
        ["agent/checks-rust-cargo-deny", "agent/checks-again"]
    );
}
