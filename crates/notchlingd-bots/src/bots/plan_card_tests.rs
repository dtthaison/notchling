use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::ask_testkit::until;
use crate::bots_plan_notices::FakePlanNotices;
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::limits_ops_tests::TempDir;
use notchling_engine::consent::ConsentStore;
use notchling_events::{MemorySink, Salt};
use notchling_work::bots::outputs::{NewOutput, OutputQuery, OutputStore};
use notchling_work::bots::preflight::{text_sha256, QUEUED};
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::Resume;
use notchling_work::github::FakeGitHub;
use std::sync::atomic::{AtomicI64, Ordering};

#[path = "plan_next_tests.rs"]
mod next;

const TITLE: &str = "Fix the thing";
const BODY: &str = "text";
const ITEM: &str = "w-1";

struct Rig {
    tmp: TempDir,
    store: Arc<BotStore>,
    consent: Arc<ConsentOps>,
    notices: Arc<FakePlanNotices>,
    bots: Arc<SwitchFlag>,
    vault: Arc<SwitchFlag>,
    pub clock: Arc<AtomicI64>,
    cards: RealPlanCards,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn serve(github: &FakeGitHub, body: &str) {
    serve_labelled(github, body, &[QUEUED]);
}

fn serve_labelled(github: &FakeGitHub, body: &str, labels: &[&str]) {
    serve_from("dtthaison", github, body, labels);
}

fn serve_from(actor: &str, github: &FakeGitHub, body: &str, labels: &[&str]) {
    let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
    let issue = json!({"number": 5, "state": "open", "updated_at": "2026-11-08T12:00:00Z",
        "labels": labels, "title": TITLE, "body": body,
        "user": {"login": "reporter"}});
    let queued = json!([{"event": "labeled", "created_at": "2026-11-08T10:00:00Z",
        "label": {"name": QUEUED, "color": "ededed"},
        "actor": {"login": actor, "type": "User"}}]);
    let edits = json!({"data": {"repository": {"issue": {"lastEditedAt": null,
        "userContentEdits": {"nodes": [], "pageInfo": {"hasNextPage": false}}}}}});
    let t = github.transport();
    t.ok("repos/dtthaison/r/issues/5", &issue.to_string(), None);
    t.ok(
        "repos/dtthaison/r/issues/5/timeline?per_page=100&page=1",
        &queued.to_string(),
        None,
    );
    t.ok("graphql", &edits.to_string(), None);
}

fn bots_on() -> Arc<SwitchFlag> {
    SwitchFlag::in_memory("bots", "Bots are off.", true)
}

fn rig(tag: &str, served_body: &str) -> Rig {
    rig_serving(tag, &|github| serve(github, served_body))
}

fn rig_serving(tag: &str, serving: &dyn Fn(&FakeGitHub)) -> Rig {
    let tmp = TempDir::new(&format!("plan-card-{tag}"));
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let clock = Arc::new(AtomicI64::new(1_000_000));
    let ticking = clock.clone();
    let now: Clock = Arc::new(move || ticking.load(Ordering::SeqCst));
    let consent = ConsentOps::with_clock(
        Arc::new(ConsentStore::in_memory_for_tests()),
        room,
        Some(inbox),
        Some(Events::fixed(Arc::new(MemorySink::new()), Salt([3; 32]))),
        now.clone(),
    );
    consent.start();
    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .set_project_repo(&ProjectRepo {
            project: "p".to_string(),
            repo: "dtthaison/r".to_string(),
            root: "/tmp/p".to_string(),
            trusted: Vec::new(),
        })
        .unwrap();
    let github = Arc::new(FakeGitHub::fake());
    serving(&github);
    let (notices, bots) = (FakePlanNotices::new(), bots_on());
    let vault = SwitchFlag::in_memory("vault", "The vault is off.", true);
    let switches = [bots.clone(), vault.clone()];
    let apply = PlanApply::new(store.clone(), github, notices.clone(), switches, now);
    consent.register(PLAN, apply);
    let item = WorkItem {
        state: State::WaitingForYou(Ask::Plan),
        origin: "issue".to_string(),
        issue: Some(5),
        pinned_sha: Some(text_sha256(TITLE, BODY)),
        ..WorkItem::new(ITEM, "p", "bug", TITLE, 1_000_000)
    };
    store.insert_item(&item).unwrap();
    Rig {
        tmp,
        store,
        cards: RealPlanCards::new(consent.clone()),
        consent,
        notices,
        bots,
        vault,
        clock,
    }
}

fn part(title: &str) -> Value {
    json!({"title": title, "why": "because", "where": ["crates/a.rs"], "size": "S"})
}

fn spec_of(split: Vec<Value>) -> Value {
    json!({"v": 1, "goal": "Make it work", "kind": "bug", "where": ["crates/a.rs"],
        "adds": ["crates/b.rs"], "doneWhen": ["It works"], "agentPath": "cargo test",
        "outOfScope": ["Everything else"], "size": if split.is_empty() { "S" } else { "L" },
        "split": split, "protected": [], "outside": false,
        "issue": {"number": 5, "sha256": text_sha256(TITLE, BODY)}})
}

fn input(spec: Value) -> PlanCardInput {
    PlanCardInput {
        project: "p".to_string(),
        issue: 5,
        issue_sha: text_sha256(TITLE, BODY),
        spec,
        outside: false,
    }
}

fn item(r: &Rig) -> WorkItem {
    r.store.get_item(ITEM).unwrap().unwrap()
}

fn shown(r: &Rig, spec: &Value) {
    r.store
        .set_spec(ITEM, Some(&spec.to_string()), Some("S"), 1_000_000)
        .unwrap();
}

fn open(r: &Rig, spec: Value) -> String {
    shown(r, &spec);
    r.cards.open(&item(r), &input(spec)).unwrap()
}

fn state_of(r: &Rig, card: &str) -> String {
    r.consent.get_row(card).unwrap().state.as_str().to_string()
}

fn settled(r: &Rig, card: &str, state: &str) {
    until("the card settles", || state_of(r, card) == state);
}

fn last_event(r: &Rig) -> (String, Option<String>, Option<String>) {
    let events = r.store.events(ITEM).unwrap();
    let last = events.last().unwrap();
    (last.by.clone(), last.device.clone(), last.card.clone())
}

#[test]
fn a_plan_opens_one_card_in_the_shape_the_app_reads() {
    let r = rig("shape", BODY);
    let card = open(&r, spec_of(Vec::new()));
    let row = r.consent.get_row(&card).unwrap();
    assert_eq!(row.kind, "plan");
    assert_eq!(row.target, ITEM);
    let change = &row.change;
    assert_eq!(change["action"], "plan");
    assert_eq!(change["item"], ITEM);
    assert_eq!(change["project"], "p");
    assert_eq!(change["issue"]["number"], 5);
    assert_eq!(change["issue"]["sha256"], text_sha256(TITLE, BODY));
    assert_eq!(change["kind"], "bug");
    assert_eq!(change["size"], "S");
    assert_eq!(change["where"], json!(["crates/a.rs"]));
    assert_eq!(change["adds"], json!(["crates/b.rs"]));
    assert_eq!(change["protected"], json!([]));
    assert_eq!(change["goal"], "Make it work");
    assert_eq!(change["doneWhen"], json!(["It works"]));
    assert_eq!(change["agentPath"], "cargo test");
    assert_eq!(change["outOfScope"], json!(["Everything else"]));
    assert_eq!(change["split"], json!([]));
    assert_eq!(change["outside"], false);
    assert_eq!(change["spec"]["goal"], "Make it work");
    assert_eq!(row.facts[0]["line"], "consent-bots-plan");
    assert!(row.idem_key.as_deref().unwrap().starts_with("plan:w-1:"));
}

#[test]
fn the_same_spec_opens_one_card_and_a_new_spec_withdraws_the_old_card() {
    let r = rig("key", BODY);
    let first = open(&r, spec_of(Vec::new()));
    assert_eq!(open(&r, spec_of(Vec::new())), first);
    assert_eq!(r.consent.store().open_rows().unwrap().len(), 1);
    let mut other = spec_of(Vec::new());
    other["goal"] = json!("Something else");
    let second = open(&r, other);
    assert_ne!(second, first);
    assert_eq!(state_of(&r, &first), "withdrawn");
    let open_rows = r.consent.store().open_rows().unwrap();
    assert_eq!(open_rows.len(), 1);
    assert_eq!(open_rows[0].id, second);
}

#[test]
fn approve_of_a_card_for_a_spec_that_was_replaced_withdraws_it_and_changes_nothing() {
    let r = rig("replaced", BODY);
    let card = open(&r, spec_of(Vec::new()));
    let mut other = spec_of(Vec::new());
    other["goal"] = json!("Something else");
    shown(&r, &other);
    let before = r.store.events(ITEM).unwrap().len();
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "withdrawn");
    let kept = item(&r);
    assert_eq!(kept.state, State::WaitingForYou(Ask::Plan));
    assert_eq!(kept.detail, None);
    assert_eq!(r.store.events(ITEM).unwrap().len(), before);
    assert!(r.store.children_of(ITEM).unwrap().is_empty());
    let trust = r
        .store
        .outputs(&OutputQuery {
            item: Some(ITEM.to_string()),
            limit: 10,
            ..OutputQuery::default()
        })
        .unwrap();
    assert!(trust.iter().all(|o| o.trust != "owner"));
}

