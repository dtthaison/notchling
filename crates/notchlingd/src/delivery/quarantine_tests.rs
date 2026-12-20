use super::*;
use crate::delivery_propose::FilePull;
use notchling_engine::delivery::pull::{Failure, Opened};
use notchling_engine::delivery::source::Source;
use notchling_engine::delivery::train::quarantine::{Entry, MAX_BYTES};
use notchling_engine::github::{FakeGitHub, Repo};
use notchling_local_api::{ClientKind, Tier};
use std::sync::Mutex;

const REPO: &str = include_str!("../../../engine/tests/fixtures/github/delivery_repo.json");
const FILE: &str = "repos/octo/hello/contents/.notchling/quarantine.json";

type Seen = (Option<String>, String, String, String);

struct Records {
    seen: Mutex<Vec<Seen>>,
    answer: Result<Opened, Failure>,
}

impl Proposer for Records {
    fn open(
        &self,
        _: Option<&str>,
        _: &Repo,
        _: &notchling_engine::delivery::edit::Edit,
    ) -> Result<Opened, Failure> {
        Err(Failure::Github("not_set_up"))
    }

    fn open_file(
        &self,
        project: Option<&str>,
        repo: &Repo,
        file: &FilePull,
    ) -> Result<Opened, Failure> {
        self.seen.lock().unwrap().push((
            project.map(str::to_string),
            repo.full(),
            file.content.clone(),
            file.title.clone(),
        ));
        self.answer.clone()
    }
}

fn entry(test: &str, expires: &str) -> Entry {
    Entry {
        test: test.into(),
        check: "rust-test".into(),
        os: None,
        issue: 41,
        added: "2026-12-01".into(),
        expires: expires.into(),
        evidence: vec!["https://x.test/1".into(), "https://x.test/2".into()],
    }
}

fn file_of(entries: &[Entry]) -> String {
    notchling_engine::delivery::train::quarantine::render(entries)
}

fn opened() -> Opened {
    Opened {
        number: 9,
        url: "https://github.com/octo/hello/pull/9".into(),
        branch: "agent/delivery-unquarantine-0123456789".into(),
        base: "main".into(),
        adopt: false,
    }
}

fn group(
    file: Option<&str>,
    answer: Result<Opened, Failure>,
) -> (Arc<DeliveryQuarantine>, Arc<Records>) {
    let gh = Arc::new(FakeGitHub::fake());
    gh.transport().ok("repos/octo/hello", REPO, None);
    gh.transport().status(
        "repos/octo/hello/contents/.notchling/delivery.json",
        404,
        &[],
    );
    match file {
        Some(text) => gh.transport().ok(FILE, text, None),
        None => gh.transport().status(FILE, 404, &[]),
    };
    let source: Arc<dyn Source> = gh;
    let ops = Arc::new(
        DeliveryOps::build(
            source,
            std::env::temp_dir(),
            Arc::new(|| vec![("hello-app".to_string(), "octo/hello".to_string())]),
        )
        .with_clock(Arc::new(|| 1_796_472_000)),
    );
    let records = Arc::new(Records {
        seen: Mutex::new(Vec::new()),
        answer,
    });
    (DeliveryQuarantine::new(ops, records.clone()), records)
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

fn remove_args(test: &str) -> Value {
    json!({"project": "octo/hello", "test": test, "reason": "fixed in #50"})
}

#[test]
fn the_list_shows_each_test_and_marks_the_ones_that_ended() {
    let text = file_of(&[entry("alpha", "2099-01-01"), entry("beta", "2026-12-02")]);
    let (group, _) = group(Some(&text), Ok(opened()));
    let reply = group.list(&json!({"project": "octo/hello"})).expect("list");
    assert_eq!(reply["state"], "valid");
    assert_eq!(reply["path"], ".notchling/quarantine.json");
    assert_eq!(reply["max"], 15);
    assert_eq!(reply["days"], 14);
    let rows = reply["entries"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["test"], "alpha");
    assert_eq!(rows[0]["expired"], false);
    assert_eq!(rows[1]["expired"], true);
}

#[test]
fn a_project_without_the_file_has_nothing_quarantined() {
    let (group, _) = group(None, Ok(opened()));
    let reply = group.list(&json!({"project": "octo/hello"})).expect("list");
    assert_eq!(reply["state"], "missing");
    assert_eq!(reply["entries"], json!([]));
}

#[test]
fn a_file_that_does_not_parse_is_broken_and_says_why() {
    for text in [
        "{".to_string(),
        r#"[{"test":"a","extra":1}]"#.to_string(),
        " ".repeat(MAX_BYTES + 1),
    ] {
        let (group, _) = group(Some(&text), Ok(opened()));
        let reply = group.list(&json!({"project": "octo/hello"})).expect("list");
        assert_eq!(reply["state"], "broken");
        assert!(!reply["problem"].as_str().unwrap().is_empty());
        assert_eq!(reply["entries"], json!([]));
    }
}

#[test]
fn a_project_is_needed() {
    let (group, _) = group(None, Ok(opened()));
    let error = group.list(&json!({})).expect_err("no project");
    assert_eq!(reason(&error), "no_project");
}

#[test]
fn a_removal_hands_the_file_without_the_test_to_the_bot() {
    let text = file_of(&[entry("alpha", "2099-01-01"), entry("beta", "2099-01-01")]);
    let (group, records) = group(Some(&text), Ok(opened()));
    let reply = group.propose(&remove_args("alpha")).expect("propose");
    assert_eq!(reply["pull"]["number"], 9);
    assert_eq!(reply["removed"], json!(["alpha"]));
    let seen = records.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0.as_deref(), Some("hello-app"));
    assert_eq!(seen[0].1, "octo/hello");
    assert!(!seen[0].2.contains("alpha"));
    assert!(seen[0].2.contains("beta"));
    assert!(seen[0].3.contains("alpha"));
}

