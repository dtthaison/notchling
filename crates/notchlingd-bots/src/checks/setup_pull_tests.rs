use super::setup_branch_tests::{set, Set, FMT, PIN, POLICY};
use super::setup_queue_tests::{git, row};
use super::setup_room_tests::sweep;
use crate::checks_upgrades::pull::{git_changes, pull_card_id, Pulls};
use crate::consent_testkit::agent_caller;
use crate::op_group::OpGroup;
use notchling_engine::inbox::{ActionId, State};
use notchling_local_api::{ops, ApiError};
use notchling_locale as t;
use notchling_work::checks::config::{load_from, Loaded};
use notchling_work::checks::files::Probe;
use notchling_work::checks::upgrades::{job, JobState, Jobs, FILE};
use notchling_work::delivery::pull::{Failure, Opened};
use notchling_work::delivery::pull_tree::{TreeFile, TreePull};
use notchling_work::github::Repo;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

const URL: &str = "https://github.com/o/r/pull/77";

#[derive(Clone)]
struct Sent {
    branch: String,
    title: String,
    body: String,
    files: Vec<String>,
}

#[derive(Default)]
struct Forge {
    sent: Mutex<Vec<Sent>>,
    then: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Pulls for Forge {
    fn configuration(&self, _: &Path, _: &str) -> Result<Loaded, String> {
        Ok(load_from(None, &|_| Probe::Missing))
    }

    fn changes(&self, clone: &Path, head: &str) -> Result<(String, Vec<TreeFile>), String> {
        git_changes(clone, head)
    }

    fn open(&self, _: &Repo, pull: &TreePull) -> Result<Opened, Failure> {
        let mut sent = self.sent.lock().unwrap();
        sent.push(Sent {
            branch: pull.branch.to_string(),
            title: pull.title.to_string(),
            body: pull.body.to_string(),
            files: pull.files.iter().map(|f| f.path.clone()).collect(),
        });
        if let Some(then) = self.then.lock().unwrap().take() {
            then();
        }
        let number = 76 + sent.len() as u64;
        Ok(Opened {
            number,
            url: format!("https://github.com/o/r/pull/{number}"),
            branch: pull.branch.to_string(),
            base: "main".into(),
            adopt: false,
        })
    }
}

fn forge(s: &Set) -> Arc<Forge> {
    let forge = Arc::new(Forge::default());
    s.ops.link_pulls(forge.clone());
    forge
}

fn ask(s: &Set, id: &str) -> Result<Value, ApiError> {
    s.ops.call(
        &agent_caller(),
        ops::CHECKS_UPGRADES_PULL,
        &json!({"path": s.r.path(), "job": id}),
    )
}

fn pull_of(s: &Set, id: &str) -> Option<u64> {
    row(&s.r, id).builder.and_then(|b| b.pull)
}

#[test]
fn either_job_opens_the_one_pull_of_its_setup() {
    for pressed in [0, 1] {
        let s = set(&format!("pull-one-{pressed}"), &[PIN, POLICY]);
        s.run_all();
        let forge = forge(&s);
        let (id, other) = (&s.order[pressed], &s.order[1 - pressed]);
        let last = &s.order[1];
        let reply = s.answer(id, "open").expect("opened");
        assert_eq!(reply["upgrade"]["job"], id.as_str());
        assert_eq!(reply["upgrade"]["pullUrl"], URL);
        let sent = forge.sent.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].branch, s.branch(last));
        assert_eq!(sent[0].files, ["deny.toml", "rust-toolchain.toml"]);
        assert_eq!(sent[0].title, t::inbox::upgrade_pull_setup_name(2u64));
        for job in &s.order {
            let lines = sent[0].body.lines();
            let named = lines.filter(|l| l.contains(job.as_str())).count();
            assert_eq!(named, 1, "{}", sent[0].body);
        }
        for again in [id, other] {
            let reply = s.answer(again, "open").expect("the same one");
            assert_eq!(reply["upgrade"]["job"], again.as_str());
            assert_eq!(reply["upgrade"]["pullUrl"], URL);
            let asked = ask(&s, again).expect("the same one");
            assert!(asked.get("card").is_none(), "{asked}");
            assert_eq!(asked["upgrade"]["pullUrl"], URL);
        }
        assert_eq!(forge.sent.lock().unwrap().len(), 1);
    }
}

