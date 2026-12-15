use super::*;
use crate::bots_publish::Keys;
use crate::bots_verify::post::Ports;
use crate::bots_verify::tests::{rig, Rig, NOW_MS, PROJECT, REPO};
use crate::bots_verify::AppView;
use crate::inbox_ops::Responder;
use notchling_engine::github::issues::{ISSUE_STATUS, PLANNING_STATUSES, PULL_CLOSING};
use notchling_engine::github::write::AppClient;
use notchling_engine::github::write_fake::{FakeWrite, FAKE_JWT};
use notchling_engine::github::{Api, GraphQl, Request, Response, Transport};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use zeroize::Zeroizing;

const MINUTE_MS: i64 = 60_000;

type Shown = Arc<Mutex<AppView>>;

#[derive(Default)]
struct Key {
    fail: Mutex<Option<Failure>>,
    asked: AtomicUsize,
}

struct Keyed(Shown, Arc<Key>);

impl Keys for Keyed {
    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        self.1.asked.fetch_add(1, Ordering::SeqCst);
        if lock(&self.0).id.is_none() {
            return Err(Failure::Refused("no_app_id"));
        }
        if let Some(failure) = *lock(&self.1.fail) {
            return Err(failure);
        }
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

struct FakePull {
    number: u64,
    body: String,
    updated: String,
    draft: bool,
    login: String,
    association: String,
}

#[derive(Default)]
struct Board {
    issues: Mutex<BTreeMap<u64, (bool, Option<String>)>>,
    closing: Mutex<BTreeMap<u64, Vec<u64>>>,
    branches: Mutex<Vec<String>>,
    pulls: Mutex<Vec<FakePull>>,
    broken: Mutex<BTreeSet<u64>>,
    closing_fails: AtomicBool,
    limited: Mutex<Option<u64>>,
    list_status: Mutex<Option<u16>>,
    limited_reply: Mutex<Option<bool>>,
    progress: Mutex<Option<String>>,
    reads: AtomicUsize,
    get_down: AtomicBool,
    graphql_down: AtomicBool,
}

impl Board {
    fn progress_name(&self) -> String {
        lock(&self.progress)
            .clone()
            .unwrap_or_else(|| "In progress".to_string())
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn category(name: &str) -> &'static str {
    match name {
        "Backlog" => "backlog",
        "Todo" => "planned",
        "Duplicate" => "duplicate",
        "Not planned" => "not_planned",
        _ => "in_progress",
    }
}

struct Shared(Arc<Board>);

impl Transport for Shared {
    fn graphql(&self, request: &GraphQl) -> Result<Response, notchling_engine::github::Error> {
        let this = &self.0;
        this.reads.fetch_add(1, Ordering::SeqCst);
        if this.graphql_down.load(Ordering::SeqCst) {
            return Err(notchling_engine::github::Error::Unavailable(
                "gh signed out",
            ));
        }
        if let Some(until) = *lock(&this.limited) {
            return Err(notchling_engine::github::Error::RateLimited(
                notchling_engine::github::Backoff { not_before: until },
            ));
        }
        if lock(&this.limited_reply).is_some() {
            return Ok(Response::new(
                200,
                &[],
                r#"{"data": null, "errors": [{"type": "RATE_LIMITED", "message": "limit"}]}"#,
            ));
        }
        let body = if request.query == PULL_CLOSING {
            if this.closing_fails.load(Ordering::SeqCst) {
                return Ok(Response::new(422, &[], "{}"));
            }
            let nodes: Vec<Value> = lock(&this.closing)
                .get(&request.number)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|n| json!({"number": n, "repository": {"nameWithOwner": REPO}}))
                .collect();
            json!({"data": {"repository": {"pullRequest":
                {"closingIssuesReferences": {"nodes": nodes}}}}})
        } else {
            assert!(request.query == PLANNING_STATUSES || request.query == ISSUE_STATUS);
            if lock(&this.broken).contains(&request.number) {
                return Ok(Response::new(422, &[], "{}"));
            }
            let progress = this.progress_name();
            let issue = match lock(&this.issues).get(&request.number) {
                Some((open, name)) => json!({
                    "id": format!("I_{}", request.number),
                    "state": if *open { "OPEN" } else { "CLOSED" },
                    "status": name.as_ref().map(|n| json!({"name": n, "category": {"key": category(n)}})),
                }),
                None => Value::Null,
            };
            let nodes: Vec<Value> = [
                ("S_backlog", "Backlog"),
                ("S_todo", "Todo"),
                ("S_prog", progress.as_str()),
                ("S_review", "In review"),
                ("S_dup", "Duplicate"),
                ("S_np", "Not planned"),
            ]
            .iter()
            .map(|(id, name)| json!({"id": id, "name": name, "category": {"key": category(name)}}))
            .collect();
            json!({"data": {"repository": {"issue": issue, "planningStatuses": {"nodes": nodes}}}})
        };
        Ok(Response::new(200, &[], &body.to_string()))
    }

