use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_events::MemorySink;
use notchling_local_api::OpSpec;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

struct FakeBots {
    levels: Mutex<BTreeMap<String, String>>,
    root: String,
}

impl RulesBots for FakeBots {
    fn find(&self, project: &str, folder: Option<&str>) -> Option<(String, Option<String>)> {
        let found = match folder {
            Some(folder) => same_folder(folder, &self.root),
            None => project == "site",
        };
        found.then(|| ("site".to_string(), Some(self.root.clone())))
    }

    fn level(&self, _project: &str, bot: &str) -> Option<String> {
        self.levels.lock().unwrap().get(bot).cloned()
    }

    fn set_level(&self, _project: &str, bot: &str, level: &str) -> Result<usize, String> {
        let mut levels = self.levels.lock().unwrap();
        match levels.get_mut(bot) {
            Some(was) => {
                *was = level.to_string();
                Ok(1)
            }
            None => Ok(0),
        }
    }
}

struct Rig {
    consent: Arc<ConsentOps>,
    checks: Arc<ChecksOps>,
    asks: Arc<ChecksAsks>,
    project: PathBuf,
    bots: Arc<FakeBots>,
    data: PathBuf,
    _tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("projects-rules-{tag}"));
    let project = tmp.path("project");
    std::fs::create_dir_all(project.join(".notchling")).ok();
    let project = std::fs::canonicalize(&project).unwrap_or(project);
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).ok();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent(room, inbox, Arc::new(MemorySink::new()));
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    let asks = ChecksAsks::new(consent.clone(), checks.clone());
    let bots = Arc::new(FakeBots {
        levels: Mutex::new(BTreeMap::from([
            (REVIEWER.to_string(), "off".to_string()),
            (VERIFIER.to_string(), "watch".to_string()),
        ])),
        root: project.display().to_string(),
    });
    checks.link_rules_bots(bots.clone());
    Rig {
        consent,
        checks,
        asks,
        project,
        bots,
        data,
        _tmp: tmp,
    }
}

fn reason(error: &ApiError) -> String {
    error
        .data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

impl Rig {
    fn path(&self) -> String {
        self.project.display().to_string()
    }

    fn me(&self) -> notchling_local_api::Bound {
        notchling_local_api::bind_identity(Some(AgentIdentity {
            root: Some("/usr/bin/claude:1734000000".to_string()),
            folder: Some(self.path()),
            ..crate::consent_testkit::verified("s-test")
        }))
    }

    fn read(&self) -> Value {
        self.asks
            .call(
                &agent_caller(),
                ops::PROJECTS_RULES,
                &json!({"project": self.path()}),
            )
            .expect("read")
    }

    fn on(&self, rule: Rule) -> bool {
        self.read()["rules"][usize::from(rule.number() - 1)]["on"] == true
    }

    fn ask(&self, mut args: Value) -> Result<Value, ApiError> {
        args["project"] = json!(self.path());
        args["reason"] = json!("keep main green");
        self.asks
            .call(&agent_caller(), ops::PROJECTS_RULES_REQUEST_SET, &args)
    }

    fn user_sets(&self, rule: &str, on: bool) -> Value {
        self.asks
            .call(
                &app_caller(),
                ops::PROJECTS_RULES_SET,
                &json!({"project": self.path(), "rule": rule, "on": on}),
            )
            .expect("user sets")
    }

    fn cite(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        assert_eq!(row.change["apply"]["op"], ops::PROJECTS_RULES_SET);
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let asks = self.asks.clone();
        Cited::apply(
            &*self.asks,
            &app_caller(),
            ops::PROJECTS_RULES_SET,
            &args,
            &move |given| asks.call(&app_caller(), ops::PROJECTS_RULES_SET, given),
        )
    }

    fn open_cards(&self) -> usize {
        self.consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.kind == CHECKS_APPROVE && r.target.contains("#rule-") && r.state.open())
            .count()
    }
}

#[test]
fn reading_is_an_agent_read_asking_an_act_and_setting_is_the_apps() {
    let r = rig("tiers");
    assert_eq!(r.asks.spec(ops::PROJECTS_RULES), Some(OpSpec::AGENT_READ));
    assert_eq!(
        r.asks.spec(ops::PROJECTS_RULES_REQUEST_SET),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(r.asks.spec(ops::PROJECTS_RULES_SET), Some(OpSpec::APP));
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::PROJECTS_RULES_SET, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::PROJECTS_RULES_SET, &json!({"rule": "proven"})));
}

#[test]
fn the_read_lists_five_rules_and_the_hard_rule_has_no_switch() {
    let r = rig("read");
    let reply = r.read();
    let rows = reply["rules"].as_array().unwrap();
    let ids: Vec<&str> = rows.iter().filter_map(|row| row["rule"].as_str()).collect();
    assert_eq!(ids, ["proven", "person", "grader", "doors", "corrections"]);
    assert!(rows.iter().all(|row| row["on"] == false), "{reply}");
    assert!(rows
        .iter()
        .all(|row| row["coverage"].as_array().map(Vec::len) == Some(4)));
    assert_eq!(reply["hardRule"]["switch"], false);
    assert_eq!(reply["hardRule"]["on"], true);
    assert_eq!(reply["botProject"], "site");
    assert_eq!(reply["folder"], json!(r.path()));
    let by_name = r
        .asks
        .call(
            &agent_caller(),
            ops::PROJECTS_RULES,
            &json!({"project": "site"}),
        )
        .expect("by name");
    assert_eq!(by_name["folder"], json!(r.path()));
    let none = r
        .asks
        .call(
            &agent_caller(),
            ops::PROJECTS_RULES,
            &json!({"project": "nope"}),
        )
        .expect_err("no project");
    assert_eq!(reason(&none), "no_project");
}