#[test]
fn approve_of_a_card_for_another_issue_text_withdraws_it() {
    let r = rig("pin", BODY);
    let spec = spec_of(Vec::new());
    shown(&r, &spec);
    let mut stale = input(spec);
    stale.issue_sha = "other".to_string();
    let card = r.cards.open(&item(&r), &stale).unwrap();
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "withdrawn");
    assert_eq!(item(&r).state, State::WaitingForYou(Ask::Plan));
}

#[test]
fn an_unreadable_protected_list_is_shown_as_protected() {
    let r = rig("protected", BODY);
    let mut spec = spec_of(Vec::new());
    spec.as_object_mut().unwrap().remove("protected");
    let card = open(&r, spec);
    assert_eq!(r.consent.get_row(&card).unwrap().change["protected"], true);
}

#[test]
fn an_agent_view_of_the_card_has_no_model_words() {
    let r = rig("shape-agent", BODY);
    let card = open(&r, spec_of(vec![part("One"), part("Two")]));
    let row = r.consent.get_row(&card).unwrap();
    let mut view = json!({"change": row.change.clone()});
    PlanApply::new(
        r.store.clone(),
        Arc::new(FakeGitHub::fake()),
        FakePlanNotices::new(),
        [bots_on(), bots_on()],
        Arc::new(|| 0),
    )
    .shape(&row, &mut view, true);
    let change = view["change"].as_object().unwrap();
    for key in HIDDEN_FROM_AGENTS {
        assert!(!change.contains_key(key), "{key}");
    }
    assert_eq!(change["issue"]["number"], 5);
}

