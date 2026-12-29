use super::{
    waiting, HeadVerifier, VerifyHeads, Wait, FIRST_WAIT_MS, MAX_LINKED, MAX_PER_RUN, POLL_KEY,
};
use crate::bots_ports::FakeClock;
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_review_ports::FakeDelegate;
use crate::bots_verify::head::HeadVerdict;
use crate::bots_verify::{FakeReproducer, Target, Verifier};
use notchling_engine::forge::{Conclusion, FakeForge, Forge, ForgeError};
use notchling_work::bots::review_state::{Poll, ProjectRepo};
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::issue_hash;
use notchling_work::bots::verify_pass::HeadPass;
use notchling_work::bots::verify_post::Posting;
use notchling_work::bots::{
    BotStore, CatchUp, Follow, Instance, Level, Overlap, Run, TemplateRef, Trigger, TriggerKind,
};
use notchling_work::delivery::config::BugRepro;
use notchling_work::github::{FakeGitHub, GitHub, Repo};
use std::path::Path;
use std::sync::{Arc, Mutex};

const SHA_A: &str = "1111111111111111111111111111111111111111";
const SHA_C: &str = "3333333333333333333333333333333333333333";
const PULLS: &str = "repos/octo/hello/pulls";
const RULES: &str = "repos/octo/hello/contents/.notchling/delivery.json";
const TEST_FILE: &str = "crates/a/src/lib_tests.rs";

fn diff_of(path: &str) -> String {
    format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n+x\n")
}

struct Seen<'a> {
    pulls: String,
    etag: &'a str,
    linked: &'a [u64],
    issues: &'a [(u64, &'a [&'a str])],
    changed: &'a str,
    rules: Option<&'a str>,
}

fn github_with(seen: &Seen<'_>) -> Arc<FakeGitHub> {
    let github = Arc::new(FakeGitHub::fake());
    let fake = github.transport();
    fake.ok(PULLS, &seen.pulls, Some(seen.etag));
    fake.ok("graphql", &closing_json(seen.linked), None);
    fake.ok(
        "repos/octo/hello/pulls/7@diff",
        &diff_of(seen.changed),
        None,
    );
    fake.ok("repos/octo/hello/pulls/7", &one_pull(7, SHA_A), None);
    match seen.rules {
        Some(text) => fake.ok(RULES, text, None),
        None => fake.status(RULES, 404, &[]),
    };
    for (number, labels) in seen.issues {
        let route = format!("repos/octo/hello/issues/{number}");
        fake.ok(&route, &issue_json(*number, labels), None);
    }
    github
}

fn pulls_json(number: u64, sha: &str) -> String {
    format!(
        "[{{\"number\":{number},\"title\":\"T\",\"body\":\"B\",\"draft\":false,\"updated_at\":\"2026-12-18T10:00:00Z\",\"head\":{{\"sha\":\"{sha}\",\"ref\":\"f\"}},\"base\":{{\"sha\":\"{SHA_C}\",\"ref\":\"main\"}},\"user\":{{\"login\":\"octo\"}},\"labels\":[]}}]"
    )
}

fn one_pull(number: u64, sha: &str) -> String {
    let listed = pulls_json(number, sha);
    listed[1..listed.len() - 1].to_string()
}

fn closing_json(numbers: &[u64]) -> String {
    let nodes: Vec<String> = numbers
        .iter()
        .map(|n| format!("{{\"number\":{n},\"repository\":{{\"nameWithOwner\":\"octo/hello\"}}}}"))
        .collect();
    format!(
        "{{\"data\":{{\"repository\":{{\"pullRequest\":{{\"closingIssuesReferences\":{{\"nodes\":[{}]}}}}}}}}}}",
        nodes.join(",")
    )
}

fn issue_json(number: u64, labels: &[&str]) -> String {
    let labels: Vec<String> = labels
        .iter()
        .map(|l| format!("{{\"name\":\"{l}\"}}"))
        .collect();
    format!(
        "{{\"number\":{number},\"state\":\"open\",\"title\":\"I\",\"body\":\"B\",\"updated_at\":\"2026-12-18T10:00:00Z\",\"author_association\":\"MEMBER\",\"user\":{{\"login\":\"someone\"}},\"labels\":[{}]}}",
        labels.join(",")
    )
}

struct FakeVerifier {
    outcome: &'static str,
    calls: Mutex<Vec<u64>>,
}

