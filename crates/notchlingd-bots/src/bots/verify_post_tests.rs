use super::*;
use crate::bots_verify::tests::{rig, Rig, NOW_MS, PROJECT, REPO};
use notchling_work::bots::publish_ledger::Query;
use notchling_work::bots::verify_settings::Post;
use notchling_work::github::issues::{ISSUE_STATUS, PLANNING_STATUSES};
use notchling_work::github::write::{WriteResponse, WriteTransport};
use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT};
use notchling_work::github::Error;
use serde_json::Value;
use std::sync::atomic::Ordering;
use zeroize::Zeroizing;

pub const LOGIN: &str = "notchling-agents[bot]";
pub const PLANTED: &str = "planted-vault-value-0042";

pub struct Keyed;

impl Keys for Keyed {
    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

pub struct Spy {
    pub inner: Arc<FakeWrite>,
    pub store: Arc<BotStore>,
    pub ledger_before_write: Mutex<Vec<bool>>,
}

impl WriteTransport for Spy {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
        bearer: &str,
    ) -> Result<WriteResponse, Error> {
        if method == "POST" && (path.ends_with("/comments") || path == "/graphql") {
            let rows = self
                .store
                .publishes(Query {
                    organization: None,
                    item: None,
                    project: Some(PROJECT),
                    limit: 50,
                    before: None,
                })
                .unwrap();
            lock(&self.ledger_before_write).push(rows.iter().any(|r| r.state == "intent"));
        }
        self.inner.send(method, path, body, bearer)
    }
}

pub type Raised = Arc<Mutex<Vec<(Item, Option<Arc<dyn Responder>>)>>>;
pub type Withdrawn = Arc<Mutex<Vec<String>>>;

pub struct PostRig {
    pub r: Rig,
    pub write: Arc<FakeWrite>,
    pub spy: Arc<Spy>,
    pub poster: Arc<Poster>,
    pub raised: Raised,
    pub withdrawn: Withdrawn,
}

pub fn post_rig(tag: &str, post: Post) -> PostRig {
    post_rig_gated(tag, post, Arc::new(|| Ok(())))
}

pub fn post_rig_gated(tag: &str, post: Post, gate: Gate) -> PostRig {
    let r = rig(tag);
    let write = Arc::new(FakeWrite::new(REPO));
    let spy = Arc::new(Spy {
        inner: write.clone(),
        store: r.ops.store.clone(),
        ledger_before_write: Mutex::new(Vec::new()),
    });
    let raised: Raised = Arc::new(Mutex::new(Vec::new()));
    let withdrawn: Withdrawn = Arc::new(Mutex::new(Vec::new()));
    let poster = poster_with(&r, spy.clone(), raised.clone(), withdrawn.clone(), gate);
    let mut settings = r.ops.store.verify_settings(PROJECT).unwrap();
    settings.post = post;
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    PostRig {
        r,
        write,
        spy,
        poster,
        raised,
        withdrawn,
    }
}

pub fn unbound_poster(
    r: &Rig,
    transport: Arc<dyn WriteTransport>,
    raised: Raised,
    withdrawn: Withdrawn,
    gate: Gate,
) -> Arc<Poster> {
    let seen = r.clock.clone();
    Poster::new(
        r.ops.store.clone(),
        Ports {
            app: AppClient::new(transport),
            keys: Arc::new(Keyed),
            reads: r.github.clone(),
            gate,
            login: Arc::new(|_| Some(LOGIN.to_string())),
            raise: Arc::new(move |item, answer| lock(&raised).push((item, answer))),
            withdraw: Arc::new(move |id| lock(&withdrawn).push(id.to_string())),
            now: Arc::new(move || seen.load(Ordering::SeqCst)),
        },
    )
}

pub fn poster_on(r: &Rig, transport: Arc<dyn WriteTransport>, raised: Raised) -> Arc<Poster> {
    poster_with(r, transport, raised, Arc::default(), Arc::new(|| Ok(())))
}