#[test]
fn turning_proven_on_in_its_own_project_applies_with_no_card() {
    let r = rig("free");
    let _me = r.me();
    let reply = r.ask(json!({"rule": "proven", "on": true})).expect("free");
    assert_eq!(reply["free"], true, "{reply}");
    assert_eq!(reply["state"], "applied");
    assert!(r.checks.gate_settings_of(&r.path()).unwrap().on);
    assert!(r.on(Rule::Corrections));
    assert_eq!(r.open_cards(), 0);
}

#[test]
fn turning_a_rule_off_asks_on_one_card_and_changes_nothing_until_yes() {
    let r = rig("off");
    r.user_sets("proven", true);
    let _me = r.me();
    let reply = r.ask(json!({"rule": 1, "on": false})).expect("asks");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.open_cards(), 1);
    assert!(r.on(Rule::Proven));
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "rule_set");
    assert_eq!(row.facts[0]["line"], "consent-checks-rule-off");
    assert_eq!(row.facts[0]["args"]["rule"], "proven");
    r.cite(&id).expect("yes");
    assert!(!r.on(Rule::Proven));
    assert!(r.cite(&id).is_err());
}

#[test]
fn turning_a_bot_rule_on_asks_even_in_its_own_project() {
    let r = rig("bot-on");
    let _me = r.me();
    let reply = r.ask(json!({"rule": "person", "on": true})).expect("asks");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert!(!r.on(Rule::Person));
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    r.cite(&id).expect("yes");
    assert_eq!(
        r.bots.level("site", REVIEWER).as_deref(),
        Some(BOT_ON_LEVEL)
    );
    assert!(r.on(Rule::Person));
}

#[test]
fn another_projects_rule_asks_on_a_card() {
    let r = rig("other");
    let reply = r.ask(json!({"rule": "proven", "on": true})).expect("asks");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert!(!r.on(Rule::Proven));
}

#[test]
fn a_rule_changed_since_it_was_read_or_shown_is_stale() {
    let r = rig("stale");
    let _me = r.me();
    let err = r
        .ask(json!({"rule": "grader", "on": true, "expected": true}))
        .expect_err("stale");
    assert_eq!(reason(&err), "stale");
    let reply = r.ask(json!({"rule": "grader", "on": true})).expect("asks");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    r.bots.set_level("site", VERIFIER, "active").unwrap();
    let err = r.cite(&id).expect_err("stale");
    assert_eq!(reason(&err), "stale");
    let err = r
        .asks
        .call(
            &app_caller(),
            ops::PROJECTS_RULES_SET,
            &json!({"project": r.path(), "rule": "grader", "on": false, "was": false}),
        )
        .expect_err("was");
    assert_eq!(reason(&err), "stale");
}

#[test]
fn a_dry_run_shows_what_would_happen_and_opens_no_card() {
    let r = rig("dry");
    let _me = r.me();
    let free = r
        .ask(json!({"rule": "proven", "on": true, "dryRun": true}))
        .expect("dry free");
    assert_eq!(free["would"], "apply", "{free}");
    assert!(!r.on(Rule::Proven));
    let card = r
        .ask(json!({"rule": "person", "on": true, "dryRun": true}))
        .expect("dry card");
    assert_eq!(card["would"], "ask", "{card}");
    assert_eq!(card["change"]["apply"]["op"], ops::PROJECTS_RULES_SET);
    assert_eq!(r.open_cards(), 0);
}

#[test]
fn unknown_and_hard_rules_are_refused() {
    let r = rig("refused");
    let _me = r.me();
    let err = r
        .ask(json!({"rule": "speed", "on": true}))
        .expect_err("unknown");
    assert_eq!(reason(&err), "unknown_rule");
    for hard in [HARD_RULE, "merge", "deploy", "0"] {
        let err = r.ask(json!({"rule": hard, "on": false})).expect_err("hard");
        assert_eq!(reason(&err), "hard_rule", "{hard}");
    }
    let err = r
        .ask(json!({"rule": "doors", "on": true}))
        .expect_err("doors");
    assert_eq!(reason(&err), "not_settable");
    let err = r
        .ask(json!({"rule": "proven", "on": false}))
        .expect_err("same");
    assert_eq!(reason(&err), "no_change");
    assert_eq!(r.open_cards(), 0);
}

#[test]
fn doors_read_the_delivery_file() {
    let r = rig("doors");
    assert!(!r.on(Rule::Doors));
    std::fs::write(
        r.project.join(".notchling/delivery.json"),
        r#"{"version":1,"approvers":["a"],"tiers":{"t2":[".github/**"]}}"#,
    )
    .unwrap();
    assert!(r.on(Rule::Doors));
}

#[test]
fn the_mistake_log_has_its_own_switch() {
    let r = rig("mistakes");
    r.user_sets("proven", true);
    assert!(r.on(Rule::Corrections));
    assert!(!crate::checks_mistakes::log_off(&r.data, &r.path()));
    r.user_sets("corrections", false);
    assert!(!r.on(Rule::Corrections));
    assert!(r.on(Rule::Proven));
    assert!(crate::checks_mistakes::log_off(&r.data, &r.path()));
}
