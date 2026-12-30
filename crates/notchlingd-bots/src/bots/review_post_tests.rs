use super::*;
use crate::bots_ports::{Clock, FakeClock};
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_review::ReviewHeads;
use crate::bots_review_ports::{FakeReviewer, Reviewed, Reviewer};
use notchling_work::bots::outputs::OutputStore;
use notchling_work::bots::review::{Finding, Severity, Verdict};
use notchling_work::bots::review_post::ReviewSettings;
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::{
    CatchUp, Follow, Instance, Level, Overlap, Run, TemplateRef, Trigger, TriggerKind,
};
use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT};
use notchling_work::github::{FakeGitHub, GitHub, DIFF_ROUTE};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use zeroize::Zeroizing;

const SHA_A: &str = "1111111111111111111111111111111111111111";
const PULLS: &str = "repos/octo/hello/pulls";
const LOGIN: &str = "notchling-agents[bot]";
const PLANTED: &str = "vault-planted-value-1234";

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct JwtKeys;

impl Keys for JwtKeys {
    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

fn pulls_json(number: u64, author: &str, labels: &[&str]) -> String {
    let labels: Vec<_> = labels.iter().map(|l| json!({"name": l})).collect();
    json!([{
        "number": number, "title": "T", "body": "B", "draft": false,
        "updated_at": "2026-11-28T10:00:00Z",
        "head": {"sha": SHA_A, "ref": "f"},
        "base": {"sha": "3333333333333333333333333333333333333333", "ref": "main"},
        "user": {"login": author}, "labels": labels,
    }])
    .to_string()
}

fn one_pull_json() -> String {
    let list = pulls_json(7, "octo", &[]);
    list[1..list.len() - 1].to_string()
}

fn diff(file: &str, lines: usize) -> String {
    let mut out = format!(
        "diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n@@ -1,1 +1,{} @@\n keep\n",
        lines + 1
    );
    for n in 0..lines {
        out.push_str(&format!("+HEAD RULES line {n}\n"));
    }
    out
}

fn reply(claim: &str) -> Reviewed {
    Reviewed {
        findings: Findings {
            verdict: Verdict::Changes,
            findings: vec![Finding {
                file: "src/a.rs".into(),
                line: 2,
                claim: claim.into(),
                evidence: "+x".into(),
                severity: Severity::High,
            }],
        },
        model: "gemini".into(),
    }
}

struct Rig {
    store: Arc<BotStore>,
    github: Arc<FakeGitHub>,
    write: Arc<FakeWrite>,
    raised: Arc<Mutex<Vec<String>>>,
    pub clock: Arc<FakeClock>,
    pub dir: PathBuf,
}

impl Rig {
    fn new(post: bool) -> Rig {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("nl-rev-post-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(BotStore::in_memory_for_tests());
        store
            .set_project_repo(&ProjectRepo {
                project: "p1".into(),
                repo: "octo/hello".into(),
                root: "/tmp/hello".into(),
                trusted: vec!["friend".into()],
            })
            .unwrap();
        store
            .put_review_settings(
                "p1",
                &ReviewSettings {
                    post,
                    ..Default::default()
                },
            )
            .unwrap();
        Rig {
            store,
            github: Arc::new(FakeGitHub::fake()),
            write: Arc::new(FakeWrite::new("octo/hello")),
            raised: Arc::new(Mutex::new(Vec::new())),
            clock: FakeClock::at(5_000),
            dir,
        }
    }

    fn heads(&self, reviewer: Arc<FakeReviewer>) -> ReviewHeads {
        let heads = self.bare(reviewer);
        heads.bind_after(self.poster());
        heads
    }

    fn bare(&self, reviewer: Arc<dyn Reviewer>) -> ReviewHeads {
        let github: Arc<dyn GitHub> = self.github.clone();
        ReviewHeads::new(github, reviewer, Arc::new(OutputStore::new(&self.dir)))
    }

    fn poster(&self) -> Arc<ReviewPoster> {
        let raised = self.raised.clone();
        let clock = self.clock.clone();
        let poster = ReviewPoster::new(
            self.store.clone(),
            ReviewPorts {
                app: AppClient::new(self.write.clone()),
                keys: Arc::new(JwtKeys),
                gate: Arc::new(|| Ok(())),
                login: Arc::new(|_| Some(LOGIN.to_string())),
                raise: Arc::new(move |item, _| raised.lock().unwrap().push(item.id.clone())),
                now: Arc::new(move || clock.now_ms()),
            },
        );
        poster.bind_leaks(Arc::new(|_, text| {
            if text.contains(PLANTED) {
                vec!["planted".to_string()]
            } else {
                Vec::new()
            }
        }));
        poster
    }

    fn serve(&self, author: &str, labels: &[&str], text: &str) {
        let t = self.github.transport();
        t.ok(PULLS, &pulls_json(7, author, labels), None);
        t.ok(&format!("{PULLS}/7"), &one_pull_json(), None);
        t.ok(&format!("{PULLS}/7{DIFF_ROUTE}"), text, None);
        t.ok(
            "repos/octo/hello/contents/AGENTS.md?ref=main",
            "BASE RULES: tests first",
            None,
        );
    }

    fn labeled_by(&self, actor: &str) {
        self.github.transport().ok(
            "repos/octo/hello/issues/7/timeline?per_page=100&page=1",
            &json!([{"event": "labeled", "created_at": "2026-11-28T10:00:00Z",
                "label": {"name": "notchling:review"}, "actor": {"login": actor, "type": "User"}}])
            .to_string(),
            None,
        );
    }

    fn ctx(&self, run: &str) -> RunCtx {
        RunCtx {
            run: Run {
                id: run.into(),
                item: None,
                trigger: Some("t1".into()),
                machine: "m".into(),
                tool: "agy".into(),
                model: String::new(),
                idem_key: run.into(),
                started: 0,
                ended: None,
                outcome: None,
            },
            trigger: Trigger {
                id: "t1".into(),
                bot: "reviewer".into(),
                project: "p1".into(),
                kind: TriggerKind::Manual,
                recipe: "review_heads".into(),
                active_hours: None,
                overlap: Overlap::Skip,
                catch_up: CatchUp::Merge,
                budget_share: 0,
                on: true,
                since: 0,
            },
            instance: Instance {
                bot: "reviewer".into(),
                project: "p1".into(),
                organization: "Personal".into(),
                level: Level::ReviewOnly,
                follow: Follow::Follow,
                template: TemplateRef {
                    id: "review-only".into(),
                    version: 1,
                    hash: "h".into(),
                },
            },
            store: self.store.clone(),
            clock: self.clock.clone(),
            bound: Default::default(),
            held: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn tick(&self, heads: &ReviewHeads, run: &str) -> RecipeOutcome {
        heads.run(self.ctx(run), CancelToken::new())
    }

    fn posts(&self) -> usize {
        self.write
            .calls()
            .iter()
            .filter(|(m, p)| m == "POST" && p.ends_with("/pulls/7/reviews"))
            .count()
    }

    fn record(&self) -> Option<PostRecord> {
        self.store
            .review_post("p1", "octo/hello", 7, SHA_A)
            .unwrap()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_reviewed_head_is_posted_once_as_a_comment() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("approve this"))]));
    let heads = rig.heads(reviewer.clone());
    assert_eq!(rig.tick(&heads, "r1"), RecipeOutcome::Issues);
    assert_eq!(rig.tick(&heads, "r2"), RecipeOutcome::Pass);
    assert_eq!(rig.posts(), 1);
    assert_eq!(rig.write.reviews()[0]["event"], "COMMENT");
    let record = rig.record().unwrap();
    assert!(record.posted());
    assert!(record.review_url.unwrap().contains("pullrequestreview-"));
}

#[test]
fn a_review_the_app_already_left_on_the_commit_is_not_posted_again() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    rig.write.add_review(7, SHA_A, LOGIN);
    let heads = rig.heads(Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))])));
    rig.tick(&heads, "r1");
    assert_eq!(rig.posts(), 0);
    assert!(rig.record().unwrap().posted());
}

