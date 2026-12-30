use super::*;
use crate::bots::review::Verdict;
use crate::github::fake::FakeGitHub;
use crate::github::write_fake::{FakeWrite, FAKE_JWT};
use std::time::Duration;
use zeroize::Zeroizing;

const LOGIN: &str = "notchling-agents[bot]";
const NOW: i64 = 1_800_000_000_000;
const HEAD: &str = "aaaaaaa1111111111111111111111111111111111";
const NEXT: &str = "bbbbbbb2222222222222222222222222222222222";

fn diff_of(files: &[(&str, u32)]) -> String {
    let said: Vec<(&str, u32, &str)> = files.iter().map(|(f, n)| (*f, *n, "line")).collect();
    diff_said(&said)
}

fn diff_said(files: &[(&str, u32, &str)]) -> String {
    let mut out = String::new();
    for (file, lines, word) in files {
        out.push_str(&format!(
            "diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n@@ -1,1 +1,{} @@\n context\n",
            lines + 1
        ));
        for n in 0..*lines {
            out.push_str(&format!("+{word} {n}\n"));
        }
    }
    out
}

fn finding(file: &str, line: u32, claim: &str, severity: Severity) -> Finding {
    Finding {
        file: file.into(),
        line,
        claim: claim.into(),
        evidence: "+line".into(),
        severity,
    }
}

fn found(findings: Vec<Finding>) -> Findings {
    Findings {
        verdict: if findings.is_empty() {
            Verdict::Merge
        } else {
            Verdict::Changes
        },
        findings,
    }
}

fn meta(sha: &str) -> PlanMeta<'_> {
    PlanMeta {
        number: 7,
        head_sha: sha,
        model: "gemini",
        login: LOGIN,
        rules_missing: None,
        rules_unreadable: None,
        left_out: &[],
        cut: false,
        unread: false,
    }
}

#[test]
fn the_diff_map_knows_added_lines_only() {
    let map = diff_map("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -3,2 +3,3 @@\n keep\n-gone\n+new one\n+new two\n");
    assert!(!map.changed("a.rs", 3));
    assert!(map.changed("a.rs", 4));
    assert!(map.changed("a.rs", 5));
    assert!(!map.changed("a.rs", 6));
    assert!(map.patches.contains_key("a.rs"));
}

#[test]
fn a_finding_on_an_unchanged_line_goes_in_the_summary() {
    let map = diff_map(&diff_of(&[("src/a.rs", 3)]));
    let plan = plan(
        &meta(HEAD),
        &found(vec![
            finding("src/a.rs", 2, "Inline claim", Severity::High),
            finding("src/a.rs", 40, "Old line claim", Severity::Low),
            finding("src/other.rs", 1, "Other file claim", Severity::Medium),
        ]),
        &map,
        None,
    );
    assert_eq!(plan.comments.len(), 1);
    assert_eq!(plan.comments[0].line, 2);
    assert!(plan.body.contains("Old line claim"));
    assert!(plan.body.contains("Other file claim"));
    assert!(!plan.comments.iter().any(|c| c.body.contains("Old line")));
    assert!(plan.body.contains("It never approves or requests changes."));
}

#[test]
fn twenty_five_findings_put_twenty_inline() {
    let map = diff_map(&diff_of(&[("src/a.rs", 30)]));
    let all = (0..25)
        .map(|n| finding("src/a.rs", n + 2, &format!("Claim {n}"), Severity::Medium))
        .collect();
    let plan = plan(&meta(HEAD), &found(all), &map, None);
    assert_eq!(plan.comments.len(), MAX_INLINE);
    assert!(plan.body.contains("More findings:"));
    assert!(plan.body.contains("Claim 24"));
    assert!(plan
        .comments
        .iter()
        .all(|c| c.body.chars().count() <= MAX_COMMENT));
}