#[test]
fn approve_moves_the_item_to_building_and_records_the_card_and_device() {
    let r = rig("approve", BODY);
    let outputs = OutputStore::new(&r.tmp.path("outputs"));
    outputs
        .put(
            &r.store,
            &NewOutput {
                kind: "spec",
                mime: "application/json",
                run: "run-1",
                item: Some(ITEM),
                bot: "planner",
                project: "p",
                trust: Trust::Outside,
                created_ms: 1_000_000,
            },
            b"{}",
        )
        .unwrap();
    let card = open(&r, spec_of(Vec::new()));
    r.consent
        .decide(&card, true, None, "phone", Some("pixel-7".to_string()))
        .unwrap();
    settled(&r, &card, "applied");
    let done = item(&r);
    assert_eq!(done.state, State::Building);
    assert_eq!(done.detail.as_deref(), Some("no_builder"));
    assert_eq!(
        last_event(&r),
        ("phone".to_string(), Some("pixel-7".to_string()), Some(card))
    );
    let rows = r
        .store
        .outputs(&OutputQuery {
            item: Some(ITEM.to_string()),
            limit: 10,
            ..OutputQuery::default()
        })
        .unwrap();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|o| o.trust == "owner"));
}

#[test]
fn approve_of_a_split_makes_proposed_children_and_the_parent_split() {
    let r = rig("split", BODY);
    let card = open(&r, spec_of(vec![part("One"), part("Two")]));
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "applied");
    assert_eq!(item(&r).state, State::Split);
    let kids = r.store.children_of(ITEM).unwrap();
    assert_eq!(kids.len(), 2);
    assert!(kids.iter().all(|(_, state)| *state == State::Proposed));
    assert_eq!(last_event(&r), ("mac".to_string(), None, Some(card)));
}