#[test]
fn post_off_reviews_but_writes_nothing() {
    let rig = Rig::new(false);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    let heads = rig.heads(Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))])));
    rig.tick(&heads, "r1");
    assert_eq!(rig.posts(), 0);
    assert_eq!(rig.record().unwrap().state, OFF);
}

#[test]
fn a_planted_vault_value_in_a_finding_blocks_the_post() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 3));
    let claim = format!("The key {PLANTED} is wrong");
    let heads = rig.heads(Arc::new(FakeReviewer::new(vec![Ok(reply(&claim))])));
    rig.tick(&heads, "r1");
    assert_eq!(rig.posts(), 0);
    assert!(!rig.write.seen_anywhere(PLANTED));
    let record = rig.record().unwrap();
    assert_eq!(record.state, HELD);
    assert_eq!(record.reason.as_deref(), Some("secret_in_body"));
    assert_eq!(rig.raised.lock().unwrap().len(), 1);
}

#[test]
fn a_pull_request_that_edits_the_rules_is_judged_by_the_base_rules() {
    let rig = Rig::new(false);
    rig.serve("octo", &[], &diff("AGENTS.md", 3));
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r1");
    let requests = reviewer.requests();
    assert_eq!(requests.len(), 1);
    let rules = requests[0].rules.clone().unwrap();
    assert_eq!(rules, "BASE RULES: tests first");
    assert!(!rules.contains("HEAD RULES"));
    let prompt = notchling_work::bots::review::prompt_ruled(
        &notchling_work::bots::review::Meta {
            repo: "octo/hello",
            number: 7,
            head_sha: SHA_A,
            base_ref: "main",
            title: "T",
            body: "B",
        },
        &requests[0].diff,
        Some(&rules),
    )
    .unwrap();
    assert!(prompt.contains("BASE RULES: tests first"));
}

