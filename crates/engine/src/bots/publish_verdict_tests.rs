use super::*;
use crate::bots::publish_ledger::Query;
use crate::bots::verify_post::{draft, Posting};
use crate::github::fake::FakeGitHub;
use crate::github::write::{WriteResponse, WriteTransport};
use crate::github::write_fake::{FakeWrite, FAKE_JWT};
use std::time::Duration;
use zeroize::Zeroizing;

const LOGIN: &str = "notchling-agents[bot]";
const NOW: i64 = 1_800_000_000_000;

struct Rig {
    store: BotStore,
    write: Arc<FakeWrite>,
    app: AppClient,
    reads: FakeGitHub,
    repo: Repo,
    settings: VerifySettings,
}

fn row(number: u64, outcome: &str) -> VerdictRow {
    VerdictRow {
        project: "p".into(),
        repo: "octo/hello".into(),
        number,
        class: "bug".into(),
        outcome: outcome.into(),
        detail: "It matches the goals.".into(),
        duplicate_of: Some(3),
        missing: vec!["steps".into()],
        test: None,
        issue_hash: "c".repeat(64),
        trust: None,
        confidence: None,
        posting: Posting {
            base: Some("b".repeat(40)),
            ..Default::default()
        },
        ran_on: None,
        created_ms: NOW,
    }
}

impl Rig {
    fn new() -> Rig {
        Rig::with(Arc::new(FakeWrite::new("octo/hello")), None)
    }

    fn with(write: Arc<FakeWrite>, transport: Option<Arc<dyn WriteTransport>>) -> Rig {
        let transport = transport.unwrap_or_else(|| write.clone());
        Rig {
            store: BotStore::in_memory_for_tests(),
            write,
            app: AppClient::new(transport),
            reads: FakeGitHub::fake(),
            repo: Repo::parse("octo/hello").unwrap(),
            settings: VerifySettings::default(),
        }
    }

    fn token(&self) -> Arc<Token> {
        self.app
            .token::<Failure>(
                &self.repo,
                Duration::ZERO,
                || Ok(Zeroizing::new(FAKE_JWT.to_string())),
                || Ok(()),
            )
            .unwrap()
    }

    fn publisher<'a>(
        &'a self,
        verdict: &'a VerdictRow,
        token: &'a Arc<Token>,
    ) -> VerdictPublisher<'a> {
        VerdictPublisher {
            store: &self.store,
            app: &self.app,
            token,
            reads: &self.reads,
            organization: "o",
            login: LOGIN,
            repo: &self.repo,
            verdict,
            settings: &self.settings,
            now: NOW,
            gate: &|| Ok(()),
        }
    }

    fn no_comments(&self, number: u64) {
        self.reads.transport().ok(
            &format!("repos/octo/hello/issues/{number}/comments"),
            "[]",
            None,
        );
    }

    fn leave_intent(&self, verdict: &VerdictRow, action: &str, target: &str, quota: &'static str) {
        let item = format!("octo/hello#{}", verdict.number);
        let key = format!(
            "verify:{item}:{}:{}:{action}",
            verdict.issue_hash, verdict.outcome
        );
        let intent = Intent {
            key: &key,
            scope: Scope {
                organization: "o",
                project: "p",
                item: &item,
                state: "verify",
                attempt: 0,
                step: action,
                index: None,
                run: None,
            },
            action,
            target,
            sha: verdict.posting.base.as_deref(),
            now: NOW,
        };
        let left = self.store.verdict_intent(intent, quota, 20, false).unwrap();
        assert_eq!(left.state, "intent");
    }

    fn states(&self) -> Vec<String> {
        self.store
            .publishes(Query {
                organization: None,
                item: None,
                project: Some("p"),
                limit: 50,
                before: None,
            })
            .unwrap()
            .into_iter()
            .map(|r| r.state)
            .collect()
    }
}

fn change<'a>(name: &'a str, duplicate_id: Option<&'a str>) -> Move<'a> {
    Move {
        issue_id: "I_1",
        status_id: "S_1",
        duplicate_id,
        name,
    }
}

