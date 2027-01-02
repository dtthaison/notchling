use super::*;
use crate::bots_recipe::CancelToken;
use crate::bots_verify::tests::{rig, Rig, NOW_MS, OTHER, PROJECT, REPO};
use crate::bots_verify::{Ran, ReproError, ReproRequest, Reproducer, Verifier};
use crate::bots_verify_heads::{bug_repro_of_folder, VerifyHeads};
use crate::bots_verify_repro::real::DelegateWriter;
use crate::bots_verify_repro::ReproWriter;
use crate::github_watch::verdicts_key;
use notchling_engine::forge::FakeForge;
use notchling_work::bots::templates::VERIFY_HEADS_RECIPE;
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::github::watch::{Event, EventKind, RepoWatch};
use std::sync::atomic::AtomicI64;

const BUG: &str = r#"{"class":"bug","missing":[]}"#;
const TITLE: &str = "Chat window crashes on paste";
const NO_ACCOUNT: &str = "Claude: No free account is available.";
const HIT: &str = "An account reached a usage limit that hasn't reset yet.";
const WALL: &str = "Individual quota reached. Resets in 2h";
const SAME: &str = r#"{"same":true}"#;

#[derive(Default)]
struct Writer {
    held: Mutex<Option<String>>,
    refuses: AtomicBool,
    taken: AtomicBool,
    limited: AtomicBool,
}

impl Reproducer for Writer {
    fn held(&self) -> Option<String> {
        self.held.lock().unwrap().clone()
    }

    fn reproduce(&self, _request: &ReproRequest, _cancel: &CancelToken) -> Result<Ran, ReproError> {
        if self.refuses.load(Ordering::SeqCst) {
            *self.held.lock().unwrap() = Some("Claude: no room to write.".into());
            return Err(ReproError::Unavailable);
        }
        if self.taken.load(Ordering::SeqCst) {
            return Err(ReproError::NoRoom);
        }
        if self.limited.load(Ordering::SeqCst) {
            return Err(ReproError::Limited);
        }
        Err(ReproError::Failed)
    }
}

struct Judged {
    w: World,
    r: Rig,
    writer: Arc<Writer>,
    verifier: Arc<Verifier>,
    watch: RepoWatch,
    now: Arc<AtomicI64>,
}

fn judged(tag: &str) -> Judged {
    judged_on(tag, world())
}

fn judged_on(tag: &str, w: World) -> Judged {
    judged_among(tag, w, &[(7, TITLE)])
}

fn judged_among(tag: &str, w: World, open: &[(u64, &str)]) -> Judged {
    let r = rig(tag);
    r.put(7, TITLE);
    r.lists(open, &[]);
    let writer = Arc::new(Writer::default());
    let now = Arc::new(AtomicI64::new(NOW_MS));
    let clock = now.clone();
    let verifier = Verifier::new(
        r.ops.store.clone(),
        r.github.clone(),
        w.reviewer.clone(),
        writer.clone(),
        Arc::new(|job| job()),
        Arc::new(move || clock.load(Ordering::SeqCst)),
    );
    w.dispatcher.bind_verifier(&verifier);
    let mut watch = RepoWatch::default();
    let event = Event {
        kind: EventKind::IssueNew,
        repo: REPO.into(),
        number: 7,
        updated_at: "2026-12-01T10:00:00Z".into(),
    };
    watch.queue(&event, false);
    r.ops.store.put_watch_state(REPO, &watch.to_json()).unwrap();
    Judged {
        w,
        r,
        writer,
        verifier,
        watch,
        now,
    }
}

impl Judged {
    fn look(&mut self) {
        let target = self.r.target();
        let issue = self.verifier.fetch(&target, 7).unwrap();
        self.verifier
            .start_pending(&target, issue, &mut self.watch, NOW_MS)
            .unwrap();
    }

    fn row(&self) -> Option<VerdictRow> {
        self.r.stored(7)
    }

