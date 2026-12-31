use super::*;
use crate::checks_upgrades::pull::{pull_card_id, Pulls};
use notchling_locale as t;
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

#[test]
fn a_pull_that_opened_but_was_not_recorded_is_not_opened_twice() {
    let r = filled("card-pull-unsaved");
    let pulls = Arc::new(FakePulls::default());
    let jobs = r.checks.upgrade_jobs().unwrap().clone();
    r.checks.link_pulls(Arc::new(RecordIsLost {
        pulls: pulls.clone(),
        jobs: jobs.clone(),
        project: r.project(),
    }));
    r.call(ops::CHECKS_UPGRADES_PULL, pull_args(&r)).unwrap();
    let id = pull_card_id(&r.project(), JOB);
    let words = t::inbox::upgrade_pull_unsaved("https://github.com/o/r/pull/77");
    let reply = r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    assert!(!reply.answered);
    assert_eq!(r.inbox.own_item(&id).unwrap().note, Some(words.clone()));
    head_is(&jobs, &r.project(), HEAD);
    let reply = r.inbox.decide(&id, ActionId::Choice1, "mac").unwrap();
    assert!(!reply.answered);
    assert_eq!(r.inbox.own_item(&id).unwrap().note, Some(words));
    assert_eq!(pulls.opened.lock().unwrap().len(), 1);
    let reply = r.inbox.decide(&id, ActionId::Choice2, "mac").unwrap();
    assert!(reply.answered);
}
