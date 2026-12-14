use super::*;
use crate::bots_publish::Keys;
use crate::bots_verify::post::Ports;
use crate::bots_verify::tests::{rig, Rig, NOW_MS, PROJECT, REPO};
use crate::inbox_ops::Responder;
use notchling_engine::github::issues::{PLANNING_STATUSES, PULL_CLOSING};
use notchling_engine::github::write::AppClient;
use notchling_engine::github::write_fake::{FakeWrite, FAKE_JWT};
use notchling_engine::github::{Api, GraphQl, Request, Response, Transport};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;
use zeroize::Zeroizing;

const MINUTE_MS: i64 = 60_000;

struct Keyed;

impl Keys for Keyed {
    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

#[derive(Default)]
struct Board {
    issues: Mutex<BTreeMap<u64, (bool, Option<String>)>>,
    closing: Mutex<BTreeMap<u64, Vec<u64>>>,
    branches: Mutex<Vec<String>>,
    pulls: Mutex<Vec<(u64, String, String)>>,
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
        let body = if request.query == PULL_CLOSING {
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
            assert_eq!(request.query, PLANNING_STATUSES);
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
                ("S_prog", "In progress"),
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
                .map(|(number, body, updated)| {
                    json!({"number": number, "title": "t", "body": body, "draft": false,
                        "updated_at": updated,
                        "head": {"sha": "a".repeat(40), "ref": format!("agent/{number}-x")},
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
    board: Arc<Board>,
    write: Arc<FakeWrite>,
    raised: Raised,
    work: Arc<WorkStatus>,
}

fn work(tag: &str) -> Work {
    let r = rig(tag);
    let board = Arc::new(Board::default());
    let write = Arc::new(FakeWrite::new(REPO));
    let raised: Raised = Arc::new(Mutex::new(Vec::new()));
    let sink = raised.clone();
    let poster = Poster::new(
        r.ops.store.clone(),
        Ports {
            app: AppClient::new(write.clone()),
            keys: Arc::new(Keyed),
            reads: Arc::new(Api::new(Shared(board.clone()))),
            gate: Arc::new(|| Ok(())),
            login: Arc::new(|_| Some("notchling-agents[bot]".to_string())),
            raise: Arc::new(move |item, _: Option<Arc<dyn Responder>>| lock(&sink).push(item)),
            withdraw: Arc::new(|_| {}),
            now: Arc::new(|| NOW_MS),
        },
    );
    let work = WorkStatus::new(r.ops.store.clone(), poster, r.verifier.clone());
    r.ops.store.put_work_status(PROJECT, true).unwrap();
    Work {
        r,
        board,
        write,
        raised,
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
        let mut pulls = lock(&self.board.pulls);
        pulls.retain(|(n, _, _)| *n != number);
        pulls.push((number, body.to_string(), updated.to_string()));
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
    let ids: std::collections::BTreeSet<String> = lock(&w.raised)
        .iter()
        .filter(|i| i.id.starts_with(NOTICE_PREFIX))
        .map(|i| i.id.clone())
        .collect();
    assert_eq!(ids.len(), 1);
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
