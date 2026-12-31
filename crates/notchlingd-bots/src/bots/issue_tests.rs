use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::bots_build_ports::{BuildFailure, Publish, PublishResult};
use crate::bots_ops::tests::{reason, rig, Rig};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use notchling_local_api::{AgentIdentity, ErrorCode};
use notchling_work::bots::review_state::ProjectRepo;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<PublishRequest>>,
    fail_labels: AtomicU32,
}

impl Fake {
    fn actions(&self) -> Vec<String> {
        lock(&self.seen)
            .iter()
            .map(|r| match &r.action {
                PublishAction::Issue { title, .. } => format!("issue {title}"),
                PublishAction::Label { number, label } => format!("label {number} {label}"),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn body(&self) -> String {
        lock(&self.seen)
            .iter()
            .find_map(|r| match &r.action {
                PublishAction::Issue { body, .. } => Some(body.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }
}

impl Publish for Fake {
    fn publish(&self, request: PublishRequest) -> Result<PublishResult, BuildFailure> {
        let mut seen = lock(&self.seen);
        let issues = seen
            .iter()
            .filter(|r| matches!(r.action, PublishAction::Issue { .. }))
            .count() as u64;
        seen.push(request.clone());
        match request.action {
            PublishAction::Issue { .. } => Ok(PublishResult {
                sha: None,
                number: Some(40 + issues),
                url: Some(format!(
                    "https://github.com/acme/app/issues/{}",
                    40 + issues
                )),
            }),
            PublishAction::Label { number, .. } => {
                if self
                    .fail_labels
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                    .is_ok()
                {
                    return Err(BuildFailure {
                        reason: "github_down",
                    });
                }
                Ok(PublishResult {
                    sha: None,
                    number: Some(number),
                    url: None,
                })
            }
            _ => Ok(PublishResult::default()),
        }
    }
}

struct World {
    r: Rig,
    fake: Arc<Fake>,
    inbox: Arc<InboxOps>,
    cards: Arc<BotsIssue>,
    _tmp: TempDir,
}

fn inline() -> Spawn {
    Arc::new(|job| job())
}

fn world(tag: &str) -> World {
    let r = rig(tag, true);
    r.install("maintainer", "p");
    r.ops
        .store
        .set_project_repo(&ProjectRepo {
            project: "p".into(),
            repo: "acme/app".into(),
            root: "/x".into(),
            trusted: vec![],
        })
        .unwrap();
    let tmp = TempDir::new(&format!("bots-issue-{tag}"));
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    r.ops.bind_inbox(inbox.clone());
    let fake = Arc::new(Fake::default());
    r.ops.bind_publisher(fake.clone());
    let cards = BotsIssue::new(r.ops.clone(), inline());
    World {
        r,
        fake,
        inbox,
        cards,
        _tmp: tmp,
    }
}

impl World {
    fn policy(&self, text: &str) {
        self.r
            .app(
                ops::PROJECTS_SET,
                json!({"project": "p", "issuePolicy": text}),
            )
            .unwrap();
    }

    fn open(&self, args: Value) -> Result<Value, ApiError> {
        self.cards.call(
            &crate::consent_testkit::agent_caller(),
            ops::BOTS_ISSUE_OPEN,
            &args,
        )
    }

    fn card_ids(&self) -> Vec<String> {
        self.inbox.flush();
        self.inbox
            .items()
            .into_iter()
            .filter(|i| i.id.starts_with(ID_PREFIX) && i.state == CardState::Open)
            .map(|i| i.id)
            .collect()
    }

    fn row(&self, number: u64) -> IssueRow {
        self.r
            .ops
            .store
            .issue_row("acme/app", number)
            .unwrap()
            .unwrap()
    }
}

fn small(title: &str) -> Value {
    json!({"title": title, "body": "Pressing x twice does nothing.", "small": true,
        "repro": "1. press x\n2. press x again"})
}

#[test]
fn the_op_is_an_agent_act() {
    let w = world("spec");
    assert_eq!(w.cards.spec(ops::BOTS_ISSUE_OPEN), Some(OpSpec::AGENT_ACTS));
    assert_eq!(w.cards.spec("bots.issue.nope"), None);
}

#[test]
fn a_small_issue_with_a_repro_is_queued_at_once_when_the_policy_says_so() {
    let w = world("small");
    w.policy("small");
    let reply = w.open(small("Second x press does nothing")).unwrap();
    assert_eq!(reply["queued"], true);
    assert_eq!(reply["number"], 40);
    assert_eq!(reply["decision"], "small");
    assert_eq!(
        w.fake.actions(),
        vec![
            "issue Second x press does nothing".to_string(),
            "label 40 notchling:queued".to_string()
        ]
    );
    assert!(w.fake.body().contains("## Reproduction"));
    assert!(w.fake.body().contains("press x again"));
    let row = w.row(40);
    assert_eq!(row.decision, SMALL);
    assert!(row.filer.starts_with("session:"));
    assert!(w
        .r
        .ops
        .store
        .issue_queued_by_policy("acme/app", 40)
        .unwrap());
    assert!(w.card_ids().is_empty());
}

#[test]
fn the_default_policy_asks_on_a_card_and_allow_adds_the_label() {
    let w = world("ask");
    let reply = w.open(small("Ask first")).unwrap();
    assert_eq!(reply["queued"], false);
    assert_eq!(reply["policy"], "ask");
    assert_eq!(w.fake.actions(), vec!["issue Ask first".to_string()]);
    let ids = w.card_ids();
    assert_eq!(ids.len(), 1);
    let card = w
        .inbox
        .items()
        .into_iter()
        .find(|i| i.id == ids[0])
        .unwrap();
    assert_eq!(card.title, "Queue for the Builder?");
    assert!(card.detail.contains("acme/app #40: Ask first"));
    assert!(!w
        .r
        .ops
        .store
        .issue_queued_by_policy("acme/app", 40)
        .unwrap());
    let out = w.inbox.decide(&ids[0], ActionId::Allow, "mac").unwrap();
    assert!(out.answered);
    assert_eq!(
        w.fake.actions(),
        vec![
            "issue Ask first".to_string(),
            "label 40 notchling:queued".to_string()
        ]
    );
    assert_eq!(w.row(40).decision, ALLOWED);
    assert!(w
        .r
        .ops
        .store
        .issue_queued_by_policy("acme/app", 40)
        .unwrap());
    assert!(w.card_ids().is_empty());
}

#[test]
fn deny_leaves_the_issue_open_and_unqueued() {
    let w = world("deny");
    w.open(small("Not now")).unwrap();
    let ids = w.card_ids();
    let out = w.inbox.decide(&ids[0], ActionId::Deny, "mac").unwrap();
    assert!(out.answered);
    assert_eq!(w.row(40).decision, DECLINED);
    assert_eq!(w.fake.actions(), vec!["issue Not now".to_string()]);
    assert!(!w
        .r
        .ops
        .store
        .issue_queued_by_policy("acme/app", 40)
        .unwrap());
}

#[test]
fn an_agent_can_not_answer_the_card() {
    let w = world("agent-answers");
    w.open(small("Mine")).unwrap();
    let ids = w.card_ids();
    for action in [ActionId::Allow, ActionId::Deny] {
        let out = w.inbox.decide(&ids[0], action, "agent");
        assert!(out.map_or(true, |o| !o.answered), "{action:?}");
    }
    assert_eq!(w.row(40).decision, CARD);
    assert_eq!(w.fake.actions(), vec!["issue Mine".to_string()]);
}

#[test]
fn off_refuses_and_publishes_nothing() {
    let w = world("off");
    w.policy("off");
    let e = w.open(small("Nope")).unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(reason(e), "policy_off");
    assert!(w.fake.actions().is_empty());
}

#[test]
fn an_issue_that_names_a_guarded_file_always_goes_to_the_card() {
    let w = world("guarded");
    w.policy("small");
    let guarded = [
        json!({"title": "Edit AGENTS.md", "body": "x", "small": true, "repro": "y"}),
        json!({"title": "Stale text", "body": "See docs/notes/chat.md", "small": true, "repro": "y"}),
        json!({"title": "Odd", "body": "x", "small": true, "repro": "open crates/engine/src/accounts/store.rs"}),
        json!({"title": "Settings bug", "body": "in ~/.claude/settings.json", "small": true, "repro": "y"}),
    ];
    for (i, args) in guarded.iter().enumerate() {
        let reply = w.open(args.clone()).unwrap();
        assert_eq!(reply["queued"], false, "{args}");
        assert_eq!(reply["why"], WHY_PROTECTED, "{args}");
        assert_eq!(w.row(40 + i as u64).decision, CARD);
    }
    assert_eq!(w.card_ids().len(), 4);
    assert!(w.fake.actions().iter().all(|a| !a.starts_with("label")));
}

#[test]
fn small_needs_the_flag_a_repro_and_a_known_agent() {
    let w = world("conditions");
    w.policy("small");
    let no_flag = w
        .open(json!({"title": "A", "body": "b", "repro": "r"}))
        .unwrap();
    assert_eq!(no_flag["why"], WHY_NOT_SMALL);
    let no_repro = w
        .open(json!({"title": "B", "body": "b", "small": true}))
        .unwrap();
    assert_eq!(no_repro["why"], WHY_NO_REPRO);
    *w.r.c.who.lock().unwrap() = AgentIdentity::shell();
    let unknown = w.open(small("C")).unwrap();
    assert_eq!(unknown["why"], WHY_UNVERIFIED);
    assert_eq!(unknown["queued"], false);
    assert_eq!(w.card_ids().len(), 3);
}

#[test]
fn a_title_used_before_is_refused() {
    let w = world("dup");
    w.open(small("Same words")).unwrap();
    let e = w.open(small("  same   WORDS ")).unwrap_err();
    assert_eq!(reason(e), "duplicate");
    assert_eq!(w.fake.actions().len(), 1);
    w.r.clock
        .fetch_add(DUPLICATE_MS + 1, std::sync::atomic::Ordering::SeqCst);
    assert!(w.open(small("Same words")).is_ok());
}

#[test]
fn five_issues_a_day_for_a_project() {
    let w = world("limit");
    for n in 0..PER_DAY {
        w.open(small(&format!("Issue {n}"))).unwrap();
    }
    let e = w.open(small("One more")).unwrap_err();
    assert_eq!(reason(e), "daily_limit");
    assert_eq!(w.fake.actions().len(), PER_DAY as usize);
    w.r.clock
        .fetch_add(86_400_000, std::sync::atomic::Ordering::SeqCst);
    assert!(w.open(small("One more")).is_ok());
}

#[test]
fn a_label_that_fails_turns_into_a_card_and_allow_tries_again() {
    let w = world("label-fails");
    w.policy("small");
    w.fake.fail_labels.store(1, Ordering::SeqCst);
    let reply = w.open(small("Flaky")).unwrap();
    assert_eq!(reply["queued"], false);
    assert_eq!(reply["why"], WHY_LABEL);
    assert_eq!(w.row(40).decision, CARD);
    assert!(!w
        .r
        .ops
        .store
        .issue_queued_by_policy("acme/app", 40)
        .unwrap());
    let ids = w.card_ids();
    assert_eq!(ids.len(), 1);
    assert!(w.inbox.items()[0]
        .detail
        .contains("label could not be added"));
    w.inbox.decide(&ids[0], ActionId::Allow, "mac").unwrap();
    assert!(w
        .r
        .ops
        .store
        .issue_queued_by_policy("acme/app", 40)
        .unwrap());
}

#[test]
fn an_allow_whose_label_fails_comes_back_as_a_new_card() {
    let w = world("allow-fails");
    w.open(small("Again")).unwrap();
    let first = w.card_ids();
    w.r.clock
        .fetch_add(5_000, std::sync::atomic::Ordering::SeqCst);
    w.fake.fail_labels.store(1, Ordering::SeqCst);
    w.inbox.decide(&first[0], ActionId::Allow, "mac").unwrap();
    assert_eq!(w.row(40).decision, CARD);
    w.cards.adopt();
    let second = w.card_ids();
    assert_eq!(second.len(), 1);
    assert_ne!(second[0], first[0]);
    w.inbox.decide(&second[0], ActionId::Allow, "mac").unwrap();
    assert_eq!(w.row(40).decision, ALLOWED);
}

#[test]
fn a_card_waiting_across_a_restart_is_raised_again() {
    let w = world("restart");
    w.open(small("Wait for me")).unwrap();
    let tmp = TempDir::new("bots-issue-restart-inbox");
    let fresh = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    let again = rig("restart2", true);
    let bots = BotsOps::new(
        w.r.ops.store.clone(),
        again.c.consent.clone(),
        again.switch.clone(),
        Arc::new(|| 2_000_000),
    );
    bots.bind_inbox(fresh.clone());
    bots.bind_publisher(w.fake.clone());
    let cards = BotsIssue::new(bots, inline());
    cards.sweep(0);
    fresh.flush();
    let ids: Vec<String> = fresh
        .items()
        .into_iter()
        .filter(|i| i.id.starts_with(ID_PREFIX))
        .map(|i| i.id)
        .collect();
    assert_eq!(ids.len(), 1);
    fresh.decide(&ids[0], ActionId::Allow, "mac").unwrap();
    assert_eq!(w.row(40).decision, ALLOWED);
    cards.sweep(1);
    fresh.flush();
    assert!(fresh
        .items()
        .into_iter()
        .all(|i| i.state != CardState::Open || !i.id.starts_with(ID_PREFIX)));
}

#[test]
fn the_project_is_the_only_one_or_named() {
    let w = world("projects");
    assert!(w.open(small("One")).is_ok());
    w.r.install("maintainer", "q");
    let e = w.open(small("Two")).unwrap_err();
    assert_eq!(reason(e), "no_project");
    let named = json!({"title": "Two", "body": "b", "project": "p"});
    assert!(w.open(named).is_ok());
    let e = w
        .open(json!({"title": "Three", "body": "b", "project": "zzz"}))
        .unwrap_err();
    assert_eq!(reason(e), "no_project");
}

#[test]
fn bad_input_is_refused_before_anything_is_published() {
    let w = world("bad");
    for args in [
        json!({"body": "b"}),
        json!({"title": "t"}),
        json!({"title": "t", "body": "b", "small": "yes"}),
        json!({"title": "t", "body": 5}),
        json!({"title": "t", "body": "x".repeat(BODY_CHARS + 1)}),
        json!({"title": "t", "body": "b", "repro": "x".repeat(REPRO_CHARS + 1)}),
        json!({"title": "x".repeat(257), "body": "b"}),
    ] {
        assert!(w.open(args.clone()).is_err(), "{args}");
    }
    assert!(w.fake.actions().is_empty());
}

#[test]
fn only_the_app_sets_the_policy_and_only_to_a_known_value() {
    let w = world("set");
    let set = json!({"project": "p", "issuePolicy": "small"});
    let e = w.r.agent(ops::PROJECTS_SET, set.clone()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    let both = json!({"project": "p", "issuePolicy": "small", "planShortcut": true});
    assert!(w.r.agent(ops::PROJECTS_SET, both).is_err());
    assert_eq!(
        w.r.ops.store.issue_policy("p").unwrap(),
        notchling_work::bots::issue_policy::Policy::Ask
    );
    w.r.app(ops::PROJECTS_SET, set).unwrap();
    assert_eq!(
        w.r.ops.store.issue_policy("p").unwrap(),
        notchling_work::bots::issue_policy::Policy::Small
    );
    let e =
        w.r.app(
            ops::PROJECTS_SET,
            json!({"project": "p", "issuePolicy": "always"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    let got =
        w.r.agent(ops::PROJECTS_GET, json!({"project": "p"}))
            .unwrap();
    assert_eq!(got["issuePolicy"], "small");
    let list = w.r.app(ops::BOTS_LIST, json!({})).unwrap();
    assert_eq!(list["bots"][0]["issuePolicy"], "small");
}

#[test]
fn a_press_that_is_not_taken_says_why() {
    let gone = Answer {
        cards: Weak::new(),
        repo: "o/r".to_string(),
        number: 1,
        why: Default::default(),
    };
    let press = |by: &str| {
        assert!(!gone.answered_by(&Item::default(), ActionId::Allow, by));
        gone.refusal_note().unwrap_or_default()
    };
    assert_eq!(press("agent"), notchling_locale::inbox::refused_mac_only());
    assert_eq!(press("mac"), notchling_locale::inbox::refused_stopping());
}
