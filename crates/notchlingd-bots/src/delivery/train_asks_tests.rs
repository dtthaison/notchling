use crate::acting_ops_tests::FakeRoom;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::delivery_train::asks::DeliveryTrainAsks;
use crate::delivery_train::merge_ops::DeliveryMergeOps;
use crate::delivery_train::ops::DeliveryTrainOps;
use crate::delivery_train::permission_ops::DeliveryPermissionOps;
use crate::delivery_train::rig_tests::{pull, rig as train_rig, Rig as TrainRig};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::DELIVERY_TRAIN;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, OpSpec};
use notchling_work::delivery::shadow::{self, End};
use notchling_work::delivery::tier::Tier;
use notchling_work::delivery::train::history::{self, Kind as Logged};
use serde_json::{json, Value};
use std::sync::Arc;

struct Rig {
    train: TrainRig,
    consent: Arc<ConsentOps>,
    pub ops: Arc<DeliveryTrainOps>,
    asks: Arc<DeliveryTrainAsks>,
    _tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    let train = train_rig(tag, vec![pull(1)], 3);
    let tmp = TempDir::new(&format!("train-asks-{tag}"));
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent(room, inbox, Arc::new(MemorySink::new()));
    let ops = DeliveryTrainOps::new(train.train.clone());
    let asks = DeliveryTrainAsks::new(consent.clone(), ops.clone());
    Rig {
        train,
        consent,
        ops,
        asks,
        _tmp: tmp,
    }
}

fn reason(error: &ApiError) -> String {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

impl Rig {
    fn ask(&self, args: Value) -> Result<Value, ApiError> {
        self.asks
            .call(&agent_caller(), ops::DELIVERY_TRAIN_ASK, &args)
    }

    fn card(&self, args: Value) -> String {
        let reply = self.ask(args).expect("ask");
        assert_eq!(reply["state"], "waiting", "{reply}");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn apply(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        let op = row.change["apply"]["op"].as_str().unwrap().to_string();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let ops = self.ops.clone();
        let run_op = op.clone();
        Cited::apply(&*self.asks, &app_caller(), &op, &args, &move |given| {
            ops.call(&app_caller(), &run_op, given)
        })
    }

    fn hold(&self) {
        self.ops
            .hold(&json!({"project": "octo/hello", "reason": "three builds failed in a row"}))
            .expect("hold");
    }
}

#[test]
fn the_ask_is_an_agent_act_and_only_a_card_claims_run_and_resume() {
    let r = rig("tiers");
    assert_eq!(
        r.asks.spec(ops::DELIVERY_TRAIN_ASK),
        Some(OpSpec::AGENT_ACTS)
    );
    assert!(r.asks.spec(ops::DELIVERY_TRAIN_RUN).is_none());
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::DELIVERY_TRAIN_RUN, &json!({"consentId": "c1"})));
    assert!(cited.claims(ops::DELIVERY_TRAIN_RESUME, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::DELIVERY_TRAIN_RUN, &json!({"project": "octo/hello"})));
    assert!(!cited.claims(ops::DELIVERY_TRAIN_ASK, &json!({"consentId": "c1"})));
}

#[test]
fn asking_opens_a_card_and_turns_nothing_on() {
    let r = rig("card");
    let id = r.card(json!({"project": "octo/hello", "reason": "the pull request is approved"}));
    assert!(!r.train.train.switch().is_on());
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, DELIVERY_TRAIN);
    assert_eq!(row.change["action"], "on");
    assert_eq!(row.change["apply"]["op"], ops::DELIVERY_TRAIN_RUN);
    assert_eq!(
        row.change["apply"]["args"],
        json!({"project": "octo/hello"})
    );
}

#[test]
fn a_reason_is_needed_and_an_unknown_project_is_refused() {
    let r = rig("refuse");
    let none = r.ask(json!({"project": "octo/hello"})).expect_err("reason");
    assert_eq!(reason(&none), "bad_value");
    let lost = r
        .ask(json!({"project": "nonsense", "reason": "go"}))
        .expect_err("project");
    assert_eq!(reason(&lost), "no_project");
}