    fn held(&self) -> Option<String> {
        let held = self.w.dispatcher.verifier_held(PROJECT);
        held.map(|(_, why)| why)
    }

    fn at(&self, minutes: i64) {
        let at = NOW_MS + minutes * MINUTE;
        self.now.store(at, Ordering::SeqCst);
    }

    fn verdicts_used(&self) -> u32 {
        let who = verdicts_key(PROJECT);
        let used = self.r.ops.store.quota_used(&who, "verdicts", NOW_MS);
        used.unwrap()
    }
}

#[test]
fn a_verifier_held_on_its_first_tool_judges_with_the_next() {
    let j = judged("verify-next-tool");
    j.w.claude.push(claude_reply(OTHER));
    j.verifier.start(&j.r.target(), 7).unwrap();
    assert_eq!(j.w.claude.specs().len(), 1);
    assert_eq!(j.row().expect("a verdict").outcome, "other");
    assert_eq!(j.held(), None);
}

#[test]
fn a_verifier_with_no_room_waits_names_each_tool_and_starts_by_itself() {
    let mut j = judged("verify-no-room");
    j.w.daemon.accounts(Vec::new());
    j.look();
    assert!(j.row().is_none());
    let said = format!("{AGY_OUT} {NO_ACCOUNT} {OFF_CODEX}");
    assert_eq!(j.held(), Some(said));
    assert!(j.w.claude.specs().is_empty());

    j.w.daemon.accounts(claude_accounts());
    j.w.claude.push(claude_reply(OTHER));
    j.look();
    assert_eq!(j.row().expect("a verdict").outcome, "other");
    assert_eq!(j.held(), None);
}

#[test]
fn a_person_who_asks_a_verifier_with_no_room_is_told_it_did_not_run() {
    let j = judged("verify-asked-no-room");
    j.w.daemon.accounts(Vec::new());
    j.verifier.start(&j.r.target(), 7).unwrap();
    assert_eq!(j.row().expect("a row").detail, "limit_reached");
    assert!(j.w.claude.specs().is_empty());
}

#[test]
fn a_bug_waits_for_a_test_writer_with_room_and_is_not_judged_again_meanwhile() {
    let mut j = judged("verify-no-writer");
    *j.writer.held.lock().unwrap() = Some("Claude: no room to write.".into());
    j.w.claude.push(claude_reply(BUG));
    j.look();
    j.look();
    assert!(j.row().is_none());
    assert_eq!(j.w.claude.specs().len(), 1);
    assert_eq!(j.held().as_deref(), Some("Claude: no room to write."));

    *j.writer.held.lock().unwrap() = None;
    j.w.claude.push(claude_reply(BUG));
    j.look();
    assert_eq!(j.row().expect("a verdict").outcome, "failed");
    assert_eq!(j.held(), None);
}

#[test]
fn a_limit_while_judging_waits_an_hour_instead_of_failing() {
    let agy = helium_error("Individual quota reached. Resets in 5d");
    let mut j = judged_on("verify-limit", world_with(Vec::new(), agy));
    j.w.daemon.accounts(Vec::new());
    j.look();
    assert!(j.row().is_none());
    let each = format!("Antigravity: {HIT} {NO_ACCOUNT} {OFF_CODEX}");
    assert_eq!(j.held(), Some(each));

    j.at(30);
    j.look();
    assert!(j.row().is_none());
    assert!(j.held().is_some());

    j.w.daemon.accounts(claude_accounts());
    j.w.claude.push(claude_reply(OTHER));
    j.at(61);
    j.look();
    assert_eq!(j.row().expect("a verdict").outcome, "other");
    assert_eq!(j.held(), None);
}

#[test]
fn one_tools_limit_while_judging_leaves_the_next_tool_to_judge() {
    let agy = helium_error("Individual quota reached. Resets in 5d");
    let mut j = judged_on("verify-limit-one-tool", world_with(Vec::new(), agy));
    j.w.daemon.accounts(Vec::new());
    j.look();
    assert!(j.row().is_none());

    j.w.daemon.accounts(claude_accounts());
    j.w.claude.push(claude_reply(OTHER));
    j.at(1);
    j.look();
    assert_eq!(j.row().expect("a verdict").outcome, "other");
    assert_eq!(j.held(), None);
}