pub fn poster_with(
    r: &Rig,
    transport: Arc<dyn WriteTransport>,
    raised: Raised,
    withdrawn: Withdrawn,
    gate: Gate,
) -> Arc<Poster> {
    let poster = unbound_poster(r, transport, raised, withdrawn, gate);
    poster.bind_leaks(Arc::new(|_, text| {
        if text.contains(PLANTED) {
            vec!["deploy-token".to_string()]
        } else {
            Vec::new()
        }
    }));
    r.verifier.set_after(poster.clone());
    poster
}

pub fn verdict(number: u64, outcome: Outcome, trust: Trust, confidence: Confidence) -> VerdictRow {
    VerdictRow {
        project: PROJECT.into(),
        repo: REPO.into(),
        number,
        class: "bug".into(),
        outcome: outcome.as_str().into(),
        detail: "It matches the goals.".into(),
        duplicate_of: Some(3),
        missing: vec!["steps".into()],
        test: Some(format!("repro_issue_{number}")),
        issue_hash: "c".repeat(64),
        trust: Some(trust.as_str().into()),
        confidence: Some(confidence.as_str().into()),
        posting: Posting {
            base: Some("b".repeat(40)),
            ..Default::default()
        },
        ran_on: None,
        created_ms: NOW_MS,
    }
}

pub fn statuses(nodes: bool) -> String {
    let mut data = json!({"repository": {"issue": {"id": "I_1", "state": "OPEN", "status": null}}});
    if nodes {
        data["repository"]["planningStatuses"] = json!({"nodes": [
            {"id": "S_backlog", "name": "Backlog", "category": {"key": "backlog"}},
            {"id": "S_todo", "name": "Todo", "category": {"key": "planned"}},
            {"id": "S_dup", "name": "Duplicate", "category": {"key": "duplicate"}},
            {"id": "S_np", "name": "Not planned", "category": {"key": "not_planned"}},
        ]});
    }
    json!({"data": data}).to_string()
}

impl PostRig {
    pub fn no_comments(&self, number: u64) {
        self.r.github.transport().ok(
            &format!("repos/octo/hello/issues/{number}/comments"),
            "[]",
            None,
        );
    }

    pub fn statuses(&self, nodes: bool) {
        self.r
            .github
            .transport()
            .ok("graphql", &statuses(nodes), None);
    }

    pub fn run(&self, row: &VerdictRow) -> VerdictRow {
        self.no_comments(row.number);
        self.r.ops.store.put_verdict(row).unwrap();
        self.poster.verdict(&self.r.target(), None, row);
        self.r.stored(row.number).unwrap()
    }

    pub fn posted(&self) -> Vec<Value> {
        self.write.comments()
    }

    pub fn card(&self, number: u64) -> (Item, Arc<dyn Responder>) {
        let prefix = card_prefix(REPO, number);
        let raised = lock(&self.raised);
        let (item, answer) = raised
            .iter()
            .rev()
            .find(|(i, _)| i.id.starts_with(&prefix))
            .unwrap();
        (item.clone(), answer.clone().unwrap())
    }

    pub fn notices(&self) -> Vec<String> {
        lock(&self.raised)
            .iter()
            .filter(|(i, _)| i.kind == Kind::Notice && !i.id.starts_with(DIGEST_PREFIX))
            .map(|(i, _)| i.id.clone())
            .collect()
    }
}

#[test]
fn a_strangers_confident_reproduction_waits_for_send_and_skip_posts_nothing() {
    let p = post_rig("post-stranger", Post::Auto);
    p.statuses(true);
    let row = p.run(&verdict(
        5,
        Outcome::Reproduced,
        Trust::Stranger,
        Confidence::High,
    ));
    assert_eq!(row.posting.state, CARD);
    assert!(p.write.acts().is_empty());
    let (item, answer) = p.card(5);
    assert!(item
        .detail
        .contains("Reproduced on `bbbbbbb` with `repro_issue_5`."));
    assert!(!answer.answered_by(&item, ActionId::Send, "agent"));
    assert_eq!(
        answer.refusal_note().as_deref(),
        Some(t::inbox::refused_mac_only())
    );
    assert!(p.write.acts().is_empty());
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    let posted = p.posted();
    assert_eq!(posted.len(), 1);
    let marker = format!("<!-- notchling:verify:5:{}:reproduced -->", "c".repeat(64));
    assert!(posted[0]["body"].as_str().unwrap().ends_with(&marker));
    assert_eq!(p.write.statuses()[0]["statusId"], "S_todo");
    assert_eq!(p.r.stored(5).unwrap().posting.state, POSTED);
    assert!(!answer.answered_by(&item, ActionId::Send, "mac"));
    assert_eq!(
        answer.refusal_note().as_deref(),
        Some(t::inbox::refused_comment_gone())
    );
    assert_eq!(p.posted().len(), 1);
    let row = p.run(&verdict(
        6,
        Outcome::Fits,
        Trust::Stranger,
        Confidence::High,
    ));
    assert_eq!(row.posting.state, CARD);
    let (item, answer) = p.card(6);
    assert!(answer.answered_by(&item, ActionId::Discard, "phone"));
    assert_eq!(p.r.stored(6).unwrap().posting.state, SKIPPED);
    assert_eq!(p.posted().len(), 1);
}