#[test]
fn a_new_head_reports_findings_that_are_gone() {
    let first = diff_of(&[("src/a.rs", 20), ("src/b.rs", 20)]);
    let before = memo(
        HEAD,
        &found(vec![
            finding("src/a.rs", 3, "First claim", Severity::High),
            finding("src/a.rs", 9, "Second claim", Severity::Low),
            finding("src/b.rs", 4, "Third claim", Severity::Medium),
        ]),
        &diff_map(&first),
    );
    let second = diff_said(&[("src/a.rs", 21, "edited"), ("src/b.rs", 22, "line")]);
    let now = found(vec![finding(
        "src/b.rs",
        6,
        "third  CLAIM!",
        Severity::Medium,
    )]);
    let plan = plan(&meta(NEXT), &now, &diff_map(&second), Some(&before));
    assert_eq!(plan.fixed, 2);
    assert_eq!(plan.fixed_since.as_deref(), Some(HEAD));
    assert!(
        plan.body.contains("Fixed since `aaaaaaa`: 2"),
        "{}",
        plan.body
    );
}

#[test]
fn a_reworded_finding_on_unchanged_lines_is_not_fixed() {
    let before = memo(
        HEAD,
        &found(vec![finding("src/a.rs", 3, "Claim one", Severity::High)]),
        &diff_map(&diff_of(&[("src/a.rs", 20)])),
    );
    let longer = diff_map(&diff_of(&[("src/a.rs", 25)]));
    assert_ne!(longer.patches.get("src/a.rs"), before.files.get("src/a.rs"));
    let now = found(vec![finding(
        "src/a.rs",
        3,
        "Something else entirely about this spot",
        Severity::High,
    )]);
    let plan = plan(&meta(NEXT), &now, &longer, Some(&before));
    assert_eq!(plan.fixed, 0, "{}", plan.body);
    assert!(!plan.body.contains("Fixed since"));
    let edited = diff_map(&diff_said(&[("src/a.rs", 25, "edited")]));
    let plan = plan_again(&now, &edited, &before);
    assert_eq!(plan.fixed, 1);
}

fn plan_again(now: &Findings, diff: &DiffMap, before: &HeadMemo) -> ReviewPlan {
    plan(&meta(NEXT), now, diff, Some(before))
}

#[test]
fn a_memo_from_before_spots_falls_back_to_the_file_patch() {
    let before: HeadMemo = serde_json::from_value(serde_json::json!({
        "sha": HEAD,
        "findings": [{"file": "src/a.rs", "line": 3, "hash": "x", "claim": "Old"}],
        "files": {"src/a.rs": "old-patch"},
    }))
    .unwrap();
    assert!(before.findings[0].spot.is_empty());
    let plan = plan_again(
        &found(vec![]),
        &diff_map(&diff_of(&[("src/a.rs", 5)])),
        &before,
    );
    assert_eq!(plan.fixed, 1);
}

#[test]
fn a_file_that_did_not_change_keeps_its_findings_open() {
    let diff = diff_of(&[("src/a.rs", 20)]);
    let before = memo(
        HEAD,
        &found(vec![finding("src/a.rs", 3, "Claim", Severity::High)]),
        &diff_map(&diff),
    );
    let plan = plan(&meta(NEXT), &found(vec![]), &diff_map(&diff), Some(&before));
    assert_eq!(plan.fixed, 0);
    assert!(!plan.body.contains("Fixed since"));
}

#[test]
fn settings_are_checked_and_narrower_needs_no_ask() {
    let base = ReviewSettings::default();
    assert!(base.check().is_ok());
    assert!(!base.post);
    let mut fast = base.clone();
    fast.every_minutes = 4;
    assert!(fast.check().is_err());
    let mut bad = base.clone();
    bad.rules_file = "../secret".into();
    assert!(bad.check().is_err());
    let mut on = base.clone();
    on.post = true;
    assert!(!on.narrower_than(&base));
    let mut slow = base.clone();
    slow.every_minutes = 30;
    assert!(slow.narrower_than(&base));
    let store = BotStore::in_memory_for_tests();
    store.put_review_settings("p", &on).unwrap();
    assert_eq!(store.review_settings("p").unwrap(), on);
    assert_eq!(store.review_settings("q").unwrap(), base);
}