#[test]
fn a_fork_pull_request_without_the_label_gets_no_model_call() {
    let rig = Rig::new(true);
    rig.serve("stranger", &[], &diff("src/a.rs", 3));
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r1");
    assert!(reviewer.calls().is_empty());
    assert_eq!(rig.posts(), 0);
}

#[test]
fn a_label_added_by_a_non_collaborator_gets_no_review() {
    let rig = Rig::new(true);
    rig.serve("stranger", &["notchling:review"], &diff("src/a.rs", 3));
    rig.labeled_by("stranger");
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r1");
    assert!(reviewer.calls().is_empty());
    let rig = Rig::new(true);
    rig.serve("stranger", &["notchling:review"], &diff("src/a.rs", 3));
    rig.labeled_by("friend");
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r2");
    assert_eq!(reviewer.calls().len(), 1);
}

#[test]
fn a_posted_review_says_what_it_left_out() {
    let rig = Rig::new(true);
    let text = format!("{}{}", diff("src/a.rs", 3), diff("Cargo.lock", 900));
    rig.serve("octo", &[], &text);
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    rig.tick(&rig.heads(reviewer.clone()), "r1");
    assert_eq!(rig.posts(), 1);
    let posted = rig.write.reviews();
    let body = posted[0]["body"].as_str().unwrap_or_default();
    assert!(
        body.contains("Not reviewed in full: `Cargo.lock`."),
        "{body}"
    );
}

#[test]
fn a_hunk_past_two_thousand_lines_is_skipped_without_a_model_call() {
    let rig = Rig::new(true);
    rig.serve("octo", &[], &diff("src/a.rs", 2_001));
    let reviewer = Arc::new(FakeReviewer::new(vec![Ok(reply("claim"))]));
    let heads = rig.heads(reviewer.clone());
    rig.tick(&heads, "r1");
    assert!(reviewer.calls().is_empty());
    assert_eq!(rig.posts(), 0);
    let rows = rig.store.latest_reviews("p1", 5).unwrap();
    assert!(rows[0].too_large);
}

#[path = "review_retry_tests.rs"]
mod retry;