fn split_duplicate(r: &Rig, title: &str, parent: Option<&str>) -> String {
    let Proposed::Created { id, .. } = r
        .store
        .propose(&Proposal {
            project: "p",
            organization: "personal",
            kind: "bug",
            title,
            why: None,
            paths: &["crates/a.rs".to_string()],
            links: &[],
            subject: None,
            parent,
            by: "code",
            origin: "split",
            run: None,
            bot: None,
            session: None,
            unverified: false,
            now: 1_000_000,
        })
        .unwrap()
    else {
        panic!("expected a new proposal");
    };
    id
}

#[test]
fn rereview_a_rejected_parent_closes_new_and_matching_split_children() {
    let r = rig("split-rejected", BODY);
    let duplicate = split_duplicate(&r, "One", Some(ITEM));
    let card = open(&r, spec_of(vec![part("One"), part("Two")]));
    let row = r.consent.get_row(&card).unwrap();
    let store = r.store.clone();
    let handler = PlanApply::new(
        r.store.clone(),
        Arc::new(FakeGitHub::fake()),
        FakePlanNotices::new(),
        [bots_on(), bots_on()],
        Arc::new(move || {
            store
                .apply(ITEM, ItemEvent::Closed, 1_000_001, None)
                .unwrap();
            1_000_002
        }),
    );

    assert!(handler.apply(&row, None, None).is_err());
    let kids = r.store.children_of(ITEM).unwrap();
    assert_eq!(kids.len(), 2);
    assert!(kids.iter().any(|(id, _)| id == &duplicate));
    for (id, state) in kids {
        assert_eq!(state, State::Closed);
        let child = r.store.get_item(&id).unwrap().unwrap();
        assert_eq!(child.detail.as_deref(), Some("split_failed"));
    }
}

#[test]
fn rereview_an_unrelated_duplicate_cannot_fill_a_split_part() {
    let r = rig("split-duplicate", BODY);
    let unrelated = split_duplicate(&r, "Two", None);
    let card = open(&r, spec_of(vec![part("One"), part("Two")]));
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "failed");
    assert_eq!(item(&r).state, State::WaitingForYou(Ask::Plan));
    let kids = r.store.children_of(ITEM).unwrap();
    assert_eq!(kids.len(), 1);
    assert_eq!(kids[0].1, State::Closed);
    let unrelated = r.store.get_item(&unrelated).unwrap().unwrap();
    assert_eq!(unrelated.state, State::Proposed);
    assert!(unrelated.parent.is_none());
}

#[test]
fn edit_saves_the_note_for_the_planner_and_returns_the_item_to_planning() {
    let r = rig("edit", BODY);
    let card = open(&r, spec_of(Vec::new()));
    r.consent
        .decide_noted(
            &card,
            false,
            (None, Some("Leave the zone alone")),
            "mac",
            Some("laptop".to_string()),
        )
        .unwrap();
    until("the item plans again", || item(&r).state == State::Planning);
    let notes = r.store.notes(ITEM, Some("steer")).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].text, "Leave the zone alone");
    assert_eq!(
        last_event(&r),
        ("mac".to_string(), Some("laptop".to_string()), Some(card))
    );
}

#[test]
fn reject_closes_the_item_as_rejected() {
    let r = rig("reject", BODY);
    let card = open(&r, spec_of(Vec::new()));
    r.consent
        .decide(&card, false, None, "phone", Some("pixel-7".to_string()))
        .unwrap();
    until("the item closes", || item(&r).state == State::Closed);
    assert_eq!(item(&r).detail.as_deref(), Some("rejected"));
    assert!(r.store.notes(ITEM, Some("steer")).unwrap().is_empty());
    assert_eq!(
        last_event(&r),
        ("phone".to_string(), Some("pixel-7".to_string()), Some(card))
    );
}

#[test]
fn an_expired_card_leaves_the_item_waiting_for_you() {
    let r = rig("expired", BODY);
    let card = open(&r, spec_of(Vec::new()));
    let ends = r.consent.get_row(&card).unwrap().expires_ms;
    r.clock.store(ends + 1, Ordering::SeqCst);
    r.consent.tick();
    settled(&r, &card, "expired");
    assert_eq!(item(&r).state, State::WaitingForYou(Ask::Plan));
}

