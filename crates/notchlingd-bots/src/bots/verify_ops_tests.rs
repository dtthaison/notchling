use super::*;
use crate::bots_verify::tests::{open_range, rig, rig_with, Rig, NOW_MS, PROJECT, REPO};
use crate::bots_verify::turn::tests::while_two_run;
use crate::consent_testkit::agent_caller;
use notchling_work::bots::review_state::ProjectRepo;

const OTHER: &str = r#"{"class":"other","missing":[]}"#;

fn group(r: &Rig) -> Arc<VerifyOps> {
    VerifyOps::new(r.verifier.clone(), r.ops.ops.clone())
}

fn reason(e: ApiError) -> String {
    e.data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn verify(g: &VerifyOps, args: Value) -> Result<Value, ApiError> {
    g.call(&agent_caller(), ops::BOTS_VERIFY, &args)
}

fn verdicts(g: &VerifyOps, args: Value) -> Result<Value, ApiError> {
    g.call(&agent_caller(), ops::BOTS_VERDICTS, &args)
}

fn row(project: &str, number: u64, created_ms: i64) -> VerdictRow {
    VerdictRow {
        project: project.into(),
        repo: project.into(),
        number,
        class: "bug".into(),
        outcome: "reproduced".into(),
        detail: "it fails".into(),
        duplicate_of: None,
        missing: Vec::new(),
        test: None,
        issue_hash: "hash".into(),
        trust: None,
        confidence: None,
        posting: Default::default(),
        ran_on: None,
        created_ms,
    }
}

fn numbers(got: &Value) -> Vec<u64> {
    got["verdicts"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|v| v["number"].as_u64().expect("a number"))
        .collect()
}

#[test]
fn verify_acts_and_verdicts_only_reads() {
    let r = rig("verify-op-spec");
    let g = group(&r);
    assert_eq!(g.spec(ops::BOTS_VERIFY), Some(OpSpec::AGENT_ACTS));
    assert_eq!(g.spec(ops::BOTS_VERDICTS), Some(OpSpec::AGENT_READ));
    assert_eq!(g.spec(ops::BOTS_STOP), None);
    assert!(g.call(&agent_caller(), ops::BOTS_STOP, &json!({})).is_err());
}

#[test]
fn verify_answers_at_once_and_the_verdict_shows_in_verdicts() {
    let r = rig("verify-op-run");
    r.put(12, "Paste crashes");
    r.lists(&[(12, "Paste crashes")], &[]);
    r.say(OTHER);
    let g = group(&r);
    let got = verify(&g, json!({"number": 12})).expect("started");
    assert_eq!(
        got,
        json!({"project": PROJECT, "number": 12, "state": "working"})
    );
    let listed = verdicts(&g, json!({})).expect("verdicts");
    assert_eq!(listed["project"], Value::Null);
    let rows = listed["verdicts"].as_array().expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["project"], PROJECT);
    assert_eq!(rows[0]["repo"], REPO);
    assert_eq!(rows[0]["number"], 12);
    assert_eq!(rows[0]["class"], "other");
    assert_eq!(rows[0]["outcome"], "other");
    assert_eq!(rows[0]["detail"], "");
    assert_eq!(rows[0]["duplicateOf"], Value::Null);
    assert_eq!(rows[0]["missing"], json!([]));
    assert_eq!(rows[0]["test"], Value::Null);
    assert_eq!(rows[0]["createdMs"], NOW_MS);
    assert_eq!(rows[0]["trust"], "model");
    assert_eq!(rows[0]["reporter"], "collaborator");
    assert_eq!(rows[0]["confidence"], "low");
    assert_eq!(rows[0]["ranOn"], Value::Null);
    assert_eq!(rows[0]["post"], Value::Null);
    assert_eq!(rows[0]["commentUrl"], Value::Null);
    assert_eq!(rows[0]["status"], Value::Null);
    let named = verdicts(&g, json!({"project": PROJECT})).expect("named");
    assert_eq!(named["project"], PROJECT);
    assert_eq!(numbers(&named), vec![12]);
}

#[test]
fn verify_with_a_project_name_works_too() {
    let r = rig("verify-op-named");
    r.put(12, "Paste crashes");
    r.lists(&[(12, "Paste crashes")], &[]);
    r.say(OTHER);
    let got = verify(&group(&r), json!({"number": 12, "project": PROJECT})).expect("started");
    assert_eq!(got["project"], PROJECT);
    assert_eq!(r.numbers(), vec![12]);
}

#[test]
fn verify_needs_a_positive_number() {
    let r = rig("verify-op-number");
    let g = group(&r);
    assert!(verify(&g, json!({})).is_err());
    assert!(verify(&g, json!({"number": 0})).is_err());
    assert!(verify(&g, json!({"number": "12"})).is_err());
    assert!(r.github.transport().requests().is_empty());
}