    fn get(&self, request: &Request) -> Result<Response, notchling_engine::github::Error> {
        let this = &self.0;
        this.reads.fetch_add(1, Ordering::SeqCst);
        if this.get_down.load(Ordering::SeqCst) {
            return Err(notchling_engine::github::Error::Unavailable(
                "gh signed out",
            ));
        }
        if let Some(status) = *lock(&this.list_status) {
            return Ok(Response::new(status, &[], "{}"));
        }
        let key = request.key();
        let body = if key.contains("matching-refs") {
            let refs: Vec<Value> = lock(&this.branches)
                .iter()
                .map(|b| json!({"ref": format!("refs/heads/{b}")}))
                .collect();
            json!(refs)
        } else {
            let pulls: Vec<Value> = lock(&this.pulls)
                .iter()
                .map(|p| {
                    json!({"number": p.number, "title": "t", "body": p.body, "draft": p.draft,
                        "updated_at": p.updated,
                        "user": {"login": p.login},
                        "author_association": p.association,
                        "head": {"sha": "a".repeat(40), "ref": format!("agent/{}-x", p.number)},
                        "base": {"sha": "b".repeat(40), "ref": "main"}})
                })
                .collect();
            json!(pulls)
        };
        Ok(Response::new(200, &[], &body.to_string()))
    }
}

type Raised = Arc<Mutex<Vec<Item>>>;

struct Work {
    r: Rig,
    app: Shown,
    board: Arc<Board>,
    write: Arc<FakeWrite>,
    raised: Raised,
    key: Arc<Key>,
    poster: Arc<Poster>,
    work: Arc<WorkStatus>,
}

fn work(tag: &str) -> Work {
    let w = work_unseeded(tag);
    assert_eq!(
        w.work.tick(NOW_MS - 10 * MINUTE_MS),
        Tick {
            asked: 1,
            moved: vec![]
        }
    );
    w
}

fn work_unseeded(tag: &str) -> Work {
    let r = rig(tag);
    let app: Shown = Arc::new(Mutex::new(AppView {
        id: Some("123".into()),
        grants: "issues:write".into(),
    }));
    let shown = app.clone();
    let key = Arc::new(Key::default());
    r.verifier
        .set_app_state(Arc::new(move |_| lock(&shown).clone()));
    let board = Arc::new(Board::default());
    let write = Arc::new(FakeWrite::new(REPO));
    let raised: Raised = Arc::new(Mutex::new(Vec::new()));
    let sink = raised.clone();
    let poster = Poster::new(
        r.ops.store.clone(),
        Ports {
            app: AppClient::new(write.clone()),
            keys: Arc::new(Keyed(app.clone(), key.clone())),
            reads: Arc::new(Api::new(Shared(board.clone()))),
            gate: Arc::new(|| Ok(())),
            login: Arc::new(|_| Some("notchling-agents[bot]".to_string())),
            raise: Arc::new(move |item, _: Option<Arc<dyn Responder>>| lock(&sink).push(item)),
            withdraw: Arc::new(|_| {}),
            now: Arc::new(|| NOW_MS),
        },
    );
    let work = WorkStatus::new(r.ops.store.clone(), poster.clone(), r.verifier.clone());
    r.ops.store.put_work_status(PROJECT, true).unwrap();
    Work {
        r,
        app,
        board,
        write,
        raised,
        key,
        poster,
        work,
    }
}

impl Work {
    fn issue(&self, number: u64, open: bool, status: Option<&str>) {
        lock(&self.board.issues).insert(number, (open, status.map(String::from)));
    }

