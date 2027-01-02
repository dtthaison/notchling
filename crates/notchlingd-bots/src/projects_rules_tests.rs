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
    installed: Mutex<Vec<String>>,
    expired: Mutex<Vec<String>>,
    triggers: Mutex<Vec<(String, bool)>>,
}

impl RulesBots for FakeBots {
    fn set_triggers(&self, _project: &str, bot: &str, on: bool) -> Result<(), String> {
        self.triggers.lock().unwrap().push((bot.to_string(), on));
        Ok(())
    }

    fn find(&self, project: &str, folder: Option<&str>) -> Option<(String, Option<String>)> {
        if folder.is_none() && project == "lonely" {
            return Some(("lonely".to_string(), None));
        }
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

    fn install(&self, _project: &str, bot: &str) -> Result<(), String> {
        self.installed.lock().unwrap().push(bot.to_string());
        self.levels
            .lock()
            .unwrap()
            .insert(bot.to_string(), "watch".to_string());
        Ok(())
    }

    fn grant_live(&self, _project: &str, bot: &str) -> bool {
        !self.expired.lock().unwrap().iter().any(|b| b == bot)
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

const CHECKS_FILE: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","hi"]}]}},"env":{"pass":["PATH"]}}"#;

fn rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("projects-rules-{tag}"));
    let project = tmp.path("project");
    std::fs::create_dir_all(project.join(".notchling")).ok();
    std::fs::write(project.join(".notchling/checks.json"), CHECKS_FILE).ok();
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
        installed: Mutex::new(Vec::new()),
        expired: Mutex::new(Vec::new()),
        triggers: Mutex::new(Vec::new()),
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

    fn approve(&self) {
        let config = self
            .checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_GET,
                &json!({"path": self.path()}),
            )
            .expect("config");
        let hash = config["sets"][0]["hash"].clone();
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_APPROVE,
                &json!({"path": self.path(), "set": "fast", "hash": hash}),
            )
            .expect("approve");
    }

    fn setup_cards(&self) -> Vec<notchling_engine::consent::Consent> {
        let target = format!("{}#setup", self.path());
        self.consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.kind == CHECKS_APPROVE && r.target == target && r.state.open())
            .collect()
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
    let on: Vec<&str> = rows
        .iter()
        .filter(|row| row["on"] == true)
        .filter_map(|row| row["rule"].as_str())
        .collect();
    assert_eq!(on, ["corrections"], "{reply}");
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
    r.approve();
    let _me = r.me();
    let reply = r.ask(json!({"rule": "proven", "on": true})).expect("free");
    assert_eq!(reply["free"], true, "{reply}");
    assert_eq!(reply["state"], "applied");
    assert!(r.checks.gate_settings_of(&r.path()).unwrap().on);
    assert!(r.on(Rule::Corrections));
    assert_eq!(r.open_cards(), 0);
}

#[cfg(unix)]
#[test]
fn a_stricter_rule_from_a_worktree_of_the_project_applies_with_no_card() {
    use crate::git_testkit::git;
    let r = rig("lane");
    r.approve();
    git(&r.project, &["init", "-q", "-b", "main"]);
    git(&r.project, &["add", "."]);
    git(&r.project, &["commit", "-q", "-m", "first"]);
    let lane = r._tmp.path("lane");
    let at = lane.display().to_string();
    git(&r.project, &["worktree", "add", "-q", "-b", "lane", &at]);
    let _me = notchling_local_api::bind_identity(Some(AgentIdentity {
        folder: Some(at),
        ..crate::consent_testkit::verified("s-test")
    }));
    let reply = r.ask(json!({"rule": "proven", "on": true})).expect("free");
    assert_eq!(reply["free"], true, "{reply}");
    assert!(r.checks.gate_settings_of(&r.path()).unwrap().on);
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
fn turning_the_grader_on_without_a_verifier_adds_it_on_the_one_card() {
    let r = rig("adds-bot");
    r.bots.levels.lock().unwrap().remove(VERIFIER);
    let _me = r.me();
    let reply = r.ask(json!({"rule": "grader", "on": true})).expect("asks");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.open_cards(), 1);
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["installs"], json!([VERIFIER]));
    let lines: Vec<&str> = row
        .facts
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["line"].as_str())
        .collect();
    assert_eq!(
        lines,
        ["consent-checks-rule-on", "consent-checks-rule-adds-bot"]
    );
    r.cite(&id).expect("yes");
    assert_eq!(
        *r.bots.installed.lock().unwrap(),
        vec![VERIFIER.to_string()]
    );
    assert_eq!(
        r.bots.level("site", VERIFIER).as_deref(),
        Some(BOT_ON_LEVEL)
    );
    assert!(r.on(Rule::Grader));
}