#[test]
fn a_comment_left_at_intent_with_no_marker_on_the_issue_is_posted_on_the_next_try() {
    let r = Rig::new();
    let verdict = row(7, "needs_details");
    let text = draft(&verdict, LOGIN, None).unwrap();
    r.leave_intent(
        &verdict,
        "comment_verdict",
        &format!("https://github.com/octo/hello/issues/7"),
        "comments",
    );
    r.no_comments(7);
    let token = r.token();
    let done = r
        .publisher(&verdict, &token)
        .comment_verdict(&text)
        .unwrap();
    assert_eq!(done.state, "done");
    assert_eq!(r.write.comments().len(), 1);
    assert_eq!(r.states(), ["done"]);
}

#[test]
fn a_status_move_left_at_intent_is_sent_again() {
    let r = Rig::new();
    let verdict = row(8, "fits");
    r.leave_intent(&verdict, "set_status", "Todo", "status");
    let token = r.token();
    let done = r
        .publisher(&verdict, &token)
        .set_status(change("Todo", None))
        .unwrap();
    assert_eq!(done.state, "done");
    assert_eq!(r.write.statuses().len(), 1);
}

#[test]
fn the_same_verdict_cannot_move_to_another_status_under_the_same_key() {
    let r = Rig::new();
    let verdict = row(9, "fits");
    let token = r.token();
    let p = r.publisher(&verdict, &token);
    p.set_status(change("Todo", None)).unwrap();
    assert_eq!(
        p.set_status(change("Not planned", None)),
        Err(Failure::Refused("changed_target"))
    );
    assert_eq!(r.write.statuses().len(), 1);
}

#[test]
fn a_duplicate_move_needs_another_issue_and_carries_its_id() {
    let r = Rig::new();
    let verdict = row(10, "duplicate");
    let token = r.token();
    let p = r.publisher(&verdict, &token);
    let invalid = Err(Failure::Refused("invalid_status"));
    assert_eq!(p.set_status(change("Duplicate", None)), invalid);
    assert_eq!(p.set_status(change("Duplicate", Some("I_1"))), invalid);
    assert_eq!(p.set_status(change("Todo", Some("I_2"))), invalid);
    assert_eq!(p.set_status(change("Backlog", None)), invalid);
    assert!(r.write.statuses().is_empty());
    p.set_status(change("Duplicate", Some("I_2"))).unwrap();
    let sent = r.write.statuses();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["duplicateIssueId"], "I_2");
}

struct Forbidden {
    inner: Arc<FakeWrite>,
}

impl WriteTransport for Forbidden {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&serde_json::Value>,
        bearer: &str,
    ) -> Result<WriteResponse, Error> {
        if path == "/graphql" {
            let answer = json!({"data": {"setIssueStatus": null}, "errors": [{"type": "FORBIDDEN", "message": "no"}]});
            return Ok(WriteResponse {
                status: 200,
                body: answer.to_string().into_bytes(),
            });
        }
        self.inner.send(method, path, body, bearer)
    }
}

#[test]
fn a_forbidden_graphql_answer_is_a_missing_permission_and_can_be_sent_again() {
    let write = Arc::new(FakeWrite::new("octo/hello"));
    let transport: Arc<dyn WriteTransport> = Arc::new(Forbidden {
        inner: write.clone(),
    });
    let r = Rig::with(write, Some(transport));
    let verdict = row(11, "fits");
    let token = r.token();
    let p = r.publisher(&verdict, &token);
    assert_eq!(p.set_status(change("Todo", None)), Err(MISSING));
    assert_eq!(r.states(), ["failed"]);
}

#[test]
fn a_403_on_a_comment_is_a_missing_permission() {
    let r = Rig::new();
    let verdict = row(12, "needs_details");
    let text = draft(&verdict, LOGIN, None).unwrap();
    r.no_comments(12);
    r.write.fail_next("POST", "/issues/12/comments", 403);
    let token = r.token();
    let p = r.publisher(&verdict, &token);
    assert_eq!(p.comment_verdict(&text), Err(MISSING));
    p.comment_verdict(&text).unwrap();
    assert_eq!(r.write.comments().len(), 1);
}