impl FakeVerifier {
    fn new(outcome: &'static str) -> Arc<FakeVerifier> {
        Arc::new(FakeVerifier {
            outcome,
            calls: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> Vec<u64> {
        self.calls.lock().unwrap().clone()
    }
}

impl HeadVerifier for FakeVerifier {
    fn verify(&self, target: &Target, number: u64) -> HeadVerdict {
        self.calls.lock().unwrap().push(number);
        if self.outcome == "gone" {
            return HeadVerdict::Gone;
        }
        HeadVerdict::Row(Box::new(VerdictRow {
            project: target.project.clone(),
            repo: target.repo.full(),
            number,
            class: "bug".to_string(),
            outcome: self.outcome.to_string(),
            detail: String::new(),
            duplicate_of: None,
            missing: Vec::new(),
            test: None,
            issue_hash: String::new(),
            trust: None,
            confidence: None,
            posting: Posting::default(),
            ran_on: None,
            created_ms: 0,
        }))
    }
}

struct Rig {
    store: Arc<BotStore>,
    github: Arc<FakeGitHub>,
    forge: Arc<FakeForge>,
    pub clock: Arc<FakeClock>,
}

impl Rig {
    fn new(linked: &[u64], issue: u64, labels: &[&str]) -> Rig {
        let store = Arc::new(BotStore::in_memory_for_tests());
        let root = std::env::temp_dir().join("nl-verify-heads-no-folder");
        store
            .set_project_repo(&ProjectRepo {
                project: "p1".into(),
                repo: "octo/hello".into(),
                root: root.to_string_lossy().into_owned(),
                trusted: Vec::new(),
            })
            .unwrap();
        let github = github_with(&Seen {
            pulls: pulls_json(7, SHA_A),
            etag: "W/\"e1\"",
            linked,
            issues: &[(issue, labels)],
            changed: TEST_FILE,
            rules: None,
        });
        Rig {
            store,
            github,
            forge: Arc::new(FakeForge::new()),
            clock: FakeClock::at(1_000),
        }
    }

    fn recipe(&self, verifier: Option<Arc<FakeVerifier>>) -> VerifyHeads {
        let github: Arc<dyn GitHub> = self.github.clone();
        let forge: Arc<dyn Forge> = self.forge.clone();
        let recipe = VerifyHeads::new(github, Arc::new(|_: &Path| BugRepro::default()));
        if let Some(verifier) = verifier {
            recipe.bind(verifier, forge);
        }
        recipe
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
                bot: "verifier".into(),
                project: "p1".into(),
                kind: TriggerKind::Manual,
                recipe: "verify_heads".into(),
                active_hours: None,
                overlap: Overlap::Skip,
                catch_up: CatchUp::Merge,
                budget_share: 0,
                on: true,
                since: 0,
            },
            instance: Instance {
                bot: "verifier".into(),
                project: "p1".into(),
                organization: "Personal".into(),
                level: Level::ReviewOnly,
                follow: Follow::Follow,
                template: TemplateRef {
                    id: "maintainer".into(),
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

    fn pass_of(&self, head: &str) -> Option<HeadPass> {
        self.store.head_pass("octo/hello", 7, head).unwrap()
    }

    fn tick(&self, recipe: &VerifyHeads, run: &str) -> RecipeOutcome {
        recipe.run(self.ctx(run), CancelToken::new())
    }
}

#[test]
fn one_head_is_verified_once_per_sha() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    let verifier = FakeVerifier::new("reproduced");
    let recipe = rig.recipe(Some(verifier.clone()));
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(verifier.calls(), vec![42]);
    let runs = rig.forge.check_runs();
    assert_eq!(runs.len(), 1);
    let (repo, run) = &runs[0];
    assert_eq!(repo, "octo/hello");
    assert_eq!(run.name, "repro");
    assert_eq!(run.head_sha, SHA_A);
    assert_eq!(run.conclusion, Conclusion::Success);
    assert!(run.summary.contains("r1"));
    assert_eq!(run.details_url, "https://github.com/octo/hello/issues/42");
    let state = rig.store.poll(POLL_KEY, "p1").unwrap().state;
    assert!(state.contains(SHA_A));
}

#[test]
fn a_bug_that_is_not_reproduced_fails_the_repro_check() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    let recipe = rig.recipe(Some(FakeVerifier::new("not_reproduced")));
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    let runs = rig.forge.check_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].1.conclusion, Conclusion::Failure);
}

#[test]
fn a_pull_whose_issue_is_not_a_bug_is_verified_and_passes_the_repro_check() {
    let rig = Rig::new(&[43], 43, &["enhancement"]);
    let verifier = FakeVerifier::new("fits");
    let recipe = rig.recipe(Some(verifier.clone()));
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(verifier.calls(), vec![43]);
    let runs = rig.forge.check_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].1.conclusion, Conclusion::Success);
    assert_eq!(runs[0].1.title, "No linked bug issue");
}