#[test]
fn a_bot_rule_whose_grant_expired_reads_broken_with_renew() {
    let r = rig("expired");
    r.bots.set_level("site", VERIFIER, BOT_ON_LEVEL).unwrap();
    assert_eq!(r.read()["rules"][2]["broken"], false);
    r.bots.expired.lock().unwrap().push(VERIFIER.to_string());
    let reply = r.read();
    let row = &reply["rules"][2];
    assert_eq!(row["on"], true, "{reply}");
    assert_eq!(row["broken"], true, "{reply}");
    assert_eq!(row["why"], rules::GRANT_EXPIRED);
    assert_eq!(row["renew"], VERIFIER);
    let _me = r.me();
    let off = r.ask(json!({"rule": "grader", "on": false})).expect("asks");
    assert_eq!(off["state"], "waiting", "{off}");
}

#[test]
fn another_projects_rule_asks_on_a_card() {
    let r = rig("other");
    r.approve();
    let reply = r.ask(json!({"rule": "proven", "on": true})).expect("asks");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert_eq!(r.open_cards(), 1);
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
    r.approve();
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
    r.user_sets("corrections", true);
    assert!(r.on(Rule::Corrections));
    assert!(!crate::checks_mistakes::log_off(&r.data, &r.path()));
}

#[test]
fn the_mistake_log_logs_as_today_until_turned_off_even_with_the_gate_off() {
    let r = rig("mistakes-gate-off");
    assert!(!r.on(Rule::Proven));
    assert!(r.on(Rule::Corrections));
    assert!(!crate::checks_mistakes::log_off(&r.data, &r.path()));
    let _me = r.me();
    let reply = r
        .ask(json!({"rule": "corrections", "on": false}))
        .expect("asks");
    assert_eq!(reply["state"], "waiting", "{reply}");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    r.cite(&id).expect("yes");
    assert!(!r.on(Rule::Corrections));
    assert!(crate::checks_mistakes::log_off(&r.data, &r.path()));
}

#[test]
fn every_mistake_source_finds_the_off_switch_by_its_project_root() {
    let r = rig("sources");
    std::fs::create_dir_all(r.project.join(".git")).unwrap();
    std::fs::write(
        r.project.join(".git/config"),
        "[remote \"origin\"]\n\turl = https://github.com/acme/site.git\n",
    )
    .unwrap();
    std::fs::create_dir_all(r.project.join("src/deep")).unwrap();
    let raw = r._tmp.path("project").display().to_string();
    let deep = r.project.join("src/deep").display().to_string();
    let trailing = format!("{}/", r.path());
    for source in [&r.path(), &raw, &deep, &trailing, "acme/site"] {
        assert!(
            !crate::checks_mistakes::log_off(&r.data, source),
            "{source}"
        );
    }
    r.user_sets("corrections", false);
    for source in [&r.path(), &raw, &deep, &trailing, "acme/site"] {
        assert!(crate::checks_mistakes::log_off(&r.data, source), "{source}");
    }
    assert!(!crate::checks_mistakes::log_off(&r.data, "acme/other"));
    assert!(!crate::checks_mistakes::log_off(&r.data, "site"));
}

#[test]
fn turning_proven_on_before_setup_routes_to_the_setup_card() {
    let r = rig("needs-setup");
    let _me = r.me();
    let reply = r.ask(json!({"rule": "proven", "on": true})).expect("setup");
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert!(reply.get("free").is_none(), "{reply}");
    let cards = r.setup_cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].change["action"], "setup");
    assert_eq!(r.open_cards(), 0);
    assert!(!r.on(Rule::Proven));
    let dry = r
        .ask(json!({"rule": "proven", "on": true, "dryRun": true}))
        .expect("dry");
    assert_eq!(dry["would"], "ask", "{dry}");
    assert_eq!(dry["change"]["action"], "setup");
}