#[test]
fn a_test_that_is_not_quarantined_opens_nothing() {
    let text = file_of(&[entry("alpha", "2099-01-01")]);
    let (group, records) = group(Some(&text), Ok(opened()));
    let error = group.propose(&remove_args("gamma")).expect_err("not there");
    assert_eq!(reason(&error), "not_found");
    assert!(records.seen.lock().unwrap().is_empty());
}

#[test]
fn a_project_without_the_file_has_nothing_to_remove() {
    let (group, records) = group(None, Ok(opened()));
    let error = group.propose(&remove_args("alpha")).expect_err("no file");
    assert_eq!(reason(&error), "not_found");
    assert!(records.seen.lock().unwrap().is_empty());
}

#[test]
fn a_broken_file_is_not_rewritten() {
    let (group, records) = group(Some("{"), Ok(opened()));
    let error = group.propose(&remove_args("alpha")).expect_err("broken");
    assert_eq!(reason(&error), "unreadable");
    assert!(records.seen.lock().unwrap().is_empty());
}

#[test]
fn a_removal_needs_a_test_and_a_plain_reason() {
    let text = file_of(&[entry("alpha", "2099-01-01")]);
    let (group, records) = group(Some(&text), Ok(opened()));
    for bad in [
        json!({"project": "octo/hello", "reason": "x"}),
        json!({"project": "octo/hello", "test": "alpha"}),
        json!({"project": "octo/hello", "test": "alpha", "reason": "  "}),
        json!({"project": "octo/hello", "test": "alpha", "reason": "a\nb"}),
        json!({"project": "octo/hello", "test": "alpha", "reason": "x".repeat(201)}),
        json!({"project": "octo/hello", "test": 5, "reason": "x"}),
    ] {
        let error = group.propose(&bad).expect_err("bad");
        assert_eq!(reason(&error), "bad_value", "{bad}");
    }
    assert!(records.seen.lock().unwrap().is_empty());
}

#[test]
fn a_refused_pull_request_is_told_with_its_reason() {
    let text = file_of(&[entry("alpha", "2099-01-01")]);
    let (group, _) = group(Some(&text), Err(Failure::Github("vault_off")));
    let error = group.propose(&remove_args("alpha")).expect_err("refused");
    assert_eq!(reason(&error), "vault_off");
}

#[test]
fn an_agent_may_list_and_ask_to_remove() {
    let (group, _) = group(None, Ok(opened()));
    assert_eq!(
        group.spec("delivery.quarantine.list"),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        group.spec("delivery.quarantine.propose"),
        Some(OpSpec::AGENT_ACTS)
    );
    assert!(group.spec("delivery.config.propose").is_none());
    let caller = Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    };
    let reply = group
        .call(
            &caller,
            "delivery.quarantine.list",
            &json!({"project": "octo/hello"}),
        )
        .expect("call");
    assert_eq!(reply["state"], "missing");
    assert!(group.call(&caller, "delivery.nope", &json!({})).is_err());
}

#[test]
fn the_unset_proposer_says_so_for_a_file() {
    let repo = Repo::parse("octo/hello").unwrap();
    let file = FilePull {
        path: "a".into(),
        prefix: REMOVE_PREFIX,
        title: "t".into(),
        body: "b".into(),
        content: "[]".into(),
    };
    assert_eq!(
        crate::delivery_propose::NotSetUp.open_file(None, &repo, &file),
        Err(Failure::Github("not_set_up"))
    );
}