#[test]
fn allowing_in_the_app_turns_the_train_on_once_and_the_card_is_spent() {
    let r = rig("allow");
    let id = r.card(json!({"project": "octo/hello", "reason": "approved"}));
    let done = r.apply(&id).expect("apply");
    assert_eq!(done["on"], true);
    assert!(r.train.train.switch().is_on());
    let again = r.apply(&id).expect_err("spent");
    assert_eq!(reason(&again), "needs_consent");
}

#[test]
fn a_card_for_something_else_does_not_apply() {
    let r = rig("other");
    let id = r.card(json!({"project": "octo/hello", "reason": "approved"}));
    let wrong = r.asks.apply(
        &app_caller(),
        ops::DELIVERY_TRAIN_RUN,
        &json!({"consentId": id, "project": "octo/other"}),
        &|_| Ok(json!({})),
    );
    assert_eq!(reason(&wrong.expect_err("other")), "needs_consent");
    assert!(!r.train.train.switch().is_on());
}

#[test]
fn an_agent_caller_cannot_apply_a_card() {
    let r = rig("agent");
    let id = r.card(json!({"project": "octo/hello", "reason": "approved"}));
    let refused = r.asks.apply(
        &agent_caller(),
        ops::DELIVERY_TRAIN_RUN,
        &json!({"consentId": id, "project": "octo/hello"}),
        &|_| Ok(json!({})),
    );
    assert!(refused.is_err());
    assert!(!r.train.train.switch().is_on());
}

#[test]
fn a_train_that_was_turned_on_meanwhile_makes_the_card_stale() {
    let r = rig("stale");
    let id = r.card(json!({"project": "octo/hello", "reason": "approved"}));
    r.train.train.switch().set(true);
    let late = r.apply(&id).expect_err("stale");
    assert_eq!(reason(&late), "stale");
}

#[test]
fn with_the_train_on_and_nothing_held_there_is_nothing_to_ask() {
    let r = rig("already");
    r.train.train.switch().set(true);
    let error = r
        .ask(json!({"project": "octo/hello", "reason": "go"}))
        .expect_err("already");
    assert_eq!(reason(&error), "already_on");
    let error = r.ask(json!({"reason": "go"})).expect_err("already");
    assert_eq!(reason(&error), "already_on");
}

#[test]
fn with_the_train_on_and_a_hold_the_card_resumes_and_the_resume_is_logged() {
    let r = rig("resume");
    r.train.train.switch().set(true);
    r.hold();
    let id = r.card(json!({"reason": "the failure was a flake"}));
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "resume");
    assert_eq!(row.change["apply"]["op"], ops::DELIVERY_TRAIN_RESUME);
    assert_eq!(row.target, "octo/hello");
    assert!(r
        .ops
        .state_of(&r.train.repo())
        .unwrap()
        .holds
        .project
        .is_some());
    r.apply(&id).expect("apply");
    assert!(r
        .ops
        .state_of(&r.train.repo())
        .unwrap()
        .holds
        .project
        .is_none());
    let kinds: Vec<Logged> = history::load(r.train.tmp.path(), None)
        .unwrap()
        .iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(kinds, vec![Logged::Held, Logged::Resumed]);
}

#[test]
fn a_hold_that_was_lifted_meanwhile_makes_the_resume_card_stale() {
    let r = rig("lifted");
    r.train.train.switch().set(true);
    r.hold();
    let id = r.card(json!({"reason": "flake"}));
    r.ops
        .resume(&json!({"project": "octo/hello"}))
        .expect("resume");
    let late = r.apply(&id).expect_err("stale");
    assert_eq!(reason(&late), "stale");
}