#[test]
fn a_person_who_asks_is_not_held_back_by_an_earlier_limit() {
    let mut j = judged("verify-asked-after-limit");
    j.w.claude.push(claude_reply(WALL));
    j.look();
    assert!(j.row().is_none());

    j.at(1);
    j.w.claude.push(claude_reply(OTHER));
    j.verifier.start(&j.r.target(), 7).unwrap();
    assert_eq!(j.row().expect("a verdict").outcome, "other");
}

#[test]
fn a_limit_on_the_duplicate_question_is_waited_for_and_saves_no_doubt() {
    let open = [(7, TITLE), (3, TITLE)];
    let mut j = judged_among("verify-duplicate-limit", world(), &open);
    j.w.claude.push(claude_reply(BUG));
    j.w.claude.push(claude_reply(WALL));
    j.look();
    assert!(j.row().is_none());
    let each = format!("{AGY_OUT} Claude: {HIT} {OFF_CODEX}");
    assert_eq!(j.held(), Some(each));

    j.at(61);
    j.w.claude.push(claude_reply(BUG));
    j.w.claude.push(claude_reply(SAME));
    j.look();
    let row = j.row().expect("a verdict");
    assert_eq!(row.outcome, "duplicate");
    assert_eq!(row.confidence.as_deref(), Some("high"));
}

#[test]
fn a_limit_gives_an_asked_recheck_and_its_gap_back() {
    let j = judged("verify-recheck-back");
    j.w.claude.push(claude_reply(OTHER));
    j.verifier.start(&j.r.target(), 7).unwrap();
    j.w.claude.push(claude_reply(WALL));
    j.verifier.start(&j.r.target(), 7).unwrap();
    let watch = j.r.ops.store.watch_state(REPO).unwrap().unwrap();
    assert_eq!(RepoWatch::from_json(&watch).rechecks.get(&7), None);

    j.w.claude.push(claude_reply(OTHER));
    j.verifier.start(&j.r.target(), 7).unwrap();
    assert_eq!(j.w.claude.specs().len(), 3);
}

#[test]
fn a_reply_that_reads_like_a_limit_is_asked_three_times_and_then_given_up() {
    let mut j = judged("verify-walls");
    for hour in 0..3 {
        assert!(j.row().is_none(), "try {hour}");
        j.w.claude.push(claude_reply(WALL));
        j.at(hour * 61);
        j.look();
    }
    assert_eq!(j.w.claude.specs().len(), 3);
    assert_eq!(j.row().expect("a row").detail, "judge_failed");
}

#[test]
fn a_test_writer_that_always_ends_on_its_limit_ends_the_issue_with_the_reason() {
    let mut j = judged("verify-writer-walls");
    j.writer.limited.store(true, Ordering::SeqCst);
    for hour in 0..3 {
        assert!(j.row().is_none(), "try {hour}");
        j.w.claude.push(claude_reply(BUG));
        j.at(hour * 61);
        j.look();
    }
    assert_eq!(j.w.claude.specs().len(), 3);
    let row = j.row().expect("a row");
    assert_eq!(row.outcome, "failed");
    assert_eq!(row.detail, "writer_limit");
    assert_eq!(j.held(), None);
}

#[test]
fn limits_of_the_judge_and_of_the_test_writer_share_one_count() {
    let mut j = judged("verify-shared-walls");
    j.writer.limited.store(true, Ordering::SeqCst);
    for (hour, reply) in [WALL, BUG, WALL].into_iter().enumerate() {
        assert!(j.row().is_none(), "try {hour}");
        j.w.claude.push(claude_reply(reply));
        j.at(hour as i64 * 61);
        j.look();
    }
    assert_eq!(j.row().expect("a row").detail, "judge_failed");
}