#[test]
fn verify_names_why_it_refuses() {
    let r = rig("verify-op-refuse");
    r.put_as(13, "A pull request", "open", true);
    r.put_as(14, "Done", "closed", false);
    let g = group(&r);
    let err = verify(&g, json!({"number": 12, "project": "octo/nothing"})).unwrap_err();
    assert_eq!(reason(err), "no_project");
    assert_eq!(
        reason(verify(&g, json!({"number": 13})).unwrap_err()),
        "not_open"
    );
    assert_eq!(
        reason(verify(&g, json!({"number": 14})).unwrap_err()),
        "not_open"
    );
    assert_eq!(
        reason(verify(&g, json!({"number": 15})).unwrap_err()),
        "github"
    );
    assert!(r.numbers().is_empty());
    assert!(r.judge.asked().is_empty());
}

#[test]
fn verify_wants_a_name_when_two_projects_have_a_verifier() {
    let r = rig("verify-op-which");
    r.ops.install("maintainer", "octo/second");
    r.ops
        .store
        .set_project_repo(&ProjectRepo {
            project: "octo/second".into(),
            repo: "octo/second".into(),
            root: r.root.to_string_lossy().into_owned(),
            trusted: vec![],
        })
        .expect("repo");
    let err = verify(&group(&r), json!({"number": 12})).unwrap_err();
    assert_eq!(reason(err), "which_project");
}

#[test]
fn verify_says_busy_while_the_issue_is_being_checked() {
    let r = rig_with("verify-op-busy", "maintainer", true);
    r.put(12, "Paste crashes");
    r.lists(&[(12, "Paste crashes")], &[]);
    r.say(OTHER);
    let g = group(&r);
    assert!(verify(&g, json!({"number": 12})).is_ok());
    assert_eq!(
        reason(verify(&g, json!({"number": 12})).unwrap_err()),
        "busy"
    );
    assert!(r.numbers().is_empty());
    r.run_jobs();
    assert_eq!(r.numbers(), vec![12]);
    assert!(verify(&g, json!({"number": 12})).is_ok());
}

#[test]
fn verify_says_queued_while_two_others_are_checked() {
    let r = rig_with("verify-op-queued", "maintainer", true);
    open_range(&r, &[9, 10, 11, 12, 13]);
    let said = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (g, seen) = (group(&r), said.clone());
    while_two_run(&r, move || {
        for number in [9, 13] {
            let got = verify(&g, json!({"number": number})).expect("an answer");
            seen.lock().unwrap().push(got["state"].clone());
        }
    });
    assert_eq!(*said.lock().unwrap(), ["queued", "queued"]);
}

#[test]
fn verify_follows_the_bots_switch_and_verdicts_does_not() {
    let r = rig("verify-op-off");
    r.put(12, "Paste crashes");
    r.ops
        .store
        .put_verdict(&row(PROJECT, 3, 5))
        .expect("verdict");
    r.ops.switch.set(false);
    let g = group(&r);
    let err = verify(&g, json!({"number": 12})).unwrap_err();
    assert!(
        err.message.to_lowercase().contains("bots"),
        "{}",
        err.message
    );
    assert!(r.github.transport().requests().is_empty());
    assert_eq!(numbers(&verdicts(&g, json!({})).expect("read")), vec![3]);
}

#[test]
fn verdicts_come_newest_first_with_a_default_and_a_largest_limit() {
    let r = rig("verify-op-limit");
    for number in 1..=60u64 {
        r.ops
            .store
            .put_verdict(&row(PROJECT, number, number as i64 * 10))
            .expect("verdict");
    }
    let g = group(&r);
    let got = verdicts(&g, json!({})).expect("default");
    assert_eq!(numbers(&got), (51..=60).rev().collect::<Vec<u64>>());
    let few = verdicts(&g, json!({"limit": 3, "project": PROJECT})).expect("few");
    assert_eq!(numbers(&few), vec![60, 59, 58]);
    let most = verdicts(&g, json!({"limit": 500})).expect("most");
    assert_eq!(numbers(&most).len(), 50);
    assert!(verdicts(&g, json!({"limit": 0})).is_err());
    assert!(verdicts(&g, json!({"limit": "many"})).is_err());
}

#[test]
fn verdicts_without_a_project_merge_every_visible_project() {
    let r = rig("verify-op-merge");
    r.ops.install("maintainer", "octo/second");
    r.ops
        .store
        .put_verdict(&row(PROJECT, 1, 100))
        .expect("verdict");
    r.ops
        .store
        .put_verdict(&row(PROJECT, 2, 300))
        .expect("verdict");
    r.ops
        .store
        .put_verdict(&row("octo/second", 7, 200))
        .expect("verdict");
    let g = group(&r);
    let all = verdicts(&g, json!({})).expect("all");
    assert_eq!(numbers(&all), vec![2, 7, 1]);
    let cut = verdicts(&g, json!({"limit": 2})).expect("cut");
    assert_eq!(numbers(&cut), vec![2, 7]);
    let one = verdicts(&g, json!({"project": "octo/second"})).expect("one");
    assert_eq!(numbers(&one), vec![7]);
    assert_eq!(
        verdicts(&g, json!({"project": "octo/none"})).expect("none")["verdicts"],
        json!([])
    );
}