#[test]
fn a_dry_run_shows_the_card_and_opens_none() {
    let r = rig("dry");
    let reply = r
        .ask(json!({"project": "octo/hello", "reason": "go", "dryRun": true}))
        .expect("dry");
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["change"]["action"], "on");
}

impl Rig {
    fn compare(&self) {
        self.train.train.assume_sourced();
        let dir = self.train.train.data_dir().clone();
        let now = self.train.train.now();
        for n in 1..=shadow::MIN_SETTLED {
            let would = n != shadow::MIN_SETTLED;
            let mut judgement = shadow::would_merge(Tier::T1, false, &Default::default());
            judgement.tiered.would_merge = would;
            judgement.tiered.because = Vec::new();
            shadow::observe(&dir, "octo/hello", n, "h", &judgement, now).expect("observe");
        }
        for day in 0..shadow::MIN_DAYS {
            shadow::passed(&dir, "octo/hello", now + day * shadow::DAY).expect("passed");
        }
        self.train
            .clock
            .fetch_add(8 * shadow::DAY, std::sync::atomic::Ordering::SeqCst);
        let later = self.train.train.now();
        for n in 1..=shadow::MIN_SETTLED {
            shadow::settle(&dir, "octo/hello", n, End::Merged, later).expect("settle");
        }
    }

    fn ask_merge(&self, args: Value) -> Result<Value, ApiError> {
        self.asks
            .call(&agent_caller(), ops::DELIVERY_MERGE_ASK, &args)
    }

    fn apply_merge(&self, id: &str) -> Result<Value, ApiError> {
        let merge = DeliveryMergeOps::new(self.train.train.clone());
        let mut args = self.consent.get_row(id).unwrap().change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        Cited::apply(
            &*self.asks,
            &app_caller(),
            ops::DELIVERY_MERGE_ON,
            &args,
            &move |given| merge.call(&app_caller(), ops::DELIVERY_MERGE_ON, given),
        )
    }
}

fn missing_of(error: &ApiError) -> Vec<String> {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("missing"))
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| r["condition"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_merge_ask_is_an_agent_act_and_only_a_card_claims_the_switch() {
    let r = rig("merge-tiers");
    assert_eq!(
        r.asks.spec(ops::DELIVERY_MERGE_ASK),
        Some(OpSpec::AGENT_ACTS)
    );
    assert!(r.asks.spec(ops::DELIVERY_MERGE_ON).is_none());
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::DELIVERY_MERGE_ON, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::DELIVERY_MERGE_ON, &json!({})));
}

#[test]
fn the_merge_ask_is_refused_naming_each_missing_condition() {
    let r = rig("merge-missing");
    let error = r
        .ask_merge(json!({"project": "octo/hello", "reason": "go"}))
        .expect_err("missing");
    assert_eq!(reason(&error), "conditions_missing");
    assert_eq!(
        missing_of(&error),
        vec![
            "gatePinned",
            "floorT2AtFull",
            "testChangesT2",
            "verifiedIssue",
            "shadowCompared",
            "betaFirst",
            "caps"
        ]
    );
    r.train.train.pin_gate("octo/hello");
    let error = r
        .ask_merge(json!({"project": "octo/hello", "reason": "go"}))
        .expect_err("shadow");
    assert_eq!(missing_of(&error).len(), 6);
    assert!(!missing_of(&error).contains(&"gatePinned".to_string()));
    assert!(!r.train.train.merge_switch("octo/hello").is_on());
}

#[test]
fn the_merge_ask_needs_a_reason() {
    let r = rig("merge-reason");
    let error = r
        .ask_merge(json!({"project": "octo/hello"}))
        .expect_err("reason");
    assert_eq!(reason(&error), "bad_value");
}

