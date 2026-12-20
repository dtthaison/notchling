use super::*;
use crate::delivery_ops::DeliveryOps;
use notchling_engine::delivery::source::Source;
use notchling_engine::github::write::{WriteResponse, WriteTransport};
use notchling_engine::github::write_fake::{FAKE_JWT, FAKE_TOKEN};
use notchling_engine::github::{FakeGitHub, FakeTransport};
use notchling_local_api::{ClientKind, Tier};
use std::sync::Mutex;
use zeroize::Zeroizing;

const REPO: &str = include_str!("../../../engine/tests/fixtures/github/delivery_repo.json");
const CONFIG: &str = include_str!("../../../engine/tests/fixtures/github/delivery_config.json");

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
    let dir = Temp::new();
    let ops = Arc::new(DeliveryOps::build(
        source,
        dir.path().to_path_buf(),
        Arc::new(|| vec![("hello-app".to_string(), "octo/hello".to_string())]),
    ));
    let records = Arc::new(Records {
        seen: Mutex::new(Vec::new()),
        answer,
    });
    drop(dir);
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
        Some(include_str!("../../../../.notchling/delivery.json")),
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

struct Temp(std::path::PathBuf);

impl Temp {
    fn new() -> Temp {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("nl-delivery-propose-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Temp(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Keyed;

impl Keys for Keyed {
    fn check_upload(&self, _: &[&[u8]]) -> Result<(), KeyFailure> {
        Ok(())
    }

    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, KeyFailure> {
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

struct Github {
    calls: Mutex<Vec<(String, String)>>,
    flip_after: usize,
    flip: Box<dyn Fn() + Send + Sync>,
}

impl Github {
    fn repo_calls(&self) -> Vec<(String, String)> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, path)| path.starts_with("/repos/octo/hello"))
            .cloned()
            .collect()
    }
}

fn answer(status: u16, body: Value) -> Result<WriteResponse, Error> {
    Ok(WriteResponse {
        status,
        body: body.to_string().into_bytes(),
    })
}

impl WriteTransport for Github {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        _: Option<&Value>,
        bearer: &str,
    ) -> Result<WriteResponse, Error> {
        if path == "/repos/octo/hello/installation" {
            assert_eq!(bearer, FAKE_JWT);
            return answer(200, json!({"id": 42}));
        }
        if path == "/app/installations/42/access_tokens" {
            return answer(
                201,
                json!({"token": FAKE_TOKEN, "expires_at": "2099-01-01T00:00:00Z"}),
            );
        }
        assert_eq!(bearer, FAKE_TOKEN);
        let seen = {
            let mut calls = self.calls.lock().unwrap();
            calls.push((method.to_string(), path.to_string()));
            calls
                .iter()
                .filter(|(_, p)| p.starts_with("/repos/octo/hello"))
                .count()
        };
        if seen == self.flip_after {
            (self.flip)();
        }
        match (method, path) {
            ("GET", "/repos/octo/hello") => answer(200, json!({"default_branch": "main"})),
            ("GET", "/repos/octo/hello/git/ref/heads/main") => answer(
                200,
                json!({"object": {"sha": "0123456789abcdef0123456789abcdef01234567"}}),
            ),
            ("GET", p) if p.contains("/contents/") => answer(404, json!({})),
            ("POST", "/repos/octo/hello/git/refs") => answer(201, json!({})),
            ("PUT", p) if p.contains("/contents/") => answer(200, json!({})),
            ("POST", "/repos/octo/hello/pulls") => answer(201, json!({"number": 12})),
            _ => answer(418, json!({})),
        }
    }
}

struct Bot {
    proposer: BotProposer,
    github: Arc<Github>,
    bots: Arc<SwitchFlag>,
    vault: Arc<SwitchFlag>,
}

fn bot(flip_after: usize, which: &'static str) -> Bot {
    let bots = SwitchFlag::in_memory("bots", "Bots are off.", true);
    let vault = SwitchFlag::in_memory("vault", "The vault is off.", true);
    let target = if which == "bots" {
        bots.clone()
    } else {
        vault.clone()
    };
    let github = Arc::new(Github {
        calls: Mutex::new(Vec::new()),
        flip_after,
        flip: Box::new(move || {
            target.set(false);
        }),
    });
    let transport: Arc<dyn WriteTransport> = github.clone();
    Bot {
        proposer: BotProposer::new(
            AppClient::new(transport),
            Arc::new(Keyed),
            [bots.clone(), vault.clone()],
        ),
        github,
        bots,
        vault,
    }
}

fn new_edit() -> Edit {
    notchling_engine::delivery::edit::apply(
        Some(include_str!("../../../../.notchling/delivery.json")),
        &[("size.t0Lines", "250")],
    )
    .unwrap()
}

#[test]
fn the_bot_opens_a_pull_request_with_both_switches_on() {
    let b = bot(usize::MAX, "bots");
    let repo = Repo::parse("octo/hello").unwrap();
    let opened = b
        .proposer
        .open(Some("hello-app"), &repo, &new_edit())
        .expect("opened");
    assert_eq!(opened.number, 12);
    assert!(b.bots.is_on() && b.vault.is_on());
}

#[test]
fn a_switch_turned_off_mid_proposal_stops_the_next_github_call() {
    for (which, reason) in [("bots", "switch_off"), ("vault", "vault_off")] {
        let b = bot(3, which);
        let repo = Repo::parse("octo/hello").unwrap();
        let failure = b
            .proposer
            .open(Some("hello-app"), &repo, &new_edit())
            .expect_err(which);
        assert_eq!(failure, Failure::Github(reason), "{which}");
        let writes: Vec<_> = b
            .github
            .repo_calls()
            .into_iter()
            .filter(|(method, _)| method != "GET")
            .collect();
        assert!(writes.is_empty(), "{which}: {writes:?}");
    }
}

#[test]
fn with_a_switch_off_from_the_start_nothing_reaches_github() {
    let b = bot(usize::MAX, "bots");
    b.vault.set(false);
    let repo = Repo::parse("octo/hello").unwrap();
    assert_eq!(
        b.proposer.open(Some("hello-app"), &repo, &new_edit()),
        Err(Failure::Github("vault_off"))
    );
    assert!(b.github.repo_calls().is_empty());
}

fn tree(files: &[pull_tree::TreeFile]) -> TreePull<'_> {
    TreePull {
        branch: "agent/checks-rust-cargo-deny",
        parent: "0123456789abcdef0123456789abcdef01234567",
        title: "Checks",
        body: "Upgrade",
        files,
    }
}