#[test]
fn an_issue_whose_text_changed_withdraws_the_card_and_blocks_the_item_for_planning() {
    let r = rig("changed", "an edited body");
    let card = open(&r, spec_of(Vec::new()));
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "withdrawn");
    let blocked = item(&r);
    assert_eq!(blocked.state, State::Blocked(Resume::Planning));
    assert_eq!(blocked.detail.as_deref(), Some("text_changed"));
    assert_eq!(last_event(&r), ("code".to_string(), None, Some(card)));
    assert!(r.store.children_of(ITEM).unwrap().is_empty());
}

#[test]
fn an_issue_that_lost_the_label_withdraws_the_card_and_closes_the_item() {
    let r = rig_serving("unlabelled", &|github| {
        serve_labelled(github, BODY, &[]);
    });
    let card = open(&r, spec_of(Vec::new()));
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "withdrawn");
    let closed = item(&r);
    assert_eq!(closed.state, State::Closed);
    assert_eq!(closed.detail.as_deref(), Some("not_queued"));
    assert_eq!(last_event(&r), ("code".to_string(), None, Some(card)));
}

#[test]
fn an_unreadable_issue_withdraws_the_card_and_leaves_the_item_waiting() {
    let r = rig_serving("unreadable", &|_| {});
    let card = open(&r, spec_of(Vec::new()));
    let before = r.store.events(ITEM).unwrap().len();
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "withdrawn");
    assert_eq!(item(&r).state, State::WaitingForYou(Ask::Plan));
    assert_eq!(r.store.events(ITEM).unwrap().len(), before);
}

#[test]
fn a_card_for_an_item_that_is_no_longer_waiting_does_nothing() {
    let r = rig("moved", BODY);
    let card = open(&r, spec_of(Vec::new()));
    r.store
        .apply_by(
            ITEM,
            ItemEvent::PlanEdited,
            1_000_001,
            None,
            &Actor::by("test"),
        )
        .unwrap();
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "withdrawn");
    assert_eq!(item(&r).state, State::Planning);
}

#[test]
fn an_expired_card_is_opened_again_for_the_stored_plan_and_its_approve_builds() {
    let r = rig("reopen", BODY);
    let first = open(&r, spec_of(Vec::new()));
    let ends = r.consent.get_row(&first).unwrap().expires_ms;
    r.clock.store(ends + 1, Ordering::SeqCst);
    r.consent.tick();
    settled(&r, &first, "expired");
    let second = r.cards.reopen(&item(&r)).unwrap();
    assert_ne!(second, first);
    assert_eq!(r.cards.reopen(&item(&r)).unwrap(), second);
    r.consent.decide(&second, true, None, "mac", None).unwrap();
    settled(&r, &second, "applied");
    assert_eq!(item(&r).state, State::Building);
}

#[test]
fn an_item_that_is_not_waiting_for_a_plan_gets_no_card() {
    let r = rig("not-waiting", BODY);
    open(&r, spec_of(Vec::new()));
    r.store
        .apply_by(
            ITEM,
            ItemEvent::PlanEdited,
            1_000_001,
            None,
            &Actor::by("test"),
        )
        .unwrap();
    assert!(r.cards.reopen(&item(&r)).is_err());
}

#[test]
fn an_unreadable_issue_at_approve_leaves_the_item_waiting_and_the_next_open_makes_a_card() {
    let r = rig_serving("unreadable-again", &|_| {});
    let first = open(&r, spec_of(Vec::new()));
    r.consent.decide(&first, true, None, "mac", None).unwrap();
    settled(&r, &first, "withdrawn");
    assert_eq!(item(&r).state, State::WaitingForYou(Ask::Plan));
    let second = r.cards.reopen(&item(&r)).unwrap();
    assert_ne!(second, first);
    assert_eq!(state_of(&r, &second), "waiting");
}

#[test]
fn a_store_that_cannot_be_read_at_approve_refuses_nothing() {
    let r = rig("store-unread", BODY);
    let card = open(&r, spec_of(Vec::new()));
    let row = r.consent.get_row(&card).unwrap();
    let dir = r.tmp.path("db");
    let store = Arc::new(BotStore::open(&dir).unwrap());
    let repo = r.store.project_repo("p").unwrap().unwrap();
    store.set_project_repo(&repo).unwrap();
    store.insert_item(&item(&r)).unwrap();
    let db = rusqlite::Connection::open(dir.join(notchling_engine::store::DB_NAME)).unwrap();
    db.execute_batch("ALTER TABLE bot_verdicts RENAME TO away")
        .unwrap();
    let github = Arc::new(FakeGitHub::fake());
    serve_from("helper", &github, BODY, &[QUEUED]);
    let handler = PlanApply::new(
        store.clone(),
        github,
        FakePlanNotices::new(),
        [bots_on(), bots_on()],
        Arc::new(|| 1_000_001),
    );
    assert_eq!(handler.recheck(&row), Err("unreadable".to_string()));
    let kept = store.get_item(ITEM).unwrap().unwrap();
    assert_eq!(kept.state, State::WaitingForYou(Ask::Plan));
}