#[test]
fn the_merge_card_shows_every_disagreement_and_the_user_alone_turns_it_on() {
    let r = rig("merge-card");
    r.train.train.pin_gate("octo/hello");
    r.compare();
    let reply = r
        .ask_merge(json!({"project": "octo/hello", "reason": "a week of shadow"}))
        .expect("ask");
    assert_eq!(reply["state"], "waiting", "{reply}");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    assert!(!r.train.train.merge_switch("octo/hello").is_on());
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, DELIVERY_TRAIN);
    assert_eq!(row.change["action"], "merge");
    assert_eq!(row.change["apply"]["op"], ops::DELIVERY_MERGE_ON);
    let facts = row.facts.to_string();
    assert!(facts.contains("consent-delivery-merge-on"), "{facts}");
    assert!(
        facts.contains("consent-delivery-merge-level-tiered"),
        "{facts}"
    );
    assert!(
        facts.contains("consent-delivery-merge-disagreement"),
        "{facts}"
    );
    let refused = r.asks.apply(
        &agent_caller(),
        ops::DELIVERY_MERGE_ON,
        &json!({"consentId": id}),
        &|_| Ok(json!({})),
    );
    assert!(refused.is_err());
    assert!(!r.train.train.merge_switch("octo/hello").is_on());
    let done = r.apply_merge(&id).expect("apply");
    assert_eq!(done["on"], true);
    assert!(r.train.train.merge_switch("octo/hello").is_on());
    let again = r.apply_merge(&id).expect_err("spent");
    assert_eq!(reason(&again), "needs_consent");
}

#[test]
fn a_switch_that_is_on_makes_the_merge_ask_unneeded_and_the_card_stale() {
    let r = rig("merge-stale");
    r.train.train.pin_gate("octo/hello");
    r.compare();
    let id = r
        .ask_merge(json!({"project": "octo/hello", "reason": "go"}))
        .expect("ask")["request"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    r.train.train.merge_switch("octo/hello").set(true);
    let late = r.apply_merge(&id).expect_err("stale");
    assert_eq!(reason(&late), "stale");
    let error = r
        .ask_merge(json!({"project": "octo/hello", "reason": "go"}))
        .expect_err("on");
    assert_eq!(reason(&error), "already_on");
}

#[test]
fn a_merge_dry_run_opens_no_card() {
    let r = rig("merge-dry");
    r.train.train.pin_gate("octo/hello");
    r.compare();
    let reply = r
        .ask_merge(json!({"project": "octo/hello", "reason": "go", "dryRun": true}))
        .expect("dry");
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["change"]["action"], "merge");
}

#[test]
fn the_app_may_open_the_merge_card_without_a_session() {
    let r = rig("merge-app");
    r.train.train.pin_gate("octo/hello");
    r.compare();
    let args = json!({"project": "octo/hello", "reason": "from Settings"});
    let reply = r
        .asks
        .call(&app_caller(), ops::DELIVERY_MERGE_ASK, &args)
        .expect("app ask");
    assert_eq!(reply["state"], "waiting", "{reply}");
}

#[test]
fn the_merge_ask_needs_a_project_and_names_it_on_the_card() {
    let r = rig("merge-project");
    r.train.train.pin_gate("octo/hello");
    r.compare();
    let error = r
        .ask_merge(json!({"reason": "go"}))
        .expect_err("no project");
    assert_eq!(reason(&error), "no_project");
    let error = r
        .ask_merge(json!({"project": "octo/other", "reason": "go"}))
        .expect_err("not mine");
    assert!(error.message.contains("not one of your projects"));
    let reply = r
        .ask_merge(json!({"project": "octo/hello", "reason": "go"}))
        .expect("ask");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["project"], "octo/hello");
    assert_eq!(row.change["apply"]["args"]["project"], "octo/hello");
}