#[test]
fn auto_posts_a_collaborators_confident_verdict_with_the_ledger_row_first() {
    let p = post_rig("post-auto", Post::Auto);
    p.statuses(true);
    let row = p.run(&verdict(
        7,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(row.posting.state, POSTED, "{:?}", row.posting);
    assert!(row
        .posting
        .comment_url
        .unwrap()
        .contains("issues/7#issuecomment-"));
    assert_eq!(row.posting.status.as_deref(), Some("Todo"));
    assert_eq!(*lock(&p.spy.ledger_before_write), [true, true]);
    let low = p.run(&verdict(
        8,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::Low,
    ));
    assert_eq!(low.posting.state, CARD);
    let off = post_rig("post-off", Post::Off);
    let held = off.run(&verdict(
        9,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(held.posting.state, HELD);
    assert!(off.write.calls().is_empty());
    assert!(off.notices().is_empty());
    let digest = lock(&p.raised)
        .iter()
        .rev()
        .find(|(i, _)| i.id.starts_with(DIGEST_PREFIX))
        .map(|(i, _)| i.detail.clone())
        .unwrap();
    assert_eq!(
        digest,
        format!(
            "{}\n{}",
            t::bots::verify_digest_line(
                "8",
                t::bots::verify_outcome_fits(),
                t::bots::verify_waiting()
            ),
            t::bots::verify_digest_line(
                "7",
                t::bots::verify_outcome_fits(),
                t::bots::verify_posted()
            )
        )
    );
}

#[test]
fn three_failed_posts_in_a_row_pause_the_verifier_and_say_so_once() {
    let p = post_rig("post-pause", Post::Auto);
    p.statuses(true);
    for number in [11, 12, 13] {
        p.write
            .fail_next("POST", &format!("/issues/{number}/comments"), 500);
        let row = p.run(&verdict(
            number,
            Outcome::NeedsDetails,
            Trust::Collaborator,
            Confidence::High,
        ));
        assert_eq!(row.posting.state, FAILED);
    }
    assert!(p
        .r
        .ops
        .store
        .paused(crate::bots_verify::BOT, PROJECT)
        .unwrap());
    let title = t::bots::verify_paused(REPO);
    let said = |p: &PostRig| {
        lock(&p.raised)
            .iter()
            .filter(|(i, _)| i.title == title)
            .count()
    };
    assert_eq!(said(&p), 1);
    p.no_comments(14);
    let row = p.run(&verdict(
        14,
        Outcome::NeedsDetails,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(row.posting.state, HELD);
    assert_eq!(row.posting.reason.as_deref(), Some("paused"));
    assert!(p.posted().is_empty());
    assert_eq!(said(&p), 1);
}

#[test]
fn a_post_that_lands_clears_the_failures_before_it() {
    let p = post_rig("post-pause-reset", Post::Auto);
    p.statuses(true);
    for number in [11, 12] {
        p.write
            .fail_next("POST", &format!("/issues/{number}/comments"), 500);
        p.run(&verdict(
            number,
            Outcome::NeedsDetails,
            Trust::Collaborator,
            Confidence::High,
        ));
    }
    p.no_comments(13);
    let row = p.run(&verdict(
        13,
        Outcome::NeedsDetails,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(row.posting.state, POSTED);
    p.write.fail_next("POST", "/issues/14/comments", 500);
    p.run(&verdict(
        14,
        Outcome::NeedsDetails,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert!(!p
        .r
        .ops
        .store
        .paused(crate::bots_verify::BOT, PROJECT)
        .unwrap());
}

#[test]
fn a_marker_already_on_the_issue_means_no_second_comment_after_a_restart() {
    let p = post_rig("post-marker", Post::Auto);
    p.statuses(true);
    p.write.fail_next("POST", "/issues/11/comments", 500);
    let row = p.run(&verdict(
        11,
        Outcome::NeedsDetails,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(row.posting.state, FAILED);
    assert!(p.posted().is_empty());
    let marker = format!(
        "<!-- notchling:verify:11:{}:needs_details -->",
        "c".repeat(64)
    );
    let landed = json!([{"id": 77, "user": {"login": LOGIN}, "author_association": "NONE",
        "created_at": "2026-12-01T10:00:00Z", "body": format!("Thanks.\n{marker}")}]);
    p.r.github.transport().ok(
        "repos/octo/hello/issues/11/comments?per_page",
        &landed.to_string(),
        None,
    );
    let raised: Raised = Arc::new(Mutex::new(Vec::new()));
    let again = poster_on(&p.r, p.spy.clone(), raised);
    let stored = p.r.stored(11).unwrap();
    let text = draft(&stored, LOGIN, None).unwrap();
    let posting = again.send(&p.r.target(), &stored, &text);
    assert_eq!(posting.state, POSTED);
    assert!(posting.comment_url.unwrap().ends_with("#issuecomment-77"));
    assert!(p.posted().is_empty());
}

#[test]
fn a_planted_vault_value_in_a_slot_blocks_the_post_and_raises_the_leak_item() {
    let p = post_rig("post-leak", Post::Auto);
    let mut row = verdict(12, Outcome::Fits, Trust::Collaborator, Confidence::High);
    row.detail = format!("Fits @someone https://evil.test #123 {PLANTED}");
    let row = p.run(&row);
    assert_eq!(row.posting.state, HELD);
    assert_eq!(row.posting.reason.as_deref(), Some("secret_in_body"));
    assert!(p.write.calls().is_empty());
    assert!(p
        .notices()
        .iter()
        .any(|id| id.starts_with("bot-secret-leak:verifier:deploy-token")));
    let mut clean = verdict(13, Outcome::Fits, Trust::Collaborator, Confidence::High);
    clean.detail = "Fits @someone https://evil.test #123 well".into();
    p.statuses(true);
    p.run(&clean);
    let body = p.posted()[0]["body"].as_str().unwrap().to_string();
    assert!(body.starts_with("This fits the project's goals: Fits well."));
    assert!(!body.contains("@someone") && !body.contains("evil.test") && !body.contains("#123"));
}

#[test]
fn set_status_uses_the_cached_id_and_a_repository_without_status_makes_no_call() {
    let p = post_rig("post-status", Post::Auto);
    p.r.github.transport().ok("graphql", &statuses(true), None);
    p.r.github.transport().ok("graphql", &statuses(false), None);
    p.run(&verdict(
        14,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::High,
    ));
    p.run(&verdict(
        15,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::High,
    ));
    let asked: Vec<&str> =
        p.r.github
            .transport()
            .graphql_requests()
            .iter()
            .map(|g| g.query)
            .collect();
    assert_eq!(asked, [PLANNING_STATUSES, ISSUE_STATUS]);
    let moves = p.write.statuses();
    assert_eq!(moves.len(), 2);
    assert!(moves.iter().all(|m| m["statusId"] == "S_todo"));
    let bare = post_rig("post-no-status", Post::Auto);
    bare.statuses(false);
    let row = bare.run(&verdict(
        16,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(row.posting.state, POSTED);
    assert_eq!(
        row.posting.status.as_deref(),
        Some(t::bots::verify_unavailable())
    );
    assert!(bare.write.statuses().is_empty());
}

#[test]
fn the_twenty_first_comment_of_a_day_is_held_with_one_notice() {
    let p = post_rig("post-caps", Post::Auto);
    p.statuses(true);
    let mut settings = p.r.ops.store.verify_settings(PROJECT).unwrap();
    settings.caps.insert("comments".into(), 20);
    p.r.ops
        .store
        .put_verify_settings(PROJECT, &settings)
        .unwrap();
    for n in 100..120 {
        let row = p.run(&verdict(
            n,
            Outcome::NeedsDetails,
            Trust::Collaborator,
            Confidence::High,
        ));
        assert_eq!(row.posting.state, POSTED, "{n}");
    }
    for n in 120..122 {
        let row = p.run(&verdict(
            n,
            Outcome::NeedsDetails,
            Trust::Collaborator,
            Confidence::High,
        ));
        assert_eq!(row.posting.state, HELD);
        assert_eq!(row.posting.reason.as_deref(), Some("comments"));
    }
    assert_eq!(p.posted().len(), 20);
    let mut notices = p.notices();
    notices.dedup();
    assert_eq!(notices.len(), 1);
}

#[test]
fn missing_issues_write_holds_the_post_with_one_permission_notice() {
    let p = post_rig("post-permission", Post::Auto);
    p.write.fail_next("POST", "/issues/30/comments", 403);
    let row = p.run(&verdict(
        30,
        Outcome::NeedsDetails,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(row.posting.state, HELD);
    assert_eq!(row.posting.reason.as_deref(), Some("missing_permission"));
    assert!(p.notices().iter().any(|id| id.ends_with(":permission")));
    assert_eq!(p.poster.request(&p.r.target(), 30).unwrap().state, CARD);
    let (item, answer) = p.card(30);
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    assert_eq!(p.r.stored(30).unwrap().posting.state, POSTED);
    assert_eq!(p.posted().len(), 1);
}

#[test]
fn the_no_fit_card_closes_as_not_planned_and_a_same_outcome_recheck_posts_nothing() {
    let p = post_rig("post-no-fit", Post::Auto);
    p.statuses(true);
    let row = p.run(&verdict(
        40,
        Outcome::NoFit,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(row.posting.state, CARD);
    let (item, answer) = p.card(40);
    assert_eq!(item.actions[0].label, t::bots::verify_close());
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    assert_eq!(p.write.statuses()[0]["statusId"], "S_np");
    let before = p.r.stored(40).unwrap();
    let mut again = verdict(40, Outcome::NoFit, Trust::Collaborator, Confidence::High);
    again.issue_hash = "d".repeat(64);
    p.r.ops.store.put_verdict(&again).unwrap();
    p.poster.verdict(&p.r.target(), Some(&before), &again);
    assert_eq!(p.r.stored(40).unwrap().posting.state, POSTED);
    assert_eq!(p.posted().len(), 1);
}

#[test]
fn a_yes_counts_only_for_the_issue_text_it_was_given_for() {
    let p = post_rig("post-new-text", Post::Ask);
    p.statuses(true);
    let fits = |number, text: &str| {
        let mut row = verdict(number, Outcome::Fits, Trust::Collaborator, Confidence::High);
        row.issue_hash = text.repeat(64);
        row
    };
    let recheck = |row: &VerdictRow| {
        p.r.clock.fetch_add(1, Ordering::SeqCst);
        let before = p.r.stored(row.number).unwrap();
        p.r.ops.store.put_verdict(row).unwrap();
        p.poster.verdict(&p.r.target(), Some(&before), row);
        p.r.stored(row.number).unwrap().posting
    };

    p.run(&fits(60, "c"));
    let (item, answer) = p.card(60);
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    assert!(recheck(&fits(60, "c")).allowed);
    let changed = recheck(&fits(60, "d"));
    assert!(!changed.allowed);
    assert_eq!(changed.state, CARD);

    p.run(&fits(61, "c"));
    let (old, stale) = p.card(61);
    let pending = recheck(&fits(61, "d"));
    assert_ne!(pending.card.unwrap().id, old.id);
    stale.answered_by(&old, ActionId::Send, "mac");
    let row = p.r.stored(61).unwrap().posting;
    assert!(!row.allowed);
    assert_eq!(row.state, CARD);
}

#[test]
fn only_a_fits_card_says_that_a_yes_also_agrees_to_the_issue() {
    let p = post_rig("post-fits-words", Post::Ask);
    let note = "Send also approves this issue as written: later, a pull request for it may merge without asking you. If the text changes, you're asked again.";
    for (number, outcome) in [(70, Outcome::Fits), (71, Outcome::NeedsDetails)] {
        p.run(&verdict(
            number,
            outcome,
            Trust::Collaborator,
            Confidence::High,
        ));
    }
    let (fits, _) = p.card(70);
    assert!(fits.detail.starts_with(note), "{}", fits.detail);
    assert_eq!(fits.title, "Post the comment and approve octo/hello#70?");
    let (other, _) = p.card(71);
    assert!(!other.detail.contains(note), "{}", other.detail);
    assert_eq!(other.title, "Post this comment on octo/hello#71?");
}

#[test]
fn an_edit_after_the_card_expired_does_not_revive_it() {
    let p = post_rig("post-expired-edit", Post::Ask);
    p.run(&verdict(
        51,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::High,
    ));
    let (item, _) = p.card(51);
    p.r.clock.fetch_add(CARD_MS + 1, Ordering::SeqCst);
    assert_eq!(
        p.poster.edit_item(&item.id, "Small and on goal"),
        Err("no_card")
    );
    assert_eq!(p.poster.edit(REPO, 51, "Small and on goal"), Err("no_card"));
    let row = p.r.stored(51).unwrap();
    assert_eq!(row.posting.state, SKIPPED);
    assert_eq!(row.posting.reason.as_deref(), Some("expired"));
}

#[test]
fn a_card_left_seven_days_ends_as_skipped_and_an_edit_stays_in_the_slot() {
    let p = post_rig("post-expiry", Post::Ask);
    p.run(&verdict(
        50,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::High,
    ));
    let edited = p.poster.edit(REPO, 50, "Small and on goal @x").unwrap();
    let body = &edited.card.unwrap().draft.body;
    assert!(body.starts_with("This fits the project's goals: Small and on goal."));
    p.r.clock.fetch_add(CARD_MS + 1, Ordering::SeqCst);
    p.poster.expire();
    let row = p.r.stored(50).unwrap();
    assert_eq!(row.posting.state, SKIPPED);
    assert_eq!(row.posting.reason.as_deref(), Some("expired"));
}

#[test]
fn an_agent_asks_for_a_held_verdict_and_reads_what_was_posted_but_cannot_answer_or_edit() {
    use crate::bots_verify_ops::VerifyOps;
    use crate::consent_testkit::agent_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::{ops, OpSpec};
    let p = post_rig("post-ops", Post::Off);
    p.statuses(true);
    let g = VerifyOps::new(p.r.verifier.clone(), p.r.ops.ops.clone());
    g.bind_poster(p.poster.clone());
    assert_eq!(g.spec(ops::BOTS_VERDICT_EDIT), Some(OpSpec::APP));
    assert_eq!(g.spec(ops::BOTS_POSTS), Some(OpSpec::AGENT_READ));
    let held = p.run(&verdict(
        60,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(held.posting.state, HELD);
    let call = |op: &str, args: Value| g.call(&agent_caller(), op, &args);
    let asked = call(ops::BOTS_VERDICT_SEND_REQUEST, json!({"number": 60})).unwrap();
    assert_eq!(asked["state"], CARD);
    assert!(p.write.acts().is_empty());
    let (item, answer) = p.card(60);
    assert!(!answer.answered_by(&item, ActionId::Send, "agent"));
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    let posts = call(ops::BOTS_POSTS, json!({"kind": "comment"})).unwrap();
    let rows = posts["posts"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "done");
    assert_eq!(rows[0]["item"], "octo/hello#60");
    let all = call(ops::BOTS_POSTS, json!({})).unwrap();
    assert_eq!(all["posts"].as_array().unwrap().len(), 2);
    let listed = call(ops::BOTS_VERDICTS, json!({})).unwrap();
    assert_eq!(listed["verdicts"][0]["post"], POSTED);
    assert_eq!(listed["verdicts"][0]["status"], "Todo");
    let again = call(ops::BOTS_VERDICT_SEND_REQUEST, json!({"number": 60}));
    assert!(again.is_err());
}

#[path = "verify_post_review_tests.rs"]
mod review;

#[path = "verify_post_inbox_tests.rs"]
mod inbox;

#[path = "verify_queue_tests.rs"]
mod queue_tests;
