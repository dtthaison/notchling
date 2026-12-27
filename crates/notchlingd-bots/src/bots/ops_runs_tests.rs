use super::*;
use notchling_work::bots::{Outcome, Run};
use notchling_work::github::write_fake::FAKE_TOKEN;

fn failed_run(r: &Rig, id: &str, trigger: Option<String>) {
    let run = Run {
        id: id.into(),
        item: None,
        trigger,
        machine: "m".into(),
        tool: "agy".into(),
        model: String::new(),
        idem_key: id.into(),
        started: 1,
        ended: None,
        outcome: None,
    };
    r.store.start_run(&run).unwrap();
    r.store.end_run(id, 2, Outcome::Failed).unwrap();
}

#[test]
fn runs_default_and_cap_their_limit() {
    let r = rig("runs", true);
    r.install("review-only", "p");
    let out = r.agent(ops::BOTS_RUNS, json!({"limit": 100000})).unwrap();
    assert_eq!(out["runs"], json!([]));
    assert_eq!(
        r.agent(ops::BOTS_RUNS, json!({"project": "ghost"}))
            .map(|_| ())
            .err(),
        None
    );
}

#[test]
fn a_failed_run_lists_its_reason_without_a_token_or_a_path() {
    let r = rig("run-reason", true);
    for id in ["r1", "r2"] {
        failed_run(&r, id, None);
    }
    let told = format!("GitHub refused {FAKE_TOKEN}, see /Users/x/log");
    r.store.set_run_note("r2", &told).unwrap();
    let out = r.agent(ops::BOTS_RUNS, json!({})).unwrap();
    assert_eq!(out["runs"][0]["note"], "GitHub refused ghs_***, see …");
    assert_eq!(out["runs"][1]["note"], Value::Null);
}

#[test]
fn a_run_note_hides_an_email_a_key_and_a_home_path() {
    let r = rig("run-note-secrets", true);
    failed_run(&r, "r1", None);
    let key = concat!("sk", "-proj-0123456789abcdefgh");
    let told =
        format!("mail carol.jones@private.example.com about \"{key}\" in /Users/carol/notes.txt");
    r.store.set_run_note("r1", &told).unwrap();
    let out = r.agent(ops::BOTS_RUNS, json!({})).unwrap();
    assert_eq!(
        out["runs"][0]["note"],
        "mail c***@p***.com about \"sk-***\" in …"
    );
}

#[test]
fn runs_without_a_project_list_only_the_callers_organization() {
    let r = rig("runs-orgs", true);
    let mut triggers = Vec::new();
    for (project, org) in [("mine", "org-a"), ("theirs", "org-b")] {
        r.app(
            ops::BOTS_INSTALL,
            json!({"template": "review-only", "project": project, "organization": org,
                "schedule": "0 9 * * *"}),
        )
        .unwrap();
        let list = r.store.list_triggers("reviewer", project).unwrap();
        triggers.push(list[0].id.clone());
    }
    failed_run(&r, "mine-1", Some(triggers[0].clone()));
    failed_run(&r, "theirs-1", Some(triggers[1].clone()));
    failed_run(&r, "theirs-2", Some(triggers[1].clone()));
    failed_run(&r, "of-nobody", None);
    r.c.who.lock().unwrap().organization = Some("org-a".to_string());
    let ids = |out: Value| -> Vec<String> {
        let rows = out["runs"].as_array().unwrap();
        rows.iter()
            .map(|row| row["id"].as_str().unwrap().to_string())
            .collect()
    };
    for args in [
        json!({}),
        json!({"limit": 1}),
        json!({"bot": "reviewer"}),
        json!({"project": "mine"}),
    ] {
        assert_eq!(ids(r.agent(ops::BOTS_RUNS, args).unwrap()), ["mine-1"]);
    }
    assert_eq!(
        ids(r.app(ops::BOTS_RUNS, json!({})).unwrap()),
        ["of-nobody", "theirs-2", "theirs-1", "mine-1"]
    );
}