#[test]
fn a_pull_with_no_linked_issue_still_gets_a_passing_repro_check() {
    let rig = Rig::new(&[], 42, &["bug"]);
    let verifier = FakeVerifier::new("reproduced");
    let recipe = rig.recipe(Some(verifier.clone()));
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert!(verifier.calls().is_empty());
    let runs = rig.forge.check_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].1.name, "repro");
    assert_eq!(runs[0].1.head_sha, SHA_A);
    assert_eq!(runs[0].1.conclusion, Conclusion::Success);
    assert!(runs[0].1.summary.contains("No linked issue"));
}

#[test]
fn a_refused_check_keeps_the_pass_and_stops_posting_for_a_while() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    rig.forge
        .fail("post_check_run", SHA_A, ForgeError::denied("no_app"));
    let verifier = FakeVerifier::new("reproduced");
    let recipe = rig.recipe(Some(verifier.clone()));
    for run in ["r1", "r2"] {
        rig.store.start_run(&rig.ctx(run).run).unwrap();
        assert_eq!(rig.tick(&recipe, run), RecipeOutcome::Pass);
    }
    assert_eq!(verifier.calls(), vec![42]);
    assert!(rig.pass_of(SHA_A).is_some_and(|row| row.passed));
    assert!(rig
        .store
        .poll(POLL_KEY, "p1")
        .unwrap()
        .state
        .contains(SHA_A));
    assert_eq!(rig.forge.calls().len(), 1);
    let wait = Wait::read(&rig.store, "p1");
    assert_eq!(wait.fails, 1);
    assert_eq!(wait.until, 1_000 + FIRST_WAIT_MS);
    assert_eq!(waiting(&rig.store, "p1", 1_000).as_deref(), Some("no_app"));
    assert_eq!(waiting(&rig.store, "p1", wait.until), None);
    for run in ["r1", "r2"] {
        let note = rig.store.run_note(run).unwrap().expect("a note");
        assert!(note.contains("no_app"), "{note}");
        assert!(!note.contains(|c: char| c.is_ascii_digit()), "{note}");
    }
    let later = wait.after_failure("no_app", wait.until);
    assert_eq!(later.fails, 2);
    assert_eq!(later.until, wait.until + 2 * FIRST_WAIT_MS);
}

#[test]
fn a_refused_check_is_noted_without_addresses() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    rig.forge.fail(
        "post_check_run",
        SHA_A,
        ForgeError::denied("not carol.jones@private.example.com"),
    );
    let recipe = rig.recipe(Some(FakeVerifier::new("reproduced")));
    for run in ["r1", "r2"] {
        rig.store.start_run(&rig.ctx(run).run).unwrap();
        assert_eq!(rig.tick(&recipe, run), RecipeOutcome::Pass);
        let note = rig.store.run_note(run).unwrap().expect("a note");
        assert!(!note.contains("jones"), "{note}");
    }
}

#[test]
fn without_a_verifier_the_run_is_blocked() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    assert_eq!(rig.tick(&rig.recipe(None), "r1"), RecipeOutcome::Blocked);
    assert!(rig.forge.calls().is_empty());
}

#[test]
fn a_failed_verdict_posts_no_check_and_is_tried_again() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    let verifier = FakeVerifier::new("failed");
    let recipe = rig.recipe(Some(verifier.clone()));
    rig.tick(&recipe, "r1");
    rig.tick(&recipe, "r2");
    assert!(rig.forge.check_runs().is_empty());
    assert_eq!(verifier.calls(), vec![42, 42]);
    assert_eq!(Wait::read(&rig.store, "p1").fails, 0);
}

