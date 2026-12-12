use super::*;
use crate::bots_verify::tests::{issue, rig, NOW_MS, PROJECT, REPO};
use crate::bots_verify::Repro;
use std::sync::Mutex;

const BUG: &str = r#"{"class":"bug","missing":[]}"#;

#[derive(Default)]
struct Asked {
    numbers: Mutex<Vec<u64>>,
}

impl StrangerAsk for Asked {
    fn ask(&self, _target: &Target, number: u64, _title: &str) {
        self.numbers.lock().unwrap().push(number);
    }
}

fn stranger(number: u64) -> notchling_engine::github::Issue {
    let mut found = issue(number, "Paste crashes", "Steps: paste.");
    found.association = "NONE".into();
    found
}

fn passes() -> Result<Repro, crate::bots_verify::ReproError> {
    Ok(Repro::NotReproduced {
        why: "passes".into(),
    })
}

#[test]
fn a_strangers_bug_waits_for_a_yes_and_a_collaborators_runs_at_once() {
    let r = rig("verify-stranger");
    let asked = Arc::new(Asked::default());
    r.verifier.set_stranger_ask(asked.clone());
    r.say(BUG);
    let row = r.verifier.verify_issue(&r.target(), &stranger(12), &[]);
    assert_eq!(row.outcome, "unverified");
    assert!(r.repro.requests().is_empty());
    assert_eq!(*asked.numbers.lock().unwrap(), [12]);
    r.say(BUG);
    r.repro.reply(passes());
    let row = r
        .verifier
        .verify_issue(&r.target(), &issue(13, "Paste crashes", "x"), &[]);
    assert_eq!(row.outcome, "not_reproduced");
    assert_eq!(r.repro.requests().len(), 1);
}

#[test]
fn auto_queue_or_an_allow_lets_a_strangers_bug_run() {
    let r = rig("verify-stranger-yes");
    r.verifier.set_stranger_ask(Arc::new(Asked::default()));
    let mut settings = r.ops.store.verify_settings(PROJECT).unwrap();
    settings.auto_queue = true;
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    r.say(BUG);
    r.repro.reply(passes());
    r.verifier.verify_issue(&r.target(), &stranger(12), &[]);
    assert_eq!(r.repro.requests().len(), 1);
    settings.auto_queue = false;
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    let answer = Answer::new(r.ops.store.clone(), &r.verifier, r.target(), 14);
    let item = stranger_item(REPO, 14, "Paste crashes", NOW_MS);
    assert!(!answer.answered_by(&item, ActionId::Allow, "agent"));
    assert!(!r.ops.store.reproduce_allowed(REPO, 14));
    r.put(14, "Paste crashes");
    r.lists(&[], &[]);
    r.say(BUG);
    r.repro.reply(passes());
    assert!(answer.answered_by(&item, ActionId::Allow, "mac"));
    assert!(r.ops.store.reproduce_allowed(REPO, 14));
    assert_eq!(r.repro.requests().len(), 2);
    assert_eq!(r.repro.requests()[1].number, 14);
}

#[test]
fn the_card_has_one_id_per_issue_and_a_try_and_a_not_now() {
    let item = stranger_item("Octo/Hello", 7, "Paste crashes", NOW_MS);
    assert_eq!(item.id, "verify-stranger:octo/hello#7");
    assert!(item.title.contains("#7"));
    assert!(item.detail.contains("Paste crashes"));
    let ids: Vec<ActionId> = item.actions.iter().map(|a| a.id).collect();
    assert_eq!(ids, [ActionId::Allow, ActionId::Deny]);
}
