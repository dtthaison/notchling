use super::setup_lessons_tests::{off, reason_of, FMT};
use super::setup_parts_review_tests::{FakeBuilder, Gate, Rig};
use super::setup_queue_tests::rig_of;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_engine::consent::Consent;
use notchling_local_api::{ops, ApiError, Caller};
use notchling_locale as t;
use notchling_work::checks::upgrades::{job, JobState, Jobs};
use serde_json::{json, Value};

fn ask(r: &Rig, caller: &Caller, lesson: Option<&str>, more: Value) -> Result<Value, ApiError> {
    let mut args = json!({"path": r.path()});
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    if let Some(lesson) = lesson {
        args["lesson"] = json!(lesson);
    }
    r.asks.call(caller, ops::CHECKS_SETUP_REQUEST, &args)
}

fn press(r: &Rig, lesson: Option<&str>) -> Result<Value, ApiError> {
    ask(r, &app_caller(), lesson, json!({"ask": true}))
}

fn open_cards(r: &Rig) -> Vec<Consent> {
    let target = format!("{}#setup", r.path());
    let mut rows = r.consent.store().open_rows().unwrap();
    rows.retain(|row| row.target == target && row.state.open());
    rows
}

fn jobs_of(card: &Consent) -> Vec<(String, bool)> {
    let parts = card.parts.as_ref().and_then(Value::as_array).unwrap();
    let name = |part: &Value| part["job"].as_str().unwrap_or("checks").to_string();
    let ticked = |part: &Value| part["ticked"] == json!(true);
    parts.iter().map(|p| (name(p), ticked(p))).collect()
}

fn offered(r: &Rig) -> Vec<String> {
    let args = json!({"path": r.path()});
    let list = r
        .checks
        .call(&agent_caller(), ops::CHECKS_LESSONS_LIST, &args)
        .expect("a list");
    let rows = list["lessons"].as_array().unwrap().iter();
    rows.filter(|row| row["state"] == "offered")
        .map(|row| row["id"].as_str().unwrap().to_string())
        .collect()
}

fn rig(name: &str) -> Rig {
    rig_of(name, &FakeBuilder::new(0, Gate::open()), false)
}

#[test]
fn set_up_on_a_row_puts_that_lesson_first_and_ticked() {
    let r = rig("first-any");
    let all = offered(&r);
    assert!(all.len() > super::setup_parts::MAX_JOBS, "{all:?}");
    let last = all.last().unwrap();
    for id in [last, &all[0]] {
        press(&r, Some(id)).expect("a card");
        let cards = open_cards(&r);
        assert_eq!(cards.len(), 1, "the card before it is withdrawn");
        let jobs = jobs_of(&cards[0]);
        assert_eq!(jobs[0], (id.clone(), true), "{jobs:?}");
        let many = jobs.iter().filter(|(job, _)| job != "checks").count();
        assert_eq!(many, super::setup_parts::MAX_JOBS);
        assert_eq!(jobs.iter().filter(|(job, _)| job == id).count(), 1);
        let listed = cards[0].change["jobs"][0].clone();
        assert_eq!(listed["job"], json!(id));
    }
}

#[test]
fn a_card_that_shows_the_lesson_first_is_used_again() {
    let r = rig("first-again");
    press(&r, None).expect("a card");
    let whole = open_cards(&r)[0].id.clone();
    let id = offered(&r).pop().unwrap();
    press(&r, Some(&id)).expect("a card");
    let first = open_cards(&r)[0].id.clone();
    assert_ne!(whole, first);
    press(&r, Some(&id)).expect("the same card");
    press(&r, None).expect("the same card");
    let now: Vec<String> = open_cards(&r).into_iter().map(|row| row.id).collect();
    assert_eq!(now, [first]);
}

#[test]
fn the_card_of_an_agent_stays_open_beside_it() {
    let r = rig("first-agent");
    let id = offered(&r).pop().unwrap();
    let more = json!({"withParts": true});
    ask(&r, &agent_caller(), Some(&id), more).expect("a card");
    let agents = open_cards(&r).remove(0);
    assert_ne!(jobs_of(&agents)[0].0, id, "only the user's press orders it");
    press(&r, Some(&id)).expect("a card");
    let cards = open_cards(&r);
    assert_eq!(cards.len(), 2);
    assert!(cards.iter().any(|card| card.id == agents.id));
    assert!(cards.iter().any(|card| jobs_of(card)[0].0 == id));
}

#[test]
fn a_lesson_that_no_setup_can_add_now_is_said() {
    let r = rig("first-not");
    off(&r, FMT);
    let refused = press(&r, Some(FMT)).unwrap_err();
    assert_eq!(reason_of(&refused), Some("lesson_off"));
    let refused = press(&r, Some("ts.strict")).unwrap_err();
    let said = t::settings::checks_upgrades_no_fit("ts.strict");
    assert_eq!(refused.message, said);
    let id = offered(&r).pop().unwrap();
    let be = |state: JobState| {
        let put = Jobs::new(&r.data).put(&r.path(), job(&id).unwrap(), |row| {
            row.state = state;
            Ok(())
        });
        put.unwrap();
    };
    be(JobState::Running);
    let refused = press(&r, Some(&id)).unwrap_err();
    assert_eq!(refused.message, t::settings::checks_upgrades_busy());
    be(JobState::Filled);
    let refused = press(&r, Some(&id)).unwrap_err();
    assert_eq!(refused.message, t::settings::checks_upgrades_done());
    assert!(open_cards(&r).is_empty());
}