#[test]
fn a_check_that_fails_for_one_pull_skips_it_without_backing_off() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    rig.forge.fail(
        "post_check_run",
        SHA_A,
        ForgeError::unavailable("head moved"),
    );
    let verifier = FakeVerifier::new("reproduced");
    let recipe = rig.recipe(Some(verifier.clone()));
    assert_ne!(rig.tick(&recipe, "r1"), RecipeOutcome::Blocked);
    assert_eq!(Wait::read(&rig.store, "p1").fails, 0);
    assert_eq!(waiting(&rig.store, "p1", 1_000), None);
}

#[test]
fn a_pull_closing_more_bugs_than_checked_gets_a_neutral_check() {
    let linked: Vec<u64> = (40..40 + MAX_LINKED as u64 + 1).collect();
    let rig = Rig::new(&linked, 42, &["bug"]);
    let verifier = FakeVerifier::new("reproduced");
    let recipe = rig.recipe(Some(verifier.clone()));
    rig.tick(&recipe, "r1");
    assert!(verifier.calls().is_empty());
    let runs = rig.forge.check_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].1.conclusion, Conclusion::Neutral);
}

#[test]
fn a_bug_fix_passes_only_with_a_test_file_in_the_change() {
    for (path, passed) in [("crates/a/src/lib.rs", false), (TEST_FILE, true)] {
        let mut rig = Rig::new(&[42], 42, &["bug"]);
        rig.github = github_with(&Seen {
            pulls: pulls_json(7, SHA_A),
            etag: "W/\"e1\"",
            linked: &[42],
            issues: &[(42, &["bug"])],
            changed: path,
            rules: None,
        });
        let recipe = rig.recipe(Some(FakeVerifier::new("reproduced")));
        rig.tick(&recipe, "r1");
        let row = rig.pass_of(SHA_A).unwrap();
        assert_eq!(row.passed, passed, "{path}: {}", row.reason);
        assert_eq!(row.links, vec![42]);
        let runs = rig.forge.check_runs();
        let wanted = if passed {
            Conclusion::Success
        } else {
            Conclusion::Failure
        };
        assert_eq!(runs[0].1.conclusion, wanted);
    }
}

#[test]
fn a_change_that_links_no_bug_passes_and_says_so() {
    let rig = Rig::new(&[], 42, &["bug"]);
    rig.tick(&rig.recipe(Some(FakeVerifier::new("reproduced"))), "r1");
    let row = rig.pass_of(SHA_A).unwrap();
    assert!(row.passed);
    assert_eq!(row.reason, "no bug linked");
}

#[test]
fn a_reworded_description_is_checked_again_once_on_the_same_head() {
    let mut rig = Rig::new(&[42], 42, &["bug"]);
    let verifier = FakeVerifier::new("reproduced");
    rig.tick(&rig.recipe(Some(verifier.clone())), "r1");
    let before = rig.pass_of(SHA_A).unwrap();
    assert_eq!((before.links, before.bugs), (vec![42], vec![42]));
    for (run, etag) in [("r2", "W/\"e2\""), ("r3", "W/\"e3\"")] {
        rig.github = github_with(&Seen {
            pulls: pulls_json(7, SHA_A).replace("\"body\":\"B\"", "\"body\":\"Part of #43\""),
            etag,
            linked: &[42],
            issues: &[(42, &["bug"]), (43, &["bug"])],
            changed: TEST_FILE,
            rules: None,
        });
        rig.tick(&rig.recipe(Some(verifier.clone())), run);
        let after = rig.pass_of(SHA_A).unwrap();
        assert_eq!((after.links, after.bugs), (vec![42, 43], vec![42, 43]));
        assert_eq!(verifier.calls(), vec![42, 42, 43]);
    }
}

#[test]
fn the_rules_of_the_base_branch_say_what_a_test_is() {
    let text = crate::delivery_train::rig_tests::config_text(1);
    let mut own: serde_json::Value = serde_json::from_str(&text).unwrap();
    own["tiers"] = serde_json::json!({"tests": ["spec/**"]});
    let own = own.to_string();
    for (rules, passed) in [(None, false), (Some(own.as_str()), true)] {
        let mut rig = Rig::new(&[42], 42, &["bug"]);
        rig.github = github_with(&Seen {
            pulls: pulls_json(7, SHA_A),
            etag: "W/\"e1\"",
            linked: &[42],
            issues: &[(42, &["bug"])],
            changed: "spec/login.txt",
            rules,
        });
        rig.tick(&rig.recipe(Some(FakeVerifier::new("reproduced"))), "r1");
        let row = rig.pass_of(SHA_A).unwrap();
        assert_eq!(row.passed, passed, "{}", row.reason);
        let asked = rig.github.transport().requests();
        let rules = asked.iter().find(|r| r.key().starts_with(RULES)).unwrap();
        assert!(rules.key().contains("ref=main"), "{}", rules.key());
    }
}