#[test]
fn a_yes_turns_on_only_the_project_on_the_card() {
    let r = rig("merge-one-project");
    r.train.train.pin_gate("octo/hello");
    r.compare();
    let id = r
        .ask_merge(json!({"project": "octo/hello", "reason": "go"}))
        .expect("ask")["request"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    r.apply_merge(&id).expect("apply");
    assert!(r.train.train.merge_switch("octo/hello").is_on());
    assert!(!r.train.train.merge_switch("octo/other").is_on());
}

impl Rig {
    fn ask_permission(&self, name: &str, with_reason: bool) -> Result<Value, ApiError> {
        let mut args = json!({"project": "octo/hello", "name": name});
        if with_reason {
            args["reason"] = json!("the bot needs it");
        }
        self.asks
            .call(&agent_caller(), ops::DELIVERY_PERMISSION_ASK, &args)
    }

    fn apply_permission(&self, id: &str) -> Result<Value, ApiError> {
        let group = DeliveryPermissionOps::new(
            self.train.train.clone(),
            DeliveryMergeOps::new(self.train.train.clone()),
        );
        let mut args = self.consent.get_row(id).unwrap().change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        Cited::apply(
            &*self.asks,
            &app_caller(),
            ops::DELIVERY_PERMISSION_ON,
            &args,
            &move |given| group.call(&app_caller(), ops::DELIVERY_PERMISSION_ON, given),
        )
    }
}

#[test]
fn turning_a_github_switch_on_asks_on_a_card_and_only_the_user_applies_it() {
    use notchling_engine::forge::permission::{Gate, Permission};
    let r = rig("perm-card");
    r.train
        .train
        .set_permission("octo/hello", Permission::Release, false)
        .unwrap();
    let reply = r.ask_permission("release", true).expect("ask");
    assert_eq!(reply["state"], "waiting", "{reply}");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    assert!(!r.train.train.allows("octo/hello", Permission::Release));
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, DELIVERY_TRAIN);
    assert_eq!(row.change["action"], "permission");
    assert_eq!(row.change["apply"]["op"], ops::DELIVERY_PERMISSION_ON);
    assert!(row
        .facts
        .to_string()
        .contains("consent-delivery-permission-on"));
    let refused = r.asks.apply(
        &agent_caller(),
        ops::DELIVERY_PERMISSION_ON,
        &json!({"consentId": id}),
        &|_| Ok(json!({})),
    );
    assert!(refused.is_err());
    assert!(!r.train.train.allows("octo/hello", Permission::Release));
    let done = r.apply_permission(&id).expect("apply");
    assert_eq!(done["on"], true);
    assert!(r.train.train.allows("octo/hello", Permission::Release));
    assert!(!r.train.train.allows("octo/hello", Permission::Merge));
    let again = r.ask_permission("release", true).expect_err("already on");
    assert_eq!(reason(&again), "already_on");
}

#[test]
fn the_permission_ask_needs_a_reason_and_a_real_name() {
    let r = rig("perm-reason");
    assert_eq!(
        reason(&r.ask_permission("issues", false).expect_err("reason")),
        "bad_value"
    );
    assert_eq!(
        reason(&r.ask_permission("deploy", true).expect_err("name")),
        "bad_value"
    );
}

#[test]
fn asking_for_merge_goes_through_the_merge_conditions() {
    let r = rig("perm-merge-ask");
    let error = r.ask_permission("merge", true).expect_err("conditions");
    assert_eq!(reason(&error), "conditions_missing");
}

#[test]
fn turning_a_switch_off_needs_no_card() {
    use notchling_engine::forge::permission::{Gate, Permission};
    let r = rig("perm-off");
    let group = DeliveryPermissionOps::new(
        r.train.train.clone(),
        DeliveryMergeOps::new(r.train.train.clone()),
    );
    group
        .call(
            &app_caller(),
            ops::DELIVERY_PERMISSION_ON,
            &json!({"project": "octo/hello", "name": "comment"}),
        )
        .expect("on");
    assert!(r.train.train.allows("octo/hello", Permission::Comment));
    let off = group
        .call(
            &agent_caller(),
            ops::DELIVERY_PERMISSION_OFF,
            &json!({"project": "octo/hello", "name": "comment"}),
        )
        .expect("off");
    assert_eq!(off["changed"], true);
    assert!(!r.train.train.allows("octo/hello", Permission::Comment));
}