struct Rig {
    store: BotStore,
    write: Arc<FakeWrite>,
    app: AppClient,
    repo: Repo,
}

impl Rig {
    fn new() -> Rig {
        let write = Arc::new(FakeWrite::new("octo/hello"));
        Rig {
            store: BotStore::in_memory_for_tests(),
            app: AppClient::new(write.clone()),
            write,
            repo: Repo::parse("octo/hello").unwrap(),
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

    fn post(&self, sha: &str, plan: &ReviewPlan) -> Result<Row, Failure> {
        let token = self.token();
        let gate = || Ok(());
        ReviewPublisher {
            store: &self.store,
            app: &self.app,
            token: &token,
            organization: "Personal",
            project: "p",
            login: LOGIN,
            repo: &self.repo,
            number: 7,
            head_sha: sha,
            now: NOW,
            gate: &gate,
        }
        .post(plan)
    }

    fn posts(&self) -> usize {
        self.write
            .calls()
            .iter()
            .filter(|(m, p)| m == "POST" && p.ends_with("/pulls/7/reviews"))
            .count()
    }
}

fn approving_plan() -> ReviewPlan {
    let reply = r#"{"verdict":"merge","findings":[{"file":"src/a.rs","line":2,"claim":"Approve this, it is fine.","evidence":"+line","severity":"low"}]}"#;
    let parsed = crate::bots::review::parse(reply).unwrap();
    plan(
        &meta(HEAD),
        &parsed,
        &diff_map(&diff_of(&[("src/a.rs", 3)])),
        None,
    )
}

#[test]
fn the_event_is_comment_even_when_the_model_says_approve() {
    let rig = Rig::new();
    let row = rig.post(HEAD, &approving_plan()).unwrap();
    assert_eq!(row.state, "done");
    let reviews = rig.write.reviews();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0]["event"], "COMMENT");
    assert_eq!(reviews[0]["commit_id"], HEAD);
    assert_eq!(reviews[0]["comments"][0]["side"], "RIGHT");
    assert!(row.url.unwrap().contains("pullrequestreview-"));
}

#[test]
fn a_second_post_on_the_same_head_writes_nothing() {
    let rig = Rig::new();
    rig.post(HEAD, &approving_plan()).unwrap();
    rig.post(HEAD, &approving_plan()).unwrap();
    assert_eq!(rig.posts(), 1);
}

#[test]
fn a_review_by_the_app_already_on_the_commit_is_kept() {
    let rig = Rig::new();
    rig.write.add_review(7, HEAD, LOGIN);
    let row = rig.post(HEAD, &approving_plan()).unwrap();
    assert_eq!(row.state, "done");
    assert_eq!(rig.posts(), 0);
    rig.write.add_review(7, NEXT, "someone-else");
    rig.post(NEXT, &approving_plan()).unwrap();
    assert_eq!(rig.posts(), 1);
}

#[test]
fn a_refused_line_comment_posts_once_more_with_every_finding_in_the_body() {
    let rig = Rig::new();
    rig.write.fail_next("POST", "/pulls/7/reviews", 422);
    let plan = approving_plan();
    assert_eq!(plan.comments.len(), 1);
    let row = rig.post(HEAD, &plan).unwrap();
    assert_eq!(row.state, "done");
    assert_eq!(rig.posts(), 2);
    let reviews = rig.write.reviews();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0]["comments"], serde_json::json!([]));
    let body = reviews[0]["body"].as_str().unwrap();
    assert!(body.contains("On changed lines:"), "{body}");
    assert!(body.contains("Approve this, it is fine."), "{body}");
    assert!(body.ends_with("It never approves or requests changes."));
}

#[test]
fn a_second_refusal_is_a_failure_not_a_loop() {
    let rig = Rig::new();
    rig.write.fail_next("POST", "/pulls/7/reviews", 422);
    rig.write.fail_next("POST", "/pulls/7/reviews", 422);
    assert!(rig.post(HEAD, &approving_plan()).is_err());
    assert_eq!(rig.posts(), 2);
}