#[test]
fn a_head_seen_before_passes_were_kept_is_checked_once() {
    let old = Rig::new(&[42], 42, &["bug"]);
    old.tick(&old.recipe(Some(FakeVerifier::new("reproduced"))), "r0");
    let state = old.store.poll(POLL_KEY, "p1").unwrap().state;
    assert!(state.contains(SHA_A));
    let rig = Rig::new(&[42], 42, &["bug"]);
    let seen = Poll { etag: None, state };
    rig.store.set_poll(POLL_KEY, "p1", &seen).unwrap();
    let verifier = FakeVerifier::new("reproduced");
    let recipe = rig.recipe(Some(verifier.clone()));
    rig.tick(&recipe, "r1");
    assert!(rig.pass_of(SHA_A).is_some_and(|row| row.passed));
    rig.store.set_poll(POLL_KEY, "p1", &seen).unwrap();
    rig.tick(&recipe, "r2");
    assert_eq!(verifier.calls(), vec![42]);
}

struct PickedVerifier(&'static str, &'static str);

impl HeadVerifier for PickedVerifier {
    fn verify(&self, _: &Target, _: u64) -> HeadVerdict {
        panic!("nothing is verified here")
    }

    fn tool(&self) -> Option<String> {
        Some(self.0.to_string())
    }

    fn pick(&self) -> Option<(String, String)> {
        Some((self.0.to_string(), self.1.to_string()))
    }
}

#[test]
fn the_verifier_is_checked_against_its_pick_as_a_delegated_job() {
    let rig = Rig::new(&[5], 5, &["bug"]);
    assert_eq!(rig.recipe(None).tool(), "none");
    for (tool, model) in [("claude", "claude-sonnet-4-6"), ("codex", "gpt-5")] {
        let recipe = rig.recipe(None);
        recipe.bind(Arc::new(PickedVerifier(tool, model)), rig.forge.clone());
        assert_eq!(recipe.tool(), tool);
        assert_eq!(recipe.target(), (tool.to_string(), model.to_string()));
        assert!(recipe.delegated());
    }
}

#[test]
fn the_passes_of_a_closed_pull_are_removed() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    rig.store
        .put_head_pass(&HeadPass {
            repo: "octo/hello".into(),
            pull: 3,
            head: SHA_C.into(),
            passed: true,
            reason: "no bug linked".into(),
            links: Vec::new(),
            bugs: Vec::new(),
            body: "hash".into(),
            created_ms: 1,
        })
        .unwrap();
    let recipe = rig.recipe(Some(FakeVerifier::new("reproduced")));
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    assert_eq!(rig.store.head_pass("octo/hello", 3, SHA_C).unwrap(), None);
    assert!(rig.pass_of(SHA_A).is_some());
}

fn pulls_of(numbers: std::ops::RangeInclusive<u64>) -> String {
    let each: Vec<String> = numbers
        .map(|n| pulls_json(n, SHA_A))
        .map(|one| one[1..one.len() - 1].to_string())
        .collect();
    format!("[{}]", each.join(","))
}

fn hello() -> Repo {
    Repo::parse("octo/hello").unwrap()
}

impl Rig {
    fn issue_is_now(&self, number: u64, body: &str) {
        let route = format!("repos/octo/hello/issues/{number}");
        self.github.transport().ok(&route, body, None);
        let _ = self.github.issue(&hello(), number, None);
    }

    fn links_are_now(&self, numbers: &[u64]) {
        self.github
            .transport()
            .ok("graphql", &closing_json(numbers), None);
        let _ = self.github.pull_closing(&hello(), 7);
    }
}

fn verdict_for(number: u64, outcome: &str, at: i64) -> VerdictRow {
    VerdictRow {
        project: "p1".into(),
        repo: "octo/hello".into(),
        number,
        class: "bug".into(),
        outcome: outcome.into(),
        detail: String::new(),
        duplicate_of: None,
        missing: Vec::new(),
        test: None,
        issue_hash: "c".repeat(64),
        trust: None,
        confidence: None,
        posting: Posting::default(),
        ran_on: None,
        created_ms: at,
    }
}