#[test]
fn a_limit_of_the_test_writer_nobody_knew_of_is_waited_for() {
    let mut j = judged("verify-writer-limit");
    j.writer.limited.store(true, Ordering::SeqCst);
    j.w.claude.push(claude_reply(BUG));
    j.look();
    assert!(j.row().is_none());
    assert_eq!(j.held().as_deref(), Some(HIT));

    j.writer.limited.store(false, Ordering::SeqCst);
    j.at(30);
    j.look();
    assert!(j.row().is_none());
    assert_eq!(j.w.claude.specs().len(), 1);

    j.at(61);
    j.w.claude.push(claude_reply(BUG));
    j.look();
    assert_eq!(j.row().expect("a verdict").detail, "reproducer_failed");
    assert_eq!(j.held(), None);
}

#[test]
fn a_person_who_asks_is_not_held_back_by_an_earlier_limit_of_the_test_writer() {
    let mut j = judged("verify-asked-writer-limit");
    j.writer.limited.store(true, Ordering::SeqCst);
    j.w.claude.push(claude_reply(BUG));
    j.look();
    assert!(j.row().is_none());

    j.writer.limited.store(false, Ordering::SeqCst);
    j.at(1);
    j.w.claude.push(claude_reply(BUG));
    j.verifier.start(&j.r.target(), 7).unwrap();
    assert_eq!(j.row().expect("a verdict").detail, "reproducer_failed");
}

#[test]
fn a_good_verdict_starts_the_count_of_limits_again() {
    let mut j = judged("verify-walls-again");
    for (hour, reply) in [WALL, WALL, OTHER].into_iter().enumerate() {
        j.w.claude.push(claude_reply(reply));
        j.at(hour as i64 * 61);
        j.look();
    }
    assert_eq!(j.row().expect("a verdict").outcome, "other");
    j.w.claude.push(claude_reply(WALL));
    j.verifier.start(&j.r.target(), 7).unwrap();
    assert_eq!(j.w.claude.specs().len(), 4);
    assert_eq!(j.row().expect("the verdict stays").outcome, "other");
}

#[test]
fn an_asked_check_that_waits_for_a_test_writer_gives_its_verdict_back() {
    let j = judged("verify-give-back");
    *j.writer.held.lock().unwrap() = Some("Claude: no room to write.".into());
    j.w.claude.push(claude_reply(BUG));
    j.verifier.start(&j.r.target(), 7).unwrap();
    assert_eq!(j.w.claude.specs().len(), 1);
    assert_eq!(j.verdicts_used(), 0);
}

#[test]
fn a_verifier_with_every_tool_off_waits_instead_of_failing_the_issue() {
    let mut j = judged("verify-no-judge");
    delegation(&j.w.root, "delegateClaude", json!(false));
    delegation(&j.w.root, "delegateAgy", json!(false));
    j.look();
    assert!(j.row().is_none());
    let off = "Turned off in Settings → Delegation.";
    let said = format!("Codex: {off} Antigravity: {off} Claude: {off}");
    assert_eq!(j.held(), Some(said));

    delegation(&j.w.root, "delegateClaude", json!(true));
    j.w.claude.push(claude_reply(OTHER));
    j.look();
    assert_eq!(j.row().expect("a verdict").outcome, "other");
}

#[test]
fn a_person_who_asks_with_every_tool_off_is_told_there_is_no_model() {
    let j = judged("verify-asked-no-judge");
    delegation(&j.w.root, "delegateClaude", json!(false));
    delegation(&j.w.root, "delegateAgy", json!(false));
    j.verifier.start(&j.r.target(), 7).unwrap();
    assert_eq!(j.row().expect("a row").detail, "no_model");
}

