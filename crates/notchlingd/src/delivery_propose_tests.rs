use super::*;
use crate::delivery_ops::DeliveryOps;
use notchling_engine::delivery::source::Source;
use notchling_engine::github::{FakeGitHub, FakeTransport};
use notchling_local_api::{ClientKind, Tier};
use std::sync::Mutex;

const REPO: &str = include_str!("../../engine/tests/fixtures/github/delivery_repo.json");
const CONFIG: &str = include_str!("../../engine/tests/fixtures/github/delivery_config.json");

struct Records {
    seen: Mutex<Vec<(Option<String>, String, String)>>,
    answer: Result<Opened, Failure>,
}

impl Proposer for Records {
    fn open(&self, project: Option<&str>, repo: &Repo, edit: &Edit) -> Result<Opened, Failure> {
        self.seen.lock().unwrap().push((
            project.map(str::to_string),
            repo.full(),
            edit.content.clone(),
        ));
        self.answer.clone()
    }
}

fn opened() -> Opened {
    Opened {
        number: 7,
        url: "https://github.com/octo/hello/pull/7".into(),
        branch: "agent/delivery-config-0123456789".into(),
        base: "main".into(),
        adopt: false,
    }
}

fn group(
    answer: Result<Opened, Failure>,
    config_status: Option<u16>,
) -> (Arc<DeliveryPropose>, Arc<Records>) {
    let gh = Arc::new(FakeGitHub::fake());
    gh.transport().ok("repos/octo/hello", REPO, None);
    let transport: &FakeTransport = gh.transport();
    match config_status {
        Some(status) => transport.status(
            "repos/octo/hello/contents/.notchling/delivery.json",
            status,
            &[],
        ),
        None => transport.ok(
            "repos/octo/hello/contents/.notchling/delivery.json",
            CONFIG,
            None,
        ),
    };
    let source: Arc<dyn Source> = gh;
    let dir = std::env::temp_dir().join(format!("nl-delivery-propose-{}", std::process::id()));
    let ops = Arc::new(DeliveryOps::build(
        source,
        dir,
        Arc::new(|| vec![("hello-app".to_string(), "octo/hello".to_string())]),
    ));
    let records = Arc::new(Records {
        seen: Mutex::new(Vec::new()),
        answer,
    });
    (DeliveryPropose::new(ops, records.clone()), records)
}

fn args() -> Value {
    json!({
        "project": "octo/hello",
        "changes": [{"key": "size.t0Lines", "value": "250"}],
    })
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

#[test]
fn a_proposal_hands_the_new_file_to_the_bot_and_returns_the_pull_request() {
    let (group, records) = group(Ok(opened()), None);
    let reply = group.propose(&args()).expect("propose");
    assert_eq!(reply["pull"]["number"], 7);
    assert_eq!(reply["pull"]["base"], "main");
    assert_eq!(reply["changes"][0]["key"], "size.t0Lines");
    assert_eq!(reply["adopt"], false);
    let seen = records.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0.as_deref(), Some("hello-app"));
    assert_eq!(seen[0].1, "octo/hello");
    assert!(seen[0].2.contains("250"));
}

#[test]
fn nothing_is_proposed_for_an_empty_or_bad_change() {
    let (group, records) = group(Ok(opened()), None);
    for bad in [
        json!({"project": "octo/hello"}),
        json!({"project": "octo/hello", "changes": [{"key": "nope", "value": "1"}]}),
        json!({"changes": [{"key": "size.t0Lines", "value": "250"}]}),
    ] {
        assert!(group.propose(&bad).is_err());
    }
    assert!(records.seen.lock().unwrap().is_empty());
}

#[test]
fn failures_carry_their_reason() {
    for (failure, reason_text, code) in [
        (Failure::Unchanged, "unchanged", ErrorCode::BadRequest),
        (
            Failure::Exists("b".into()),
            "already_proposed",
            ErrorCode::Failed,
        ),
        (
            Failure::Github("not_set_up"),
            "not_set_up",
            ErrorCode::Failed,
        ),
        (Failure::Github("vault_off"), "vault_off", ErrorCode::Failed),
    ] {
        let (group, _) = group(Err(failure), None);
        let error = group.propose(&args()).expect_err("failure");
        assert_eq!(reason(&error), reason_text);
        assert_eq!(error.code, code);
        assert!(!error.message.is_empty());
    }
}

#[test]
fn a_project_without_a_file_is_proposed_as_an_adoption() {
    let (group, records) = group(
        Ok(Opened {
            adopt: true,
            ..opened()
        }),
        Some(404),
    );
    let reply = group
        .propose(&json!({
            "project": "octo/hello",
            "changes": [{"key": "approvers", "value": ["octocat"]}],
        }))
        .expect("adopt");
    assert_eq!(reply["adopt"], true);
    assert_eq!(reply["base"]["state"], "missing");
    assert_eq!(records.seen.lock().unwrap().len(), 1);
}

#[test]
fn an_agent_may_call_it_and_the_call_is_recorded() {
    let (group, _) = group(Ok(opened()), None);
    let spec = group.spec("delivery.config.propose").expect("spec");
    assert_eq!(spec, OpSpec::AGENT_ACTS);
    assert!(group.spec("delivery.config.set").is_none());
    let caller = Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    };
    let reply = group
        .call(&caller, "delivery.config.propose", &args())
        .expect("call");
    assert_eq!(reply["pull"]["number"], 7);
    assert!(group.call(&caller, "delivery.nope", &json!({})).is_err());
}

#[test]
fn the_unset_proposer_says_so() {
    let repo = Repo::parse("octo/hello").unwrap();
    let edit = notchling_engine::delivery::edit::apply(
        Some(include_str!("../../../.notchling/delivery.json")),
        &[("size.t0Lines", "250")],
    )
    .unwrap();
    assert_eq!(
        NotSetUp.open(None, &repo, &edit),
        Err(Failure::Github("not_set_up"))
    );
}

#[test]
fn a_bad_key_or_token_is_told_apart_from_a_failed_write() {
    let fallback = {
        let (group, _) = group(Err(Failure::Github("github_write")), None);
        group.propose(&args()).expect_err("failure").message
    };
    let mut seen = std::collections::BTreeSet::new();
    for reason_text in ["github_auth", "key_invalid", "key_unavailable"] {
        let (group, _) = group(Err(Failure::Github(reason_text)), None);
        let error = group.propose(&args()).expect_err("failure");
        assert_eq!(reason(&error), reason_text);
        assert_ne!(error.message, fallback, "{reason_text}");
        assert!(seen.insert(error.message), "{reason_text}");
    }
}