    fn branch(&self, name: &str) {
        lock(&self.board.branches).push(name.to_string());
    }

    fn pull(&self, number: u64, body: &str, updated: &str) {
        self.pull_by(number, body, updated, "amy", "MEMBER", false);
    }

    fn pull_by(
        &self,
        number: u64,
        body: &str,
        updated: &str,
        login: &str,
        association: &str,
        draft: bool,
    ) {
        let mut pulls = lock(&self.board.pulls);
        pulls.retain(|p| p.number != number);
        pulls.push(FakePull {
            number,
            body: body.to_string(),
            updated: updated.to_string(),
            draft,
            login: login.to_string(),
            association: association.to_string(),
        });
    }

    fn closes(&self, pull: u64, numbers: &[u64]) {
        lock(&self.board.closing).insert(pull, numbers.to_vec());
    }

    fn writes(&self) -> usize {
        self.write
            .calls()
            .iter()
            .filter(|(m, p)| m == "POST" && p == "/graphql")
            .count()
    }

    fn reads(&self) -> usize {
        self.board.reads.load(Ordering::SeqCst)
    }

    fn tick_at(&self, offset_minutes: i64) -> Tick {
        self.work.tick(NOW_MS + offset_minutes * MINUTE_MS)
    }

    fn moves(&self) -> Vec<(String, String)> {
        self.write
            .statuses()
            .iter()
            .map(|s| {
                (
                    s["issueId"].as_str().unwrap_or_default().to_string(),
                    s["statusId"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect()
    }

    fn notices(&self, prefix: &str) -> usize {
        lock(&self.raised)
            .iter()
            .filter(|i| i.id.starts_with(prefix))
            .count()
    }

    fn notice_ids(&self, prefix: &str) -> BTreeSet<String> {
        lock(&self.raised)
            .iter()
            .filter(|i| i.id.starts_with(prefix))
            .map(|i| i.id.clone())
            .collect()
    }

    fn watch(&self) -> WorkWatch {
        self.r
            .ops
            .store
            .work_watch(REPO)
            .unwrap()
            .as_deref()
            .map(WorkWatch::from_json)
            .unwrap_or_default()
    }

    fn held(&self) -> Option<&'static str> {
        self.watch().hold.map(|h| h.kind.name())
    }

    fn fail_key(&self, failure: Option<Failure>) {
        *lock(&self.key.fail) = failure;
    }

    fn key_asked(&self) -> usize {
        self.key.asked.load(Ordering::SeqCst)
    }
}

#[test]
fn a_branch_for_a_todo_issue_moves_it_to_in_progress() {
    let w = work("ws-branch");
    w.issue(142, true, Some("Todo"));
    w.branch("agent/142-x");
    let tick = w.tick_at(0);
    assert_eq!(tick.moved, [(REPO.to_string(), 142, "In progress")]);
    assert_eq!(w.moves(), [("I_142".to_string(), "S_prog".to_string())]);
    assert_eq!(w.notices(DIGEST_PREFIX), 1);
    assert_eq!(w.work.tick(NOW_MS + 10 * MINUTE_MS).moved, []);
    assert_eq!(w.moves().len(), 1);
}

#[test]
fn a_branch_for_a_closed_issue_does_nothing() {
    let w = work("ws-closed");
    w.issue(142, false, Some("Todo"));
    w.branch("agent/142-x");
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
    assert!(w.write.acts().is_empty());
}

#[test]
fn a_pull_request_that_closes_the_issue_moves_it_to_in_review() {
    let w = work("ws-pull");
    w.issue(142, true, Some("In progress"));
    w.pull(
        900,
        "Does the thing.\n\nCloses #142",
        "2026-12-01T10:00:00Z",
    );
    w.closes(900, &[142]);
    let tick = w.tick_at(0);
    assert_eq!(tick.moved, [(REPO.to_string(), 142, "In review")]);
    assert_eq!(w.moves(), [("I_142".to_string(), "S_review".to_string())]);

    let by_link = work("ws-pull-link");
    by_link.issue(7, true, Some("Todo"));
    lock(&by_link.board.closing).insert(901, vec![7]);
    by_link.pull(901, "Plain text", "2026-12-01T10:00:00Z");
    assert_eq!(
        by_link.tick_at(0).moved,
        [(REPO.to_string(), 7, "In review")]
    );
}

#[test]
fn a_later_branch_event_does_not_move_an_issue_back() {
    let w = work("ws-back");
    w.issue(142, true, Some("In progress"));
    w.pull(900, "Closes #142", "2026-12-01T10:00:00Z");
    w.closes(900, &[142]);
    assert_eq!(w.tick_at(0).moved.len(), 1);
    w.issue(142, true, Some("In review"));
    w.branch("agent/142-again");
    assert_eq!(w.tick_at(10).moved, []);
    assert_eq!(w.moves().len(), 1);
}

#[test]
fn a_duplicate_or_not_planned_issue_is_never_touched() {
    let w = work("ws-dup");
    w.issue(1, true, Some("Duplicate"));
    w.issue(2, true, Some("Not planned"));
    w.branch("agent/1-x");
    w.branch("agent/2-y");
    w.pull(900, "Fixes #1\nResolves #2", "2026-12-01T10:00:00Z");
    w.closes(900, &[1, 2]);
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
}

#[test]
fn at_most_forty_moves_a_day_and_one_notice_when_the_cap_is_hit() {
    let w = work("ws-cap");
    for n in 1..=45u64 {
        w.issue(n, true, Some("Todo"));
        w.branch(&format!("agent/{n}-x"));
    }
    let mut moved = 0;
    for step in 0..6 {
        moved += w.work.tick(NOW_MS + step * 2 * MINUTE_MS).moved.len();
    }
    assert_eq!(moved, 40);
    assert_eq!(w.moves().len(), 40);
    assert_eq!(w.r.ops.store.work_moves_today(PROJECT, NOW_MS).unwrap(), 40);
    assert!(w.notices(NOTICE_PREFIX) >= 1);
    assert_eq!(w.notice_ids(NOTICE_PREFIX).len(), 1);
}

#[test]
fn nothing_is_read_or_moved_while_the_switch_is_off() {
    let w = work("ws-off");
    w.r.ops.store.put_work_status(PROJECT, false).unwrap();
    w.issue(142, true, Some("Todo"));
    w.branch("agent/142-x");
    let tick = w.tick_at(0);
    assert_eq!(tick.asked, 0);
    assert!(w.moves().is_empty());
}

fn closed(w: &Work, numbers: std::ops::RangeInclusive<u64>) {
    for n in numbers {
        w.issue(n, true, Some("Todo"));
    }
}

#[test]
fn the_closing_references_alone_say_what_a_pull_request_closes() {
    let w = work("ws-graphql-only");
    w.issue(5, true, Some("Todo"));
    w.pull(900, "Closes #5", "2026-12-01T10:00:00Z");
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
}

#[test]
fn the_body_is_read_only_when_the_references_cannot_be_read_and_then_without_quoted_text() {
    let w = work("ws-body-fallback");
    w.board.closing_fails.store(true, Ordering::SeqCst);
    closed(&w, 1..=9);
    w.pull(
        900,
        "<!-- One change per pull request. Link the issue: Fixes #1 -->\n\n```\nFixes #2\n```\n\n> Fixes #3\n\n    Fixes #4\n",
        "2026-12-01T10:00:00Z",
    );
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
    w.pull(900, "Intro\n\nCloses #7", "2026-12-02T10:00:00Z");
    assert_eq!(w.tick_at(5).moved, [(REPO.to_string(), 7, "In review")]);
}

#[test]
fn the_pull_request_template_moves_nothing_even_when_the_references_cannot_be_read() {
    let w = work("ws-template");
    w.board.closing_fails.store(true, Ordering::SeqCst);
    closed(&w, 1..=200);
    let template = "## What this changes\n\n<!-- One change per pull request. Link the issue: Fixes #123 -->\n\n## How I checked it\n\n<!-- For a bug fix, name the test that fails on main and passes here. -->\n\n- [ ] A new feature has its command and agent-tier op with `--json` (docs/goals.md, goal 6)\n- [ ] Changelog: a fragment in `changes/` ([changes/README.md](../changes/README.md))\n";
    w.pull(900, template, "2026-12-01T10:00:00Z");
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
}

#[test]
fn a_strangers_pull_request_with_forty_fixes_moves_nothing_and_charges_nothing() {
    let w = work("ws-stranger");
    closed(&w, 1..=40);
    let body: String = (1..=40).map(|n| format!("Fixes #{n}\n")).collect();
    w.pull_by(900, &body, "2026-12-01T10:00:00Z", "mallory", "NONE", false);
    w.closes(900, &(1..=40).collect::<Vec<u64>>());
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
    assert!(w.write.acts().is_empty());
    assert_eq!(w.r.ops.store.work_moves_today(PROJECT, NOW_MS).unwrap(), 0);
}

#[test]
fn a_collaborators_pull_request_moves_at_most_twenty_issues() {
    let w = work("ws-twenty");
    closed(&w, 1..=40);
    w.pull_by(
        900,
        "x",
        "2026-12-01T10:00:00Z",
        "amy",
        "COLLABORATOR",
        false,
    );
    w.closes(900, &(1..=40).collect::<Vec<u64>>());
    assert_eq!(w.tick_at(0).moved.len(), 20);
    assert_eq!(w.moves().len(), 20);
}

#[test]
fn the_apps_own_pull_request_counts_as_a_collaborators() {
    let w = work("ws-app-login");
    w.r.verifier
        .set_app_login(Arc::new(|_| Some("notchling-agents[bot]".to_string())));
    w.issue(5, true, Some("Todo"));
    w.pull_by(
        900,
        "x",
        "2026-12-01T10:00:00Z",
        "notchling-agents[bot]",
        "NONE",
        false,
    );
    w.closes(900, &[5]);
    assert_eq!(w.tick_at(0).moved.len(), 1);
}

#[test]
fn a_draft_pull_request_moves_nothing_until_it_is_ready() {
    let w = work("ws-draft");
    w.issue(5, true, Some("Todo"));
    w.pull_by(900, "x", "2026-12-01T10:00:00Z", "amy", "MEMBER", true);
    w.closes(900, &[5]);
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
    w.pull_by(900, "x", "2026-12-02T10:00:00Z", "amy", "MEMBER", false);
    assert_eq!(w.tick_at(5).moved, [(REPO.to_string(), 5, "In review")]);
}

#[test]
fn a_branch_that_exists_when_the_switch_goes_on_moves_nothing() {
    let w = work_unseeded("ws-seed");
    w.issue(88, true, Some("Todo"));
    w.issue(89, true, Some("Todo"));
    w.branch("agent/88-old");
    w.issue(7, true, Some("Todo"));
    w.pull(900, "x", "2026-12-01T10:00:00Z");
    w.closes(900, &[7]);
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
    w.branch("agent/89-new");
    assert_eq!(w.tick_at(5).moved, [(REPO.to_string(), 89, "In progress")]);
    w.pull(900, "x", "2026-12-02T10:00:00Z");
    assert_eq!(w.tick_at(10).moved, [(REPO.to_string(), 7, "In review")]);
}

#[test]
fn a_watch_that_cannot_be_read_is_seeded_again_and_moves_nothing() {
    let w = work("ws-seed-unreadable");
    w.issue(88, true, Some("Todo"));
    w.branch("agent/88-old");
    w.r.ops.store.put_work_watch(REPO, "{not json").unwrap();
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
    w.issue(90, true, Some("Todo"));
    w.branch("agent/90-new");
    assert_eq!(w.tick_at(5).moved, [(REPO.to_string(), 90, "In progress")]);
}

#[test]
fn turning_the_switch_on_again_seeds_again() {
    let w = work("ws-seed-again");
    w.r.ops.store.put_work_status(PROJECT, false).unwrap();
    w.issue(88, true, Some("Todo"));
    w.branch("agent/88-old");
    w.r.ops.store.put_work_status(PROJECT, true).unwrap();
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
}

#[test]
fn one_issue_that_cannot_be_read_does_not_stop_the_next_branch() {
    let w = work("ws-validation");
    w.issue(2, true, Some("Todo"));
    lock(&w.board.broken).insert(1);
    w.issue(1, true, Some("Todo"));
    w.branch("agent/1-x");
    w.branch("agent/2-y");
    assert_eq!(w.tick_at(0).moved, [(REPO.to_string(), 2, "In progress")]);
    let reads = w.reads();
    assert_eq!(w.tick_at(1).moved, []);
    assert_eq!(w.reads(), reads);
    assert_eq!(w.tick_at(5).moved, []);
    assert_eq!(w.watch().fails["In progress#1"].count, 2);
    lock(&w.board.broken).clear();
    assert_eq!(w.tick_at(10).moved, []);
    assert_eq!(w.tick_at(14).moved, []);
    assert_eq!(w.tick_at(15).moved, [(REPO.to_string(), 1, "In progress")]);
}

#[test]
fn a_failing_write_is_sent_once_per_backoff_window_and_gives_its_charge_back() {
    let w = work("ws-backoff");
    for _ in 0..10 {
        w.write.fail_next("POST", "/graphql", 422);
    }
    w.issue(5, true, Some("Todo"));
    w.branch("agent/5-x");
    assert_eq!(w.tick_at(0).moved, []);
    assert_eq!(w.writes(), 1);
    assert_eq!(w.r.ops.store.work_moves_today(PROJECT, NOW_MS).unwrap(), 0);
    assert_eq!(w.tick_at(5).moved, []);
    assert_eq!(w.writes(), 2);
    assert_eq!(w.tick_at(10).moved, []);
    assert_eq!(w.writes(), 2);
    assert_eq!(w.tick_at(14).moved, []);
    assert_eq!(w.writes(), 2);
    assert_eq!(w.tick_at(15).moved, []);
    assert_eq!(w.writes(), 3);
}

#[test]
fn an_item_that_fails_five_times_is_given_up_with_one_notice() {
    let w = work("ws-giveup");
    for _ in 0..10 {
        w.write.fail_next("POST", "/graphql", 422);
    }
    w.issue(5, true, Some("Todo"));
    w.branch("agent/5-x");
    for minute in [0, 5, 15, 35, 75, 120, 400, 1000] {
        w.tick_at(minute);
    }
    assert_eq!(w.writes(), 5);
    assert_eq!(
        w.notices(&format!(
            "{NOTICE_PREFIX}{}:failed",
            REPO.to_ascii_lowercase()
        )),
        1
    );
    let rows =
        w.r.ops
            .store
            .publishes(notchling_engine::bots::publish_ledger::Query {
                organization: None,
                item: None,
                project: Some(PROJECT),
                limit: 10,
                before: None,
            })
            .unwrap();
    assert_eq!(rows.iter().filter(|r| r.state == "failed").count(), 1);
    assert_eq!(w.r.ops.store.work_moves_today(PROJECT, NOW_MS).unwrap(), 0);
}

#[test]
fn a_rate_limited_repo_is_left_alone_until_the_backoff_ends() {
    let w = work("ws-rate");
    w.issue(5, true, Some("Todo"));
    w.branch("agent/5-x");
    *lock(&w.board.limited) = Some((NOW_MS / 1000 + 30 * 60) as u64);
    assert_eq!(w.tick_at(0).moved, []);
    let reads = w.reads();
    for minute in [5, 10, 20, 29] {
        assert_eq!(w.tick_at(minute).moved, []);
    }
    assert_eq!(w.reads(), reads);
    *lock(&w.board.limited) = None;
    assert_eq!(w.tick_at(31).moved, [(REPO.to_string(), 5, "In progress")]);
}

#[test]
fn with_no_app_id_one_notice_is_raised_and_nothing_is_read_until_the_app_appears() {
    let w = work("ws-no-app");
    w.issue(5, true, Some("Todo"));
    w.branch("agent/5-x");
    lock(&w.app).id = None;
    assert_eq!(w.tick_at(0).moved, []);
    assert_eq!(w.notices(NOTICE_PREFIX), 1);
    let reads = w.reads();
    for minute in [5, 10, 60, 359] {
        assert_eq!(w.tick_at(minute).moved, []);
    }
    assert_eq!(w.reads(), reads);
    assert_eq!(w.notices(NOTICE_PREFIX), 1);
    assert_eq!(w.held(), Some("no_app"));
    lock(&w.app).id = Some("123".into());
    assert_eq!(w.tick_at(360).moved, [(REPO.to_string(), 5, "In progress")]);
    assert_eq!(w.held(), None);
}

#[test]
fn turning_the_switch_on_again_ends_the_hold() {
    let w = work("ws-no-app-on");
    w.issue(5, true, Some("Todo"));
    w.branch("agent/5-x");
    lock(&w.app).id = None;
    assert_eq!(w.tick_at(0).moved, []);
    let reads = w.reads();
    w.r.ops.store.put_work_status(PROJECT, false).unwrap();
    w.r.ops.store.put_work_status(PROJECT, true).unwrap();
    w.tick_at(10);
    assert!(w.reads() > reads);
}

#[test]
fn after_a_missing_permission_the_write_is_not_sent_again_until_the_grants_change() {
    let w = work("ws-missing");
    w.write.fail_next("POST", "/graphql", 403);
    w.issue(5, true, Some("Todo"));
    w.branch("agent/5-x");
    assert_eq!(w.tick_at(0).moved, []);
    assert_eq!(w.writes(), 1);
    assert_eq!(
        w.notices(&format!(
            "{NOTICE_PREFIX}{}:permission",
            REPO.to_ascii_lowercase()
        )),
        1
    );
    for minute in [5, 10, 60, 359] {
        assert_eq!(w.tick_at(minute).moved, []);
    }
    assert_eq!(w.writes(), 1);
    assert_eq!(w.notices(NOTICE_PREFIX), 1);
    assert_eq!(w.held(), Some("permission"));
    lock(&w.app).grants = "issues:write projects:write".into();
    assert_eq!(w.tick_at(360).moved, [(REPO.to_string(), 5, "In progress")]);
    assert_eq!(w.writes(), 2);
    assert_eq!(w.held(), None);
}

#[test]
fn a_row_left_as_intent_after_a_restart_is_finished_when_the_issue_is_already_there() {
    let w = work("ws-intent");
    let repo = notchling_engine::github::Repo::parse(REPO).unwrap();
    let key = notchling_engine::bots::work_status::ledger_key(&repo, 142, "In progress");
    let item = format!("{}#142", REPO.to_ascii_lowercase());
    let row =
        w.r.ops
            .store
            .work_intent(notchling_engine::bots::publish_ledger::Intent {
                key: &key,
                scope: notchling_engine::bots::publish_ledger::Scope {
                    organization: "o",
                    project: PROJECT,
                    item: &item,
                    state: "work_status",
                    attempt: 0,
                    step: "set_status",
                    index: None,
                    run: None,
                },
                action: "set_status",
                target: "In progress",
                sha: None,
                now: NOW_MS - 1,
            })
            .unwrap()
            .row;
    assert_eq!(row.state, "intent");
    w.issue(142, true, Some("In progress"));
    w.branch("agent/142-x");
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
    let done = w.r.ops.store.work_moves(PROJECT, 0, 10).unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].state, "done");
}

#[test]
fn turning_work_status_on_without_a_github_app_id_is_refused() {
    use crate::consent_testkit::agent_caller;
    use crate::op_group::OpGroup;
    let r = rig("ws-set-no-app");
    let g = crate::bots_verify_ops::VerifyOps::new(r.verifier.clone(), r.ops.ops.clone());
    let args = json!({"project": PROJECT, "on": true});
    let refused = g
        .call(
            &agent_caller(),
            notchling_local_api::ops::BOTS_WORK_STATUS_SET,
            &args,
        )
        .expect_err("refused");
    assert_eq!(
        refused.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("no_app_id")
    );
    assert!(!r.ops.store.work_status_on(PROJECT).unwrap());
    let off = json!({"project": PROJECT, "on": false});
    assert!(g
        .call(
            &agent_caller(),
            notchling_local_api::ops::BOTS_WORK_STATUS_SET,
            &off
        )
        .is_ok());
}

#[path = "bots_work_status_hold_tests.rs"]
mod holds;