#[test]
fn the_card_names_every_job_and_the_branch_and_opens_it() {
    let s = set("pull-card", &[PIN, POLICY]);
    s.run_all();
    let forge = forge(&s);
    let (first, last) = (&s.order[0], &s.order[1]);
    let asked = ask(&s, first).expect("a card");
    let id = pull_card_id(&s.r.path(), last);
    assert_eq!(asked["card"], id);
    assert_eq!(asked["files"], 2);
    assert_eq!(ask(&s, last).expect("the same card")["card"], id);
    let card = s.inbox().own_item(&id).unwrap();
    assert_eq!(card.title, t::inbox::upgrade_pull_setup_title(2u64));
    for name in [&s.branch(last), first, last] {
        assert!(card.detail.contains(name.as_str()), "{}", card.detail);
    }
    assert!(!card.detail.contains(&s.branch(first)), "{}", card.detail);
    let answered = s.inbox().decide(&id, ActionId::Choice1, "mac").unwrap();
    assert!(answered.answered);
    assert_eq!(forge.sent.lock().unwrap().len(), 1);
    assert_eq!(pull_of(&s, first), Some(77));
    assert_eq!(pull_of(&s, last), Some(77));
}

#[test]
fn opening_from_another_job_closes_the_card() {
    let s = set("pull-card-closed", &[PIN, POLICY]);
    s.run_all();
    let _forge = forge(&s);
    let id = ask(&s, &s.order[1]).unwrap()["card"].clone();
    s.answer(&s.order[0], "open").expect("opened");
    let card = s.inbox().own_item(id.as_str().unwrap()).unwrap();
    assert_ne!(card.state, State::Open);
}

#[test]
fn no_pull_opens_while_a_job_of_the_setup_waits() {
    let s = set("pull-busy", &[PIN, POLICY]);
    s.run_one();
    let forge = forge(&s);
    let first = &s.order[0];
    let words = t::settings::checks_upgrades_setup_busy();
    assert_eq!(s.answer(first, "open").unwrap_err().message, words);
    assert_eq!(ask(&s, first).unwrap_err().message, words);
    let mut running = JobState::Filled;
    s.run_all();
    let jobs = Jobs::new(&s.r.data);
    let last = job(&s.order[1]).unwrap();
    for state in [JobState::Running, running] {
        jobs.put(&s.r.path(), last, |row| {
            running = std::mem::replace(&mut row.state, state);
            Ok(())
        })
        .unwrap();
        if state == JobState::Running {
            assert_eq!(s.answer(first, "open").unwrap_err().message, words);
            assert!(forge.sent.lock().unwrap().is_empty());
        }
    }
    s.answer(first, "open").expect("all ended");
    assert_eq!(forge.sent.lock().unwrap().len(), 1);
}

#[test]
fn a_card_from_before_another_job_was_ready_opens_nothing() {
    let s = set("pull-old-card", &[PIN, POLICY, FMT]);
    let late = s.order[1].clone();
    s.plan_fails(&late);
    s.run_all();
    let forge = forge(&s);
    let id = ask(&s, &s.order[0]).unwrap()["card"].clone();
    let id = id.as_str().unwrap();
    s.plan_works();
    s.answer(&late, "start").expect("again");
    sweep(&s.ops);
    assert_eq!(row(&s.r, &late).state, JobState::Filled);
    let said = s.inbox().decide(id, ActionId::Choice1, "mac").unwrap();
    assert!(!said.answered);
    let card = s.inbox().own_item(id).unwrap();
    assert_eq!(
        card.note.as_deref(),
        Some(t::inbox::refused_setup_changed())
    );
    assert!(forge.sent.lock().unwrap().is_empty());
    let fresh = ask(&s, &s.order[0]).unwrap()["card"].clone();
    assert_eq!(fresh, pull_card_id(&s.r.path(), &late));
    assert_ne!(s.inbox().own_item(id).unwrap().state, State::Open);
}

#[test]
fn a_setup_with_one_ready_job_reads_as_a_job_alone() {
    let s = set("pull-single", &[PIN, POLICY]);
    s.plan_fails(&s.order[1]);
    s.run_all();
    let forge = forge(&s);
    s.answer(&s.order[1], "open").expect("the setup's one");
    let sent = forge.sent.lock().unwrap().clone();
    assert_eq!(sent[0].branch, s.branch(&s.order[0]));
    assert_eq!(sent[0].title, t::inbox::upgrade_pull_name(&s.order[0]));
    assert_eq!(sent[0].files.len(), 1);
}