#[test]
fn a_diff_cut_before_any_test_fails_the_pass_once() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    let long = diff_of("crates/a/src/lib.rs") + &"+x\n".repeat(80_000);
    rig.github
        .transport()
        .ok("repos/octo/hello/pulls/7@diff", &long, None);
    let _ = rig.github.pull_diff(&hello(), 7, None);
    let verifier = FakeVerifier::new("reproduced");
    let recipe = rig.recipe(Some(verifier.clone()));
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass);
    let row = rig.pass_of(SHA_A).unwrap();
    assert!(!row.passed);
    assert_eq!(row.reason, "the change is too large to find a test");
    let runs = rig.forge.check_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].1.conclusion, Conclusion::Failure);
    assert_eq!(
        runs[0].1.title,
        "The change is too large to look for a test"
    );
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Pass);
    assert_eq!(verifier.calls(), vec![42]);
}

#[test]
fn heads_never_tried_go_before_heads_that_could_not_be_judged() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    let fake = rig.github.transport();
    fake.ok(PULLS, &pulls_of(1..=MAX_PER_RUN as u64 + 1), None);
    let _ = rig.github.open_pulls(&hello(), None);
    fake.status("repos/octo/hello/issues/42", 500, &[]);
    let _ = rig.github.issue(&hello(), 42, None);
    let recipe = rig.recipe(Some(FakeVerifier::new("reproduced")));
    let last = MAX_PER_RUN as u64 + 1;
    let pass = |n: u64| rig.store.head_pass("octo/hello", n, SHA_A).unwrap();
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Failed);
    let first = pass(1).unwrap();
    assert!(!first.passed);
    assert_eq!(first.reason, "the linked issues could not be read");
    assert_eq!(pass(last), None);
    rig.clock.advance(1_000);
    rig.tick(&recipe, "r2");
    assert!(pass(last).is_some());
}

#[test]
fn a_linked_closed_bug_without_a_verdict_is_not_no_linked_bug() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    let closed = issue_json(42, &["bug"]).replace("\"open\"", "\"closed\"");
    rig.issue_is_now(42, &closed);
    rig.tick(&rig.recipe(Some(FakeVerifier::new("gone"))), "r1");
    let row = rig.pass_of(SHA_A).unwrap();
    assert!(!row.passed);
    assert_eq!(row.reason, "a linked bug has no verdict");
    assert_eq!(row.bugs, vec![42]);
    let runs = rig.forge.check_runs();
    assert_eq!(runs[0].1.conclusion, Conclusion::Failure);
    assert_eq!(runs[0].1.title, "A linked bug has no verdict");
}

#[test]
fn a_new_verdict_for_a_linked_issue_makes_the_pass_again() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    rig.store
        .put_verdict(&verdict_for(42, "not_reproduced", 1))
        .unwrap();
    let before = FakeVerifier::new("not_reproduced");
    rig.tick(&rig.recipe(Some(before)), "r1");
    assert!(!rig.pass_of(SHA_A).unwrap().passed);
    rig.store
        .put_verdict(&verdict_for(42, "reproduced", 2))
        .unwrap();
    let after = FakeVerifier::new("reproduced");
    rig.tick(&rig.recipe(Some(after.clone())), "r2");
    rig.tick(&rig.recipe(Some(after.clone())), "r3");
    assert!(rig.pass_of(SHA_A).unwrap().passed);
    assert_eq!(after.calls(), vec![42]);
    let runs = rig.forge.check_runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].1.conclusion, Conclusion::Success);
}

#[test]
fn a_bug_label_or_a_link_added_later_makes_the_pass_again() {
    let rig = Rig::new(&[42], 42, &["enhancement"]);
    let verifier = FakeVerifier::new("not_reproduced");
    let recipe = rig.recipe(Some(verifier.clone()));
    rig.tick(&recipe, "r1");
    assert!(rig.pass_of(SHA_A).unwrap().passed);
    rig.issue_is_now(42, &issue_json(42, &["bug"]));
    rig.tick(&recipe, "r2");
    let labelled = rig.pass_of(SHA_A).unwrap();
    assert!(!labelled.passed);
    assert_eq!(labelled.bugs, vec![42]);
    rig.links_are_now(&[42, 43]);
    rig.issue_is_now(43, &issue_json(43, &["bug"]));
    rig.tick(&recipe, "r3");
    assert_eq!(rig.pass_of(SHA_A).unwrap().links, vec![42, 43]);
    assert_eq!(verifier.calls(), vec![42, 42, 42, 43]);
}