#[test]
fn a_writer_refused_between_the_check_and_the_write_is_waited_for() {
    let mut j = judged("verify-writer-refused");
    j.writer.refuses.store(true, Ordering::SeqCst);
    j.w.claude.push(claude_reply(BUG));
    j.look();
    assert!(j.row().is_none());
    assert_eq!(j.held().as_deref(), Some("Claude: no room to write."));
}

#[test]
fn a_bug_whose_writer_lost_its_login_is_left_for_later() {
    let mut j = judged("verify-writer-taken");
    j.writer.taken.store(true, Ordering::SeqCst);
    j.w.claude.push(claude_reply(BUG));
    j.look();
    assert!(j.row().is_none());
}

#[test]
fn the_pull_request_check_of_a_held_verifier_names_each_tool() {
    let j = judged("verify-heads-held");
    j.w.daemon.accounts(Vec::new());
    let heads = Arc::new(VerifyHeads::new(j.r.github.clone(), bug_repro_of_folder()));
    heads.bind(j.verifier.clone(), Arc::new(FakeForge::new()));
    j.w.store
        .upsert_instance(&Instance {
            bot: "verifier".into(),
            project: "p1".into(),
            organization: "personal".into(),
            level: Level::Active,
            follow: Follow::Pin,
            template: TemplateRef {
                id: "maintainer".into(),
                version: 1,
                hash: "h".into(),
            },
        })
        .unwrap();
    j.w.store
        .upsert_grant(&Grant {
            bot: "verifier".into(),
            project: "p1".into(),
            tools: Vec::new(),
            paths: Vec::new(),
            network: Vec::new(),
            commands: Vec::new(),
            card_id: "c2".into(),
            expires_at: 1 << 50,
        })
        .unwrap();
    let trigger = Trigger {
        id: "verify-heads".into(),
        bot: "verifier".into(),
        project: "p1".into(),
        kind: TriggerKind::Manual,
        recipe: VERIFY_HEADS_RECIPE.into(),
        active_hours: None,
        overlap: Overlap::Skip,
        catch_up: CatchUp::Merge,
        budget_share: 0,
        on: true,
        since: 0,
    };
    j.w.store.add_trigger(&trigger).unwrap();
    let switches = Arc::new(Switches::off());
    let dispatcher = Dispatcher::new(Parts {
        store: j.w.store.clone(),
        clock: j.w.clock.clone(),
        limits: j.w.daemon.clone(),
        recipes: Arc::new(Recipes::new().with(heads)),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(2 * JITTER_LOW_MS)),
        switches: switches.clone(),
        events: None,
    });
    switches.bots.set(true);
    let started = dispatcher.run_now("verifier", "p1", VERIFY_HEADS_RECIPE, None);
    assert!(started.is_err());
    let said = dispatcher.hold_of(&trigger).expect("held").1;
    assert_eq!(said, format!("{AGY_OUT} {NO_ACCOUNT} {OFF_CODEX}"));
    dispatcher.close();
}

#[test]
fn the_test_writer_passes_the_same_start_check_as_every_other_run() {
    let w = world();
    let folders = folders(&w.root);
    let work = w.root.join("writer");
    let writer = DelegateWriter::with_deps(folders, w.make.clone(), work, Some(claude_call()))
        .with_limits(w.daemon.clone());
    let tree = w.root.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    let write = || {
        let budget = std::time::Duration::from_secs(30);
        writer.write(&tree, "t1", "brief", budget, &CancelToken::new())
    };

    w.daemon.accounts(Vec::new());
    assert!(writer.enforced());
    let agy = "Antigravity: It can't write a test without running commands.";
    let said = format!("{NO_ACCOUNT} {OFF_CODEX} {agy}");
    assert_eq!(writer.held(), Some(said));
    assert_eq!(write(), Err(ReproError::Unavailable));
    assert!(w.claude.specs().is_empty());

    w.daemon.accounts(claude_accounts());
    w.claude.push(claude_reply("{}"));
    assert_eq!(writer.held(), None);
    assert_eq!(write(), Err(ReproError::Failed));
    assert_eq!(w.claude.specs().len(), 1);
}