#[test]
fn rows_saved_before_this_open_their_own_pulls() {
    let s = set("pull-old-rows", &[PIN, POLICY]);
    s.run_all();
    s.forget_bases();
    let forge = forge(&s);
    for id in &s.order {
        s.answer(id, "open").expect("its own");
    }
    let sent = forge.sent.lock().unwrap().clone();
    let branches: Vec<String> = sent.iter().map(|p| p.branch.clone()).collect();
    assert_eq!(branches, [s.branch(&s.order[0]), s.branch(&s.order[1])]);
}

#[test]
fn every_job_on_the_branch_lands_with_it() {
    for by_number in [true, false] {
        let s = set(&format!("pull-lands-{by_number}"), &[PIN, POLICY]);
        s.run_all();
        let _forge = forge(&s);
        let member = match by_number {
            true => {
                s.answer(&s.order[0], "open").unwrap();
                (77, "fedcba9876543210".to_string())
            }
            false => (5, s.head(&s.order[1])),
        };
        let landed = Jobs::new(&s.r.data)
            .landed(&|_| true, &[member], 9)
            .unwrap();
        assert_eq!(landed.len(), 2, "{by_number}");
        for id in &s.order {
            assert_eq!(row(&s.r, id).state, JobState::Landed);
        }
    }
}

#[test]
fn a_pull_that_could_not_be_recorded_is_recorded_from_any_job() {
    let s = set("pull-unsaved", &[PIN, POLICY]);
    s.run_all();
    let forge = forge(&s);
    let blocker = s.r.data.join(FILE).with_extension("json.tmp");
    let full = blocker.clone();
    *forge.then.lock().unwrap() = Some(Box::new(move || std::fs::create_dir(&full).unwrap()));
    let words = t::inbox::upgrade_pull_unsaved(URL);
    assert_eq!(s.answer(&s.order[1], "open").unwrap_err().message, words);
    assert_eq!(s.answer(&s.order[0], "open").unwrap_err().message, words);
    std::fs::remove_dir(&blocker).unwrap();
    let reply = s.answer(&s.order[0], "open").expect("recorded");
    assert_eq!(reply["upgrade"]["pullUrl"], URL);
    assert_eq!(pull_of(&s, &s.order[1]), Some(77));
    assert_eq!(forge.sent.lock().unwrap().len(), 1);
}

#[test]
fn a_pull_with_put_off_work_says_so() {
    let s = set("pull-stale", &[PIN, POLICY, FMT]);
    let late = s.order[1].clone();
    s.plan_fails(&late);
    s.run_all();
    let forge = forge(&s);
    s.answer(&s.order[0], "open").unwrap();
    s.plan_works();
    s.answer(&late, "start").expect("again");
    sweep(&s.ops);
    s.answer(&s.order[0], "not_now").expect("put off");
    let said = t::settings::checks_upgrades_also_holds(&s.branch(&late), "");
    let said = said.split(':').next().unwrap().to_string();
    let id = ask(&s, &late).unwrap()["card"].clone();
    let card = s.inbox().own_item(id.as_str().unwrap()).unwrap();
    assert!(card.detail.contains(&said), "{}", card.detail);
    s.answer(&late, "open").expect("a second one");
    let sent = forge.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    assert!(sent[1].body.contains(&said), "{}", sent[1].body);
}

#[test]
fn a_job_started_alone_keeps_its_own_pull() {
    let s = set("pull-alone", &[PIN, POLICY]);
    s.run_all();
    s.ops
        .start_job(&s.r.path(), job(FMT).unwrap(), None)
        .expect("alone");
    sweep(&s.ops);
    let forge = forge(&s);
    let parent = git(&s.r.project, &["rev-parse", &format!("{}^", s.head(FMT))]);
    assert_eq!(parent, git(&s.r.project, &["rev-parse", "origin/HEAD"]));
    s.answer(FMT, "open").expect("its own");
    let sent = forge.sent.lock().unwrap().clone();
    assert_eq!(sent[0].branch, s.branch(FMT));
    assert_eq!(sent[0].title, t::inbox::upgrade_pull_name(FMT));
    assert_eq!(sent[0].files, ["rustfmt.toml"]);
    assert_eq!(
        s.answer(FMT, "open").unwrap_err().message,
        t::settings::checks_upgrades_pull_open()
    );
    assert_eq!(pull_of(&s, &s.order[1]), None);
}