#[test]
fn a_redone_check_that_did_not_post_is_posted_the_next_time() {
    let rig = Rig::new(&[42], 42, &["enhancement"]);
    let recipe = rig.recipe(Some(FakeVerifier::new("not_reproduced")));
    rig.tick(&recipe, "r1");
    rig.issue_is_now(42, &issue_json(42, &["bug"]));
    rig.forge.fail(
        "post_check_run",
        SHA_A,
        ForgeError::unavailable("head moved"),
    );
    assert_eq!(rig.tick(&recipe, "r2"), RecipeOutcome::Failed);
    assert_eq!(rig.forge.calls().len(), 2);
    rig.tick(&recipe, "r3");
    assert_eq!(rig.forge.calls().len(), 3);
}

fn real_verifier(rig: &Rig) -> Arc<Verifier> {
    let github: Arc<dyn GitHub> = rig.github.clone();
    Verifier::new(
        rig.store.clone(),
        github,
        Arc::new(FakeDelegate::default()),
        Arc::new(FakeReproducer::default()),
        Arc::new(|job| job()),
        Arc::new(|| 1_000),
    )
}

#[test]
fn a_closed_bug_whose_verdict_failed_or_is_stale_leaves_the_queue_without_a_pass() {
    for (outcome, current) in [("failed", true), ("reproduced", false)] {
        let rig = Rig::new(&[42], 42, &["bug"]);
        let closed = issue_json(42, &["bug"]).replace("\"open\"", "\"closed\"");
        rig.issue_is_now(42, &closed);
        let mut row = verdict_for(42, outcome, 1);
        if current {
            let issue = rig
                .github
                .issue(&hello(), 42, None)
                .unwrap()
                .fresh()
                .unwrap();
            row.issue_hash = issue_hash(&issue.title_hash, &issue.body_hash);
        }
        rig.store.put_verdict(&row).unwrap();
        let github: Arc<dyn GitHub> = rig.github.clone();
        let recipe = VerifyHeads::new(github, Arc::new(|_: &Path| BugRepro::default()));
        recipe.bind(real_verifier(&rig), rig.forge.clone());
        assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Pass, "{outcome}");
        let pass = rig.pass_of(SHA_A).unwrap();
        assert!(!pass.passed, "{outcome}: {}", pass.reason);
        assert_eq!(pass.reason, "a linked bug has no verdict", "{outcome}");
    }
}

#[test]
fn a_head_that_moves_while_the_change_is_read_counts_as_unread() {
    let rig = Rig::new(&[42], 42, &["bug"]);
    rig.github
        .transport()
        .ok("repos/octo/hello/pulls/7", &one_pull(7, SHA_C), None);
    let _ = rig.github.pull(&hello(), 7, None);
    let recipe = rig.recipe(Some(FakeVerifier::new("reproduced")));
    assert_eq!(rig.tick(&recipe, "r1"), RecipeOutcome::Failed);
    let row = rig.pass_of(SHA_A).unwrap();
    assert!(!row.passed);
    assert_eq!(row.reason, "the change could not be read");
    assert!(rig.forge.check_runs().is_empty());
}

#[test]
fn a_linked_issue_github_does_not_find_fails_the_check_and_says_so() {
    for links in [&[43][..], &[42, 43][..]] {
        let rig = Rig::new(links, 42, &["bug"]);
        rig.github
            .transport()
            .status("repos/octo/hello/issues/43", 404, &[]);
        rig.tick(&rig.recipe(Some(FakeVerifier::new("reproduced"))), "r1");
        let row = rig.pass_of(SHA_A).unwrap();
        assert!(!row.passed, "{links:?}: {}", row.reason);
        assert_eq!(row.reason, "a linked issue was not found");
        let runs = rig.forge.check_runs();
        assert_eq!(runs[0].1.conclusion, Conclusion::Failure);
        assert_eq!(runs[0].1.title, "A linked issue was not found");
    }
}
