use super::setup_beside_tests::{
    chain, change, held, queued, row_state, shown_waiting, until_runs_on, waits, LONG,
};
use super::setup_branch_tests::{builder, set, Set, FMT, PIN, POLICY};
use super::setup_commit_tests::trees;
use super::setup_parts_review_tests::Pool;
use super::setup_queue_tests::{git, row};
use super::setup_room_tests::{linked_in, sweep, waiting};
use crate::bots_first_asks::tests::Waiting;
use crate::checks_mistakes_build::{Pick, Picker};
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::card_id;
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError};
use notchling_work::checks::upgrades::{JobState, Jobs};
use serde_json::{json, Value};
use std::sync::Arc;

fn switched_off(s: &Set, runner: Arc<dyn DelegateRunner>) -> Arc<ChecksOps> {
    s.r.linked(runner, Arc::new(|| false), trees(&s.r))
}

fn start_on(s: &Set, id: &str, tool: &str) -> Result<Value, ApiError> {
    let args = json!({"path": s.r.path(), "job": id, "answer": "start", "tool": tool});
    s.ops
        .call(&app_caller(), ops::CHECKS_UPGRADES_ANSWER, &args)
}

#[test]
fn a_start_by_hand_that_waited_needs_no_switch() {
    let mut s = set("hand-switch-off", &[PIN, POLICY, FMT]);
    let [first, second, card] = [&s.order[0], &s.order[1], &s.order[2]].map(String::clone);
    s.plan_fails(&first);
    s.plan_fails(&second);
    s.run_one();
    s.run_one();
    s.plan_works();
    let (runner, enters, running) = held(&s, &first);
    s.ops = switched_off(&s, runner);
    s.answer(&first, "start").expect("started");
    enters.recv_timeout(LONG).expect("the job runs");
    let reply = s.answer(&second, "start").expect("it waits");
    waits(&s, &second, &reply);
    assert!(reply["upgrade"].get("waitsFor").is_none(), "{reply}");
    assert!(shown_waiting(&s, &second).get("waitsFor").is_none());
    assert_eq!(shown_waiting(&s, &card)["waitsFor"], "sessions");
    running.ends(&s);
    chain(&s, &[&first, &second]);
    assert_eq!(queued(&s, &card).len(), 1, "nobody started this one");
    assert_eq!(row_state(&s, &card), None);
}

#[test]
fn a_start_by_hand_needs_the_switch_again_after_a_restart() {
    for restarts in [false, true] {
        let mut s = set(&format!("hand-restart-{restarts}"), &[PIN, POLICY]);
        let [first, failed] = [&s.order[0], &s.order[1]].map(String::clone);
        s.plan_fails(&failed);
        s.run_all();
        s.plan_works();
        let parent = git(&s.r.project, &["rev-parse", "origin/HEAD"]);
        change(&s, &first, |row| {
            row.state = JobState::Failed;
            row.unread = serde_json::from_value(json!({ "base": parent })).unwrap();
        });
        s.ops = switched_off(&s, builder(&s.plan));
        let reply = s.answer(&failed, "start").expect("it waits");
        waits(&s, &failed, &reply);
        if restarts {
            s.ops = switched_off(&s, builder(&s.plan));
            assert_eq!(shown_waiting(&s, &failed)["waitsFor"], "sessions");
            sweep(&s.ops);
            assert_eq!(row_state(&s, &first), Some(JobState::Filled));
            assert_eq!(queued(&s, &failed).len(), 1, "it needs the switch");
            s.ops = linked_in(&s.r, builder(&s.plan), Arc::new(Pool), trees(&s.r));
        }
        sweep(&s.ops);
        chain(&s, &[&first, &failed]);
    }
}

#[test]
fn a_job_that_left_the_queue_is_no_longer_started_by_hand() {
    let s = set("hand-left", &[PIN]);
    let queue = s.ops.upgrades.setup_queue.clone().unwrap();
    let asked = waiting(&s.r).remove(0);
    let path = s.r.path();
    let claim = || queue.claim_next(&path, false).unwrap();
    assert_eq!(claim(), None);
    queue.keep(asked.clone()).unwrap();
    queue.remove(&path, PIN).unwrap();
    let item = (asked.job, asked.rev, asked.brief_hash);
    queue.enqueue(&path, &s.id, vec![item], 1).unwrap();
    assert_eq!(claim(), None);
}

struct OnlyWithRoom;

impl Picker for OnlyWithRoom {
    fn picks(&self, _role: &str) -> Vec<Pick> {
        vec![["codex", "gpt-6.2-sol", "high"].map(str::to_string).into()]
    }

    fn with_room(&self, _role: &str) -> Result<Vec<Pick>, String> {
        Ok(vec![["agy", "gemini", ""].map(str::to_string).into()])
    }
}

#[test]
fn a_named_tool_waits_only_when_it_has_a_pick() {
    for (tag, pool) in [
        ("hand-tool", Arc::new(Pool) as Arc<dyn Picker>),
        ("hand-tool-room", Arc::new(OnlyWithRoom)),
    ] {
        let mut s = set(tag, &[PIN, POLICY]);
        let [failed, second] = [&s.order[0], &s.order[1]].map(String::clone);
        s.plan_fails(&failed);
        let running = until_runs_on(&mut s, &second, pool);
        let before = row(&s.r, &failed);
        let refused = start_on(&s, &failed, "claude").expect_err("no pick");
        assert!(refused.message.contains("claude"), "{refused:?}");
        assert!(queued(&s, &failed).is_empty());
        assert_eq!(row(&s.r, &failed), before);
        start_on(&s, &failed, "codex").expect("it waits");
        start_on(&s, &failed, "claude").expect_err("no pick");
        assert_eq!(queued(&s, &failed)[0]["tool"], "codex");
        let has_room = tag == "hand-tool-room";
        let reply = start_on(&s, &failed, "agy");
        assert_eq!(reply.is_ok(), has_room, "{tag}: {reply:?}");
        s.answer(&failed, "not_now").expect("put off");
        running.ends(&s);
    }
}

#[test]
fn asking_for_a_job_that_already_waits_changes_nothing() {
    let mut s = set("hand-asked", &[PIN, POLICY, FMT]);
    let [first, second, third] = [&s.order[0], &s.order[1], &s.order[2]].map(String::clone);
    let running = until_runs_on(&mut s, &first, Arc::new(Pool));
    s.answer(&third, "start").expect("it waits");
    let kept = || (waiting(&s.r), Jobs::new(&s.r.data).rows(None));
    let before = kept();
    for id in [&second, &third] {
        let args = json!({"path": s.r.path(), "job": id});
        let reply = s
            .ops
            .call(&agent_caller(), ops::CHECKS_UPGRADES_START, &args)
            .expect("the waiting row");
        assert_eq!(reply, json!({"upgrade": shown_waiting(&s, id)}));
        let card = s.inbox().own_item(&card_id(&s.r.path(), id));
        assert!(card.is_none(), "{card:?}");
    }
    assert_eq!(kept(), before);
    running.ends(&s);
    chain(&s, &[&first, &second, &third]);
}

#[test]
fn a_set_up_jobs_wait_ends_when_its_run_starts() {
    let mut s = set("hand-waits", &[PIN]);
    let pool = Arc::new(Waiting::default());
    s.ops = linked_in(&s.r, builder(&s.plan), pool.clone(), trees(&s.r));
    sweep(&s.ops);
    chain(&s, &[&PIN.to_string()]);
    assert_eq!(*pool.told.lock().unwrap(), [true]);
    let job = format!("upgrade {} {PIN}", s.r.path());
    assert!(!pool.still(&job, "code"));
}