fn put_output(r: &Rig, kind: &str, run: &str, bytes: &[u8]) {
    let outputs = OutputStore::new(&r.tmp.path("outputs"));
    outputs
        .put(
            &r.store,
            &NewOutput {
                kind,
                mime: "application/json",
                run,
                item: Some(ITEM),
                bot: "planner",
                project: "p",
                trust: Trust::Outside,
                created_ms: 1_000_000,
            },
            bytes,
        )
        .unwrap();
}

fn open_with(r: &Rig, spec: Value, outside: bool) -> String {
    shown(r, &spec);
    let plan = PlanCardInput {
        outside,
        ..input(spec)
    };
    r.cards.open(&item(r), &plan).unwrap()
}

#[test]
fn a_phone_cannot_allow_a_plan_with_outside_text_or_protected_paths() {
    let r = rig("phone-outside", BODY);
    let card = open_with(&r, spec_of(Vec::new()), true);
    assert!(r.consent.decide(&card, true, None, "phone", None).is_err());
    assert_eq!(state_of(&r, &card), "waiting");
    assert_eq!(item(&r).state, State::WaitingForYou(Ask::Plan));
    let mut protected = spec_of(Vec::new());
    protected["protected"] = json!(["docs/notes/inbox.md"]);
    let second = open_with(&r, protected, false);
    assert!(r
        .consent
        .decide(&second, true, None, "phone", None)
        .is_err());
    assert_eq!(state_of(&r, &second), "waiting");
    r.consent.decide(&second, true, None, "mac", None).unwrap();
    settled(&r, &second, "applied");
    assert_eq!(item(&r).state, State::Building);
}

#[test]
fn a_phone_may_deny_any_plan() {
    let r = rig("phone-deny", BODY);
    let card = open_with(&r, spec_of(Vec::new()), true);
    r.consent.decide(&card, false, None, "phone", None).unwrap();
    settled(&r, &card, "denied");
}

#[test]
fn a_split_that_cannot_make_every_part_makes_none_and_leaves_the_plan_waiting() {
    let r = rig("split-capped", BODY);
    let parts: Vec<Value> = (0..7).map(|n| part(&format!("Part {n}"))).collect();
    let card = open(&r, spec_of(parts));
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "failed");
    assert_eq!(item(&r).state, State::WaitingForYou(Ask::Plan));
    let kids = r.store.children_of(ITEM).unwrap();
    assert!(kids.iter().all(|(_, state)| *state == State::Closed));
    for (id, _) in &kids {
        let closed = r.store.get_item(id).unwrap().unwrap();
        assert_eq!(closed.detail.as_deref(), Some("split_failed"));
    }
}

#[test]
fn approve_makes_only_the_latest_spec_and_report_owner_trusted() {
    let r = rig("trust-latest", BODY);
    put_output(&r, "spec", "run-1", b"{\"a\":1}");
    put_output(&r, "report", "run-1", b"first");
    put_output(&r, "spec", "run-2", b"{\"a\":2}");
    put_output(&r, "report", "run-2", b"second");
    let card = open(&r, spec_of(Vec::new()));
    r.consent.decide(&card, true, None, "mac", None).unwrap();
    settled(&r, &card, "applied");
    let rows = r
        .store
        .outputs(&OutputQuery {
            item: Some(ITEM.to_string()),
            limit: 10,
            ..OutputQuery::default()
        })
        .unwrap();
    assert_eq!(rows.len(), 4);
    for kind in ["spec", "report"] {
        let mut of_kind: Vec<_> = rows.iter().filter(|o| o.kind == kind).collect();
        of_kind.sort_by_key(|o| o.n);
        assert_eq!(of_kind.last().map(|o| o.trust.as_str()), Some("owner"));
        assert_eq!(of_kind.first().map(|o| o.trust.as_str()), Some("outside"));
    }
}