#[test]
fn a_damaged_rules_file_refuses_changes_and_is_kept() {
    let r = rig("damaged");
    let file = r.data.join(notchling_work::checks::rules::FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{oops").unwrap();
    let err = r
        .asks
        .call(
            &app_caller(),
            ops::PROJECTS_RULES_SET,
            &json!({"project": r.path(), "rule": "corrections", "on": false}),
        )
        .expect_err("damaged");
    assert!(
        err.message
            .starts_with(notchling_work::checks::rules::BROKEN),
        "{}",
        err.message
    );
    assert_eq!(reason(&err), "broken");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{oops");
    assert!(crate::checks_mistakes::log_off(&r.data, &r.path()));
}

#[test]
fn a_damaged_rules_file_breaks_only_the_corrections_row() {
    let r = rig("damaged-row");
    r.approve();
    let file = r.data.join(notchling_work::checks::rules::FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{oops").unwrap();
    let reply = r.read();
    let rows = reply["rules"].as_array().unwrap();
    assert_eq!(rows.len(), 5, "{reply}");
    let broken: Vec<&str> = rows
        .iter()
        .filter(|row| row["broken"] == true)
        .filter_map(|row| row["rule"].as_str())
        .collect();
    assert_eq!(broken, ["corrections"], "{reply}");
    assert_eq!(rows[4]["on"], false);
    let _me = r.me();
    let err = r
        .ask(json!({"rule": "corrections", "on": true}))
        .expect_err("broken");
    assert_eq!(reason(&err), "broken");
    let free = r.ask(json!({"rule": "proven", "on": true})).expect("free");
    assert_eq!(free["free"], true, "{free}");
    assert!(r.on(Rule::Proven));
    let card = r.ask(json!({"rule": "person", "on": true})).expect("card");
    assert_eq!(card["state"], "waiting", "{card}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{oops");
}

#[test]
fn a_setup_card_replays_only_for_the_same_request() {
    let r = rig("setup-key");
    let _me = r.me();
    let proven = json!({"rule": "proven", "on": true, "consent": {"key": "k-setup"}});
    let first = r.ask(proven.clone()).expect("setup");
    assert_eq!(first["state"], "waiting", "{first}");
    assert_eq!(r.setup_cards().len(), 1);
    let again = r.ask(proven).expect("replay");
    assert_eq!(again["request"]["id"], first["request"]["id"], "{again}");
    let other = r
        .ask(json!({"rule": "corrections", "on": false, "consent": {"key": "k-setup"}}))
        .expect_err("reused");
    assert_eq!(reason(&other), "key_reused");
    let off = r
        .ask(json!({"rule": "proven", "on": false, "consent": {"key": "k-setup"}}))
        .expect_err("reused");
    assert_eq!(reason(&off), "key_reused");
    assert_eq!(r.setup_cards().len(), 1);
    assert_eq!(r.open_cards(), 0);
}

#[test]
fn a_key_replays_before_the_no_change_check() {
    let r = rig("keys");
    r.approve();
    let _me = r.me();
    let free = json!({"rule": "proven", "on": true, "consent": {"key": "k-free"}});
    let first = r.ask(free.clone()).expect("free");
    assert_eq!(first["free"], true, "{first}");
    let again = r.ask(free).expect("replay");
    assert_eq!(again, first);
    let reused = r
        .ask(json!({"rule": "proven", "on": false, "consent": {"key": "k-free"}}))
        .expect_err("reused");
    assert_eq!(reason(&reused), "key_reused");
    let card = json!({"rule": "corrections", "on": false, "consent": {"key": "k-card"}});
    let asked = r.ask(card.clone()).expect("card");
    let id = asked["request"]["id"].as_str().unwrap().to_string();
    r.cite(&id).expect("yes");
    assert!(!r.on(Rule::Corrections));
    let replayed = r.ask(card).expect("replay after apply");
    assert_eq!(replayed["request"]["id"], json!(id), "{replayed}");
    let plain = r
        .ask(json!({"rule": "corrections", "on": false}))
        .expect_err("no change");
    assert_eq!(reason(&plain), "no_change");
}

#[test]
fn the_card_carries_the_folder_and_an_unlinked_project_is_refused() {
    let r = rig("folder");
    let _me = r.me();
    let reply = r
        .asks
        .call(
            &agent_caller(),
            ops::PROJECTS_RULES_REQUEST_SET,
            &json!({"project": "site", "rule": "person", "on": true}),
        )
        .expect("asks");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["folder"], json!(r.path()));
    assert_eq!(row.change["apply"]["args"]["project"], json!(r.path()));
    assert_eq!(row.target, format!("{}#rule-person", r.path()));
    r.cite(&id).expect("yes");
    assert!(r.on(Rule::Person));
    let err = r
        .asks
        .call(
            &agent_caller(),
            ops::PROJECTS_RULES_REQUEST_SET,
            &json!({"project": "lonely", "rule": "grader", "on": true}),
        )
        .expect_err("no folder");
    assert_eq!(reason(&err), "not_linked");
    assert_eq!(r.open_cards(), 0);
}

#[test]
fn turning_the_grader_on_and_off_turns_the_verifier_trigger_on_and_off() {
    let r = rig("grader-trigger");
    r.user_sets("grader", true);
    assert!(r.on(Rule::Grader));
    r.user_sets("person", true);
    r.user_sets("grader", false);
    assert_eq!(
        *r.bots.triggers.lock().unwrap(),
        vec![(VERIFIER.to_string(), true), (VERIFIER.to_string(), false)]
    );
}

fn verify_heads_triggers(store: &BotStore) -> Vec<bool> {
    store
        .list_triggers(VERIFIER, "site")
        .unwrap()
        .into_iter()
        .filter(|t| t.recipe == templates::VERIFY_HEADS_RECIPE)
        .map(|t| t.on)
        .collect()
}

#[test]
fn the_store_adds_the_verify_heads_trigger_once_and_turns_it_off_and_on() {
    let store = Arc::new(BotStore::in_memory_for_tests());
    let bots = StoreBots::new(store.clone());
    bots.set_triggers("site", VERIFIER, false).unwrap();
    assert!(verify_heads_triggers(&store).is_empty());
    bots.set_triggers("site", VERIFIER, true).unwrap();
    assert_eq!(verify_heads_triggers(&store), vec![true]);
    bots.set_triggers("site", VERIFIER, false).unwrap();
    assert_eq!(verify_heads_triggers(&store), vec![false]);
    bots.set_triggers("site", VERIFIER, true).unwrap();
    assert_eq!(verify_heads_triggers(&store), vec![true]);
}