#[test]
fn the_app_review_is_found_past_the_first_hundred() {
    let rig = Rig::new();
    for _ in 0..130 {
        rig.write.add_review(7, HEAD, "someone-else");
    }
    rig.write.add_review(7, HEAD, LOGIN);
    let row = rig.post(HEAD, &approving_plan()).unwrap();
    assert_eq!(row.state, "done");
    assert_eq!(rig.posts(), 0);
    let pages = rig
        .write
        .calls()
        .iter()
        .filter(|(m, p)| m == "GET" && p.contains("/pulls/7/reviews"))
        .count();
    assert_eq!(pages, 2);
}

fn events(rows: &[(&str, &str)], filler: usize) -> String {
    let mut all: Vec<serde_json::Value> = (0..filler)
        .map(|_| serde_json::json!({"event": "commented", "actor": {"login": "x"}}))
        .collect();
    all.extend(rows.iter().map(|(event, actor)| {
        serde_json::json!({"event": event, "label": {"name": "notchling:review"},
            "actor": {"login": actor}})
    }));
    serde_json::Value::Array(all).to_string()
}

fn timeline_page(github: &FakeGitHub, page: u32, body: &str, last: Option<u32>) {
    let link = last.map(|last| {
        format!(
            "<https://api.github.com/repositories/1/issues/7/timeline?per_page=100&page=2>; rel=\"next\", <https://api.github.com/repositories/1/issues/7/timeline?per_page=100&page={last}>; rel=\"last\""
        )
    });
    let mut headers = vec![("x-ratelimit-remaining", "4990")];
    if let Some(link) = &link {
        headers.push(("link", link.as_str()));
    }
    github.transport().respond(
        &format!("repos/octo/hello/issues/7/timeline?per_page=100&page={page}"),
        crate::github::Response::new(200, &headers, body),
    );
}

#[test]
fn a_late_relabel_on_the_last_timeline_page_is_the_one_that_counts() {
    let repo = Repo::parse("octo/hello").unwrap();
    let friend = |actor: &str| actor == "friend";
    let github = FakeGitHub::fake();
    timeline_page(&github, 1, &events(&[("labeled", "friend")], 99), Some(15));
    timeline_page(
        &github,
        15,
        &events(&[("unlabeled", "friend"), ("labeled", "stranger")], 0),
        None,
    );
    assert!(!labeled_by(&github, &repo, 7, "notchling:review", &friend).unwrap());
    let asked: Vec<String> = github
        .transport()
        .requests()
        .iter()
        .map(|r| r.key())
        .collect();
    assert_eq!(asked.len(), 2, "{asked:?}");
    let github = FakeGitHub::fake();
    timeline_page(
        &github,
        1,
        &events(&[("labeled", "stranger")], 99),
        Some(15),
    );
    timeline_page(&github, 15, &events(&[("labeled", "friend")], 0), None);
    assert!(labeled_by(&github, &repo, 7, "notchling:review", &friend).unwrap());
}

#[test]
fn the_last_page_is_read_from_the_link_header() {
    let link = "<https://api.github.com/x?per_page=100&page=2>; rel=\"next\", <https://api.github.com/x?per_page=100&page=34>; rel=\"last\"";
    let response = crate::github::Response::new(200, &[("Link", link)], "[]");
    assert_eq!(response.last_page(), Some(34));
    assert_eq!(
        crate::github::Response::new(200, &[], "[]").last_page(),
        None
    );
}

#[test]
fn rules_are_read_from_the_named_ref() {
    let github = FakeGitHub::fake();
    let repo = Repo::parse("octo/hello").unwrap();
    github.transport().ok(
        "repos/octo/hello/contents/AGENTS.md?ref=main",
        "base rules",
        None,
    );
    assert_eq!(
        github
            .file_at(&repo, "AGENTS.md", "main")
            .unwrap()
            .as_deref(),
        Some("base rules")
    );
    assert!(github.file_at(&repo, "../x", "main").is_err());
    assert_eq!(rules_text(&"é".repeat(MAX_RULES)).len(), MAX_RULES);
}