#[test]
fn a_verdict_is_shown_flat_and_marked_as_the_model_s() {
    let r = rig("verify-op-shown");
    let mut stored = row(PROJECT, 4, 9);
    stored.detail = format!("line one\nline two\u{202e}{}", "z".repeat(600));
    stored.missing = vec!["version\u{202e}".into(), "steps".into()];
    stored.test = Some("tests/paste.rs::it\nfails".into());
    stored.duplicate_of = Some(2);
    r.ops.store.put_verdict(&stored).expect("verdict");
    let got = verdicts(&group(&r), json!({})).expect("read");
    let shown_row = &got["verdicts"][0];
    let detail = shown_row["detail"].as_str().expect("detail");
    assert!(detail.starts_with("line one line two"));
    assert!(!detail.contains('\n') && !detail.contains('\u{202e}'));
    assert!(detail.chars().count() <= DETAIL_SHOWN);
    assert_eq!(shown_row["missing"], json!(["version", "steps"]));
    assert_eq!(shown_row["test"], "tests/paste.rs::it fails");
    assert_eq!(shown_row["duplicateOf"], 2);
    assert_eq!(shown_row["trust"], "model");
}

#[test]
fn verify_settings_reads_the_defaults_then_what_was_saved() {
    let r = rig("ops-settings");
    let g = group(&r);
    let spec = g.spec(ops::BOTS_VERIFY_SETTINGS_GET).expect("a spec");
    assert_eq!(spec, OpSpec::AGENT_READ);
    let got = g
        .call(&agent_caller(), ops::BOTS_VERIFY_SETTINGS_GET, &json!({}))
        .expect("settings");
    assert_eq!(got["project"], PROJECT);
    assert_eq!(got["repo"], REPO);
    assert_eq!(got["post"], "ask");
    assert_eq!(got["reproduceOn"], "mac");
    assert_eq!(got["autoQueue"], false);
    assert_eq!(got["caps"]["verdicts"], 20);
    assert_eq!(got["caps"]["comments"], 20);
    assert_eq!(got["trusted"], json!([]));
    let mut saved = r.ops.store.verify_settings(PROJECT).expect("read");
    saved.post = notchling_work::bots::verify_settings::Post::Off;
    saved.caps.insert("verdicts".into(), 4);
    r.ops
        .store
        .put_verify_settings(PROJECT, &saved)
        .expect("save");
    let got = g
        .call(
            &agent_caller(),
            ops::BOTS_VERIFY_SETTINGS_GET,
            &json!({"project": PROJECT}),
        )
        .expect("settings");
    assert_eq!(got["post"], "off");
    assert_eq!(got["caps"]["verdicts"], 4);
    let missing = g
        .call(
            &agent_caller(),
            ops::BOTS_VERIFY_SETTINGS_GET,
            &json!({"project": "nope"}),
        )
        .expect_err("no project");
    assert_eq!(reason(missing), "no_project");
}

#[test]
fn poll_now_reads_github_for_the_project_and_needs_a_running_poll() {
    let r = rig("verify-op-poll");
    let g = group(&r);
    let poll = |g: &VerifyOps, args: Value| g.call(&agent_caller(), ops::GITHUB_POLL_NOW, &args);
    assert_eq!(reason(poll(&g, json!({})).unwrap_err()), "no_poll");
    g.bind_watch(GithubWatch::new(
        r.ops.store.clone(),
        r.github.clone(),
        r.verifier.clone(),
        Arc::new(crate::github_watch::NoNotices),
    ));
    assert_eq!(
        reason(poll(&g, json!({"project": "ghost"})).unwrap_err()),
        "no_project"
    );
    r.github
        .transport()
        .ok("repos/octo/hello/issues?state=open", "[]", Some("\"e1\""));
    let got = poll(&g, json!({"project": PROJECT})).unwrap();
    assert_eq!(got["projects"], json!([PROJECT]));
    assert_eq!(got["asked"], 1);
    assert_eq!(got["started"], json!([]));
    assert_eq!(got["waiting"], json!([]));
    assert_eq!(g.spec(ops::GITHUB_POLL_NOW), Some(OpSpec::AGENT_ACTS));
    r.ops.switch.set(false);
    let asked = r.github.transport().requests().len();
    assert_eq!(
        reason(poll(&g, json!({"project": PROJECT})).unwrap_err()),
        "switch_off"
    );
    assert_eq!(r.github.transport().requests().len(), asked);
}