fn blob(bytes: &[u8]) -> pull_tree::TreeFile {
    pull_tree::TreeFile {
        path: "config".into(),
        mode: "100644".into(),
        bytes: Some(bytes.to_vec()),
    }
}

#[test]
fn an_upgrade_requests_its_own_key_even_after_a_config_proposal() {
    #[derive(Default)]
    struct Record(Mutex<Vec<(String, String)>>);
    impl Keys for Record {
        fn check_upload(&self, _: &[&[u8]]) -> Result<(), KeyFailure> {
            Ok(())
        }

        fn jwt(
            &self,
            _: &str,
            item: &str,
            _: &str,
            action: &str,
        ) -> Result<Zeroizing<String>, KeyFailure> {
            self.0.lock().unwrap().push((item.into(), action.into()));
            Ok(Zeroizing::new(FAKE_JWT.into()))
        }
    }
    let mut b = bot(usize::MAX, "bots");
    let record = Arc::new(Record::default());
    b.proposer.keys = record.clone();
    let repo = Repo::parse("octo/hello").unwrap();
    b.proposer
        .open(Some("hello-app"), &repo, &new_edit())
        .unwrap();
    let _ = b
        .proposer
        .open_tree(Some("hello-app"), &repo, &tree(&[blob(b"safe")]));
    assert_eq!(
        *record.0.lock().unwrap(),
        vec![
            ("delivery-config".into(), "propose".into()),
            ("agent/checks-rust-cargo-deny".into(), "upgrade".into())
        ]
    );
}

#[test]
fn tree_upload_refuses_vault_bytes_before_a_key_request_or_any_github_write() {
    use notchling_engine::vault::{list::VaultIndex, KeychainError, VaultKeychain, VaultStore};
    struct Item(bool);
    impl VaultKeychain for Item {
        fn read(&self) -> Result<Option<Vec<u8>>, KeychainError> {
            if self.0 {
                return Err(KeychainError::Denied);
            }
            Ok(Some(
                serde_json::to_vec(&json!({"sample":{"secret":"fixture-marker"}})).unwrap(),
            ))
        }
        fn write(&self, _: &[u8]) -> Result<(), KeychainError> {
            panic!()
        }
    }
    for (denied, reason) in [(false, "secret_in_change"), (true, "vault_unavailable")] {
        let mut b = bot(usize::MAX, "bots");
        let dir = Temp::new();
        let vault = crate::vault_ops::VaultOps::new(
            b.vault.clone(),
            VaultStore::new(VaultIndex::in_data(dir.path()), Box::new(Item(denied))),
            Arc::new(crate::acting_ops_tests::FakeRoom::default()),
        );
        b.proposer.keys = Arc::new(crate::bots_publish::VaultKeys::new(
            Arc::new(vault),
            Arc::new(|_| None),
        ));
        let files = [blob(b"safe"), blob(b"\xfffixture-marker\0")];
        let failure = b
            .proposer
            .open_tree(
                Some("hello-app"),
                &Repo::parse("octo/hello").unwrap(),
                &tree(&files),
            )
            .unwrap_err();
        assert_eq!(failure.reason(), reason);
        assert!(b.github.repo_calls().is_empty());
    }
}

#[test]
fn tree_upload_refuses_the_installation_token_in_a_blob() {
    let b = bot(usize::MAX, "bots");
    let files = [blob(FAKE_TOKEN.as_bytes())];
    let failure = b
        .proposer
        .open_tree(
            Some("hello-app"),
            &Repo::parse("octo/hello").unwrap(),
            &tree(&files),
        )
        .unwrap_err();
    assert_eq!(failure.reason(), "secret_in_change");
    assert!(b.github.repo_calls().is_empty());
}
