use super::{bot_row, config, pull, repo, run, wrote, NOW};
use crate::delivery_facts::{gate_facts, LiveStores, Runs, Standing, Stores};
use crate::delivery_ops::bot_checks::VERIFIER;
use notchling_engine::delegate::record::{self, Delegation, End, KeptReview};
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::issue_hash;
use notchling_work::bots::verify_pass::HeadPass;
use notchling_work::bots::verify_post::Posting;
use notchling_work::bots::BotStore;
use notchling_work::delivery::evidence::{missing, Facts, Item};
use notchling_work::delivery::train::checks::CheckState;
use notchling_work::delivery::train::gates::{Changes, Reserved};
use notchling_work::github::{Error, FakeGitHub, GitHub};
use std::sync::Arc;

fn closing(numbers: &[u64]) -> String {
    let nodes: Vec<String> = numbers
        .iter()
        .map(|n| format!("{{\"number\":{n},\"repository\":{{\"nameWithOwner\":\"o/n\"}}}}"))
        .collect();
    format!(
        "{{\"data\":{{\"repository\":{{\"pullRequest\":{{\"closingIssuesReferences\":{{\"nodes\":[{}]}}}}}}}}}}",
        nodes.join(",")
    )
}

fn pull_json(body: &str) -> String {
    format!(
        "{{\"number\":7,\"title\":\"T\",\"body\":\"{body}\",\"draft\":false,\"updated_at\":\"2026-12-18T10:00:00Z\",\"head\":{{\"sha\":\"1111111111111111111111111111111111111111\",\"ref\":\"f\"}},\"base\":{{\"sha\":\"3333333333333333333333333333333333333333\",\"ref\":\"main\"}},\"user\":{{\"login\":\"maint\"}},\"labels\":[]}}"
    )
}

fn issue_json(number: u64, author: &str, body: &str) -> String {
    format!(
        "{{\"number\":{number},\"state\":\"open\",\"title\":\"I\",\"body\":\"{body}\",\"updated_at\":\"2026-12-18T10:00:00Z\",\"author_association\":\"NONE\",\"user\":{{\"login\":\"{author}\"}},\"labels\":[]}}"
    )
}

fn github(closed: &[u64], body: &str, issues: &[(u64, &str, &str)]) -> Arc<FakeGitHub> {
    let github = Arc::new(FakeGitHub::fake());
    github.transport().ok("graphql", &closing(closed), None);
    github
        .transport()
        .ok("repos/o/n/pulls/7", &pull_json(body), None);
    for (number, author, text) in issues {
        github.transport().ok(
            &format!("repos/o/n/issues/{number}"),
            &issue_json(*number, author, text),
            None,
        );
    }
    github
}

fn live(github: &Arc<FakeGitHub>, bots: Option<&Arc<BotStore>>) -> LiveStores {
    let github: Arc<dyn GitHub> = github.clone();
    let stores = LiveStores::new(
        std::env::temp_dir().join("nl-facts-store-no-folder"),
        github,
        Arc::new(|| NOW),
    );
    match bots {
        Some(bots) => stores.with_bots(bots.clone()),
        None => stores,
    }
}

fn verified(github: &Arc<FakeGitHub>, bots: Option<&Arc<BotStore>>) -> bool {
    standing(github, bots).issues_verified
}

fn standing(github: &Arc<FakeGitHub>, bots: Option<&Arc<BotStore>>) -> Standing {
    live(github, bots)
        .standing(&repo(), 7, "abc", &config())
        .expect("GitHub was read")
}

fn pass(head: &str, links: &[u64], bugs: &[u64]) -> HeadPass {
    HeadPass {
        repo: "o/n".into(),
        pull: 7,
        head: head.into(),
        passed: true,
        reason: "why".into(),
        links: links.to_vec(),
        bugs: bugs.to_vec(),
        body: String::new(),
        created_ms: 1,
    }
}

fn verdict(github: &Arc<FakeGitHub>, bots: &BotStore, number: u64, outcome: &str, allowed: bool) {
    let issue = github
        .issue(&repo(), number, None)
        .unwrap()
        .fresh()
        .unwrap();
    bots.put_verdict(&VerdictRow {
        project: "p".into(),
        repo: "o/n".into(),
        number,
        class: "bug".into(),
        outcome: outcome.into(),
        detail: String::new(),
        duplicate_of: None,
        missing: Vec::new(),
        test: None,
        issue_hash: issue_hash(&issue.title_hash, &issue.body_hash),
        trust: None,
        confidence: None,
        posting: Posting {
            allowed,
            ..Default::default()
        },
        ran_on: None,
        created_ms: 1,
    })
    .unwrap();
}

#[test]
fn the_maintainers_issue_and_the_apps_issue_are_verified_as_opened() {
    for author in ["maint", "notchling-agents[bot]"] {
        let github = github(&[12], "B", &[(12, author, "B")]);
        assert!(verified(&github, None), "{author}");
    }
    let linked_by_words = github(&[], "Part of issue #12", &[(12, "maint", "B")]);
    assert!(verified(&linked_by_words, None));
    let none = github(&[], "B", &[]);
    assert!(!verified(&none, None));
}

#[test]
fn a_strangers_issue_waits_for_its_verdict_on_the_current_text() {
    let bots = Arc::new(BotStore::in_memory_for_tests());
    let first = github(&[12], "B", &[(12, "stranger", "B")]);
    assert!(!verified(&first, Some(&bots)));
    verdict(&first, &bots, 12, "not_reproduced", false);
    assert!(!verified(&first, Some(&bots)));
    verdict(&first, &bots, 12, "reproduced", false);
    assert!(verified(&first, Some(&bots)));
    assert!(!verified(&first, None));
    let changed = github(&[12], "B", &[(12, "stranger", "Other words")]);
    assert!(!verified(&changed, Some(&bots)));
}

#[test]
fn a_feature_that_fits_also_needs_the_maintainers_yes() {
    let bots = Arc::new(BotStore::in_memory_for_tests());
    let github = github(&[12], "B", &[(12, "stranger", "B")]);
    verdict(&github, &bots, 12, "fits", false);
    assert!(!verified(&github, Some(&bots)));
    verdict(&github, &bots, 12, "fits", true);
    assert!(verified(&github, Some(&bots)));
}

#[test]
fn one_unverified_or_unreadable_issue_spoils_the_pull() {
    let two = github(&[12, 13], "B", &[(12, "maint", "B"), (13, "stranger", "B")]);
    assert!(!verified(&two, None));
    let unreadable = github(&[12, 13], "B", &[(12, "maint", "B")]);
    let read = live(&unreadable, None).standing(&repo(), 7, "abc", &config());
    assert!(read.is_err(), "{read:?}");
}

#[test]
fn an_error_from_github_is_not_read_and_a_missing_issue_is_not_verified() {
    let read = |github: &Arc<FakeGitHub>| live(github, None).standing(&repo(), 7, "abc", &config());
    let none = Arc::new(FakeGitHub::fake());
    assert!(read(&none).is_err());
    for error in [Error::Forbidden, Error::Server(502), Error::Timeout] {
        let github = github(&[12], "B", &[]);
        github
            .transport()
            .fail("repos/o/n/issues/12", error.clone());
        assert!(read(&github).is_err(), "{error}");
    }
    let gone = github(&[], "Part of #12", &[]);
    gone.transport()
        .fail("repos/o/n/issues/12", Error::NotFound);
    assert_eq!(read(&gone).expect("answered"), Standing::default());
}

fn facts_of(stores: &LiveStores, green_repro: bool) -> bool {
    let runs = if green_repro {
        vec![run("repro", CheckState::Success)]
    } else {
        Vec::new()
    };
    let changes = Changes {
        commits: 1,
        cut: false,
        files: Vec::new(),
    };
    gate_facts(
        stores,
        &config(),
        &repo(),
        &pull("maint"),
        "main1",
        &changes,
        &Runs {
            checks: &runs,
            reserved: Reserved::default(),
        },
    )
    .expect("the facts are read")
    .repro_checked
}

#[test]
fn only_the_kept_pass_of_this_head_is_the_verifiers_pass() {
    let bots = Arc::new(BotStore::in_memory_for_tests());
    let github = github(&[12], "B", &[(12, "maint", "B")]);
    let stores = live(&github, Some(&bots));
    assert!(!facts_of(&stores, true));
    let mut row = pass("an-older-head", &[12], &[]);
    bots.put_head_pass(&row).unwrap();
    assert!(!facts_of(&stores, true));
    row.head = "abc".into();
    row.passed = false;
    bots.put_head_pass(&row).unwrap();
    assert!(!facts_of(&stores, true));
    row.passed = true;
    bots.put_head_pass(&row).unwrap();
    assert!(facts_of(&stores, false));
    row.links = Vec::new();
    bots.put_head_pass(&row).unwrap();
    assert!(!facts_of(&stores, false));
}

#[test]
fn a_pass_covers_the_links_it_saw_and_no_new_one() {
    let bots = Arc::new(BotStore::in_memory_for_tests());
    bots.put_head_pass(&pass("abc", &[12, 13], &[])).unwrap();
    let issues = [(12, "maint", "B"), (13, "maint", "B"), (14, "maint", "B")];
    let one_less = github(&[12], "B", &issues);
    assert!(standing(&one_less, Some(&bots)).passed);
    let one_more = github(&[12, 13], "Part of #14", &issues);
    let now = standing(&one_more, Some(&bots));
    assert!(now.issues_verified && !now.passed);
}

#[test]
fn an_issue_that_became_a_bug_after_the_pass_is_not_covered() {
    let bots = Arc::new(BotStore::in_memory_for_tests());
    bots.put_head_pass(&pass("abc", &[12], &[])).unwrap();
    let github = github(&[12], "B", &[]);
    let labeled =
        issue_json(12, "maint", "B").replace("\"labels\":[]", "\"labels\":[{\"name\":\"bug\"}]");
    github.transport().ok("repos/o/n/issues/12", &labeled, None);
    let late = standing(&github, Some(&bots));
    assert!(late.issues_verified && late.fixes_a_bug && !late.passed);
    verdict(&github, &bots, 12, "reproduced", false);
    bots.put_head_pass(&pass("abc", &[12], &[12])).unwrap();
    assert!(standing(&github, Some(&bots)).passed);
}

#[test]
fn a_pass_counts_only_while_every_bug_is_reproduced_for_its_present_text() {
    let labeled = |body: &str, state: &str| {
        issue_json(12, "maint", body)
            .replace("\"labels\":[]", "\"labels\":[{\"name\":\"bug\"}]")
            .replace("\"open\"", &format!("\"{state}\""))
    };
    for state in ["open", "closed"] {
        let bots = Arc::new(BotStore::in_memory_for_tests());
        let github = github(&[12], "B", &[]);
        github
            .transport()
            .ok("repos/o/n/issues/12", &labeled("B", state), None);
        bots.put_head_pass(&pass("abc", &[12], &[12])).unwrap();
        assert!(!standing(&github, Some(&bots)).passed, "no verdict");
        verdict(&github, &bots, 12, "reproduced", false);
        assert!(standing(&github, Some(&bots)).passed, "{state}");
        for outcome in ["not_reproduced", "failed", "fits"] {
            verdict(&github, &bots, 12, outcome, true);
            assert!(!standing(&github, Some(&bots)).passed, "{state} {outcome}");
        }
        verdict(&github, &bots, 12, "reproduced", false);
        github
            .transport()
            .ok("repos/o/n/issues/12", &labeled("Other words", state), None);
        let _ = github.issue(&repo(), 12, None);
        assert!(!standing(&github, Some(&bots)).passed, "{state} new text");
    }
}

#[test]
fn a_link_to_a_pull_request_is_no_issue() {
    let as_pull = issue_json(12, "stranger", "B").replacen('{', "{\"pull_request\":{},", 1);
    let only = github(&[], "Part of #12", &[]);
    only.transport().ok("repos/o/n/issues/12", &as_pull, None);
    assert!(!verified(&only, None));
    let beside = github(&[13], "Part of #12", &[(13, "maint", "B")]);
    beside.transport().ok("repos/o/n/issues/12", &as_pull, None);
    assert!(verified(&beside, None));
}

#[test]
fn the_source_of_verified_issues_is_a_verifier_that_is_set_up() {
    use notchling_work::bots::review_state::ProjectRepo;
    use notchling_work::bots::{
        CatchUp, Follow, Instance, Level, Overlap, TemplateRef, Trigger, TriggerKind,
    };
    let bots = Arc::new(BotStore::in_memory_for_tests());
    let github = github(&[], "B", &[]);
    let ready = || live(&github, Some(&bots)).verifier_ready(&repo());
    assert!(!live(&github, None).verifier_ready(&repo()));
    assert!(!ready());
    bots.set_project_repo(&ProjectRepo {
        project: "p".into(),
        repo: "o/n".into(),
        root: "/nowhere".into(),
        trusted: Vec::new(),
    })
    .unwrap();
    bots.upsert_instance(&Instance {
        bot: VERIFIER.into(),
        project: "p".into(),
        organization: "personal".into(),
        level: Level::ReviewOnly,
        follow: Follow::Follow,
        template: TemplateRef {
            id: "maintainer".into(),
            version: 1,
            hash: "h".into(),
        },
    })
    .unwrap();
    assert!(!ready());
    bots.add_trigger(&Trigger {
        id: "t1".into(),
        bot: VERIFIER.into(),
        project: "p".into(),
        kind: TriggerKind::Manual,
        recipe: "verify_heads".into(),
        active_hours: None,
        overlap: Overlap::Skip,
        catch_up: CatchUp::Merge,
        budget_share: 0,
        on: true,
        since: 0,
    })
    .unwrap();
    assert!(ready());
}

#[test]
fn the_reviewers_row_of_this_head_is_read_from_the_bot_store() {
    let bots = Arc::new(BotStore::in_memory_for_tests());
    let github = github(&[], "B", &[]);
    let stores = live(&github, Some(&bots));
    assert_eq!(stores.bot_review(&repo(), 7, "abc"), Ok(None));
    bots.set_project_repo(&ProjectRepo {
        project: "p1".into(),
        repo: "O/N".into(),
        root: "work".into(),
        trusted: Vec::new(),
    })
    .unwrap();
    bots.add_review(&bot_row("older")).unwrap();
    assert_eq!(stores.bot_review(&repo(), 7, "abc"), Ok(None));
    bots.add_review(&bot_row("abc")).unwrap();
    assert_eq!(
        stores.bot_review(&repo(), 7, "abc"),
        Ok(Some(bot_row("abc")))
    );
    assert_eq!(stores.bot_review(&repo(), 8, "abc"), Ok(None));
    assert_eq!(live(&github, None).bot_review(&repo(), 7, "abc"), Ok(None));
}

#[test]
fn reviews_and_the_verifier_are_found_in_every_project_of_the_repository() {
    use notchling_work::bots::{
        CatchUp, Follow, Instance, Level, Overlap, TemplateRef, Trigger, TriggerKind,
    };
    let bots = Arc::new(BotStore::in_memory_for_tests());
    let github = github(&[], "B", &[]);
    let stores = live(&github, Some(&bots));
    for (project, repo) in [("a-first", "O/N"), ("b-second", "o/n")] {
        bots.set_project_repo(&ProjectRepo {
            project: project.into(),
            repo: repo.into(),
            root: "work".into(),
            trusted: Vec::new(),
        })
        .unwrap();
    }
    let mut second = bot_row("abc");
    second.project = "b-second".into();
    bots.add_review(&second).unwrap();
    let found = stores
        .bot_review(&repo(), 7, "abc")
        .expect("the store is read")
        .expect("the review");
    assert_eq!(found.project, "b-second");
    let mut first = bot_row("abc");
    first.project = "a-first".into();
    first.verdict = "fix".into();
    first.total = 2;
    first.created_ms = 0;
    bots.add_review(&first).unwrap();
    let found = stores
        .bot_review(&repo(), 7, "abc")
        .expect("the store is read")
        .expect("the review");
    assert_eq!((found.project.as_str(), found.total), ("a-first", 2));
    bots.upsert_instance(&Instance {
        bot: VERIFIER.into(),
        project: "b-second".into(),
        organization: "personal".into(),
        level: Level::ReviewOnly,
        follow: Follow::Follow,
        template: TemplateRef {
            id: "maintainer".into(),
            version: 1,
            hash: "h".into(),
        },
    })
    .unwrap();
    bots.add_trigger(&Trigger {
        id: "t2".into(),
        bot: VERIFIER.into(),
        project: "b-second".into(),
        kind: TriggerKind::Manual,
        recipe: "verify_heads".into(),
        active_hours: None,
        overlap: Overlap::Skip,
        catch_up: CatchUp::Merge,
        budget_share: 0,
        on: true,
        since: 0,
    })
    .unwrap();
    assert!(stores.verifier_ready(&repo()));
}

#[test]
fn the_remotes_of_a_records_folder_tell_its_repository() {
    let folder = std::env::temp_dir().join(format!("nl-facts-remotes-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(&folder)
            .args(args)
            .status()
            .unwrap();
        assert!(done.success(), "git {args:?}");
    };
    git(&["init", "--quiet"]);
    git(&[
        "config",
        "remote.origin.url",
        "git@github.com:octo/other.git",
    ]);
    git(&[
        "config",
        "remote.upstream.url",
        "https://github.com/o/n.git",
    ]);
    let record = super::wrote(&folder.to_string_lossy(), "claude-sonnet-5-6");
    let got = live(&github(&[], "B", &[]), None).remotes(&record);
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(
        got,
        [
            "git@github.com:octo/other.git",
            "https://github.com/o/n.git"
        ]
    );
}

fn judged(data: &std::path::Path, bots: &Arc<BotStore>) -> Facts {
    let fake = github(&[], "B", &[]);
    let github: Arc<dyn GitHub> = fake;
    let stores =
        LiveStores::new(data.to_path_buf(), github, Arc::new(|| NOW)).with_bots(bots.clone());
    gate_facts(
        &stores,
        &config(),
        &repo(),
        &pull("maint"),
        "main1",
        &Changes {
            commits: 1,
            cut: false,
            files: Vec::new(),
        },
        &Runs {
            checks: &[],
            reserved: Reserved::default(),
        },
    )
    .expect("the facts are read")
}

fn reviewing(bots: Arc<BotStore>, row: bool) -> Arc<BotStore> {
    bots.set_project_repo(&ProjectRepo {
        project: "p1".into(),
        repo: "o/n".into(),
        root: "work".into(),
        trusted: Vec::new(),
    })
    .unwrap();
    if row {
        bots.add_review(&bot_row("abc")).unwrap();
    }
    bots
}

#[test]
fn a_missing_records_folder_is_empty_and_an_unreadable_one_leaves_the_writer_unknown() {
    let bots = reviewing(Arc::new(BotStore::in_memory_for_tests()), true);
    let data = tempfile::tempdir().expect("a folder");
    let facts = judged(data.path(), &bots);
    assert!(facts.no_delegate_record);
    assert!(!missing(&facts).contains(&Item::OtherReviewer));

    let folder = data.path().join(record::FOLDER);
    std::fs::write(&folder, "not a folder").unwrap();
    let facts = judged(data.path(), &bots);
    assert!(!facts.no_delegate_record && facts.author_model.is_none());
    assert!(missing(&facts).contains(&Item::OtherReviewer));
}

#[test]
fn an_unreadable_record_file_leaves_the_writer_unknown() {
    let bots = reviewing(Arc::new(BotStore::in_memory_for_tests()), true);
    let mut newer = wrote("o/n", "claude-opus-5-6");
    newer.version = Delegation::VERSION + 1;
    let newer = serde_json::to_vec(&newer).unwrap();
    for bad in [b"{ cut".to_vec(), newer] {
        let data = tempfile::tempdir().expect("a folder");
        let folder = data.path().join(record::FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        record::write(&folder, &wrote("o/n", "claude-opus-5-6")).unwrap();
        std::fs::write(folder.join("codex-s9.json"), bad).unwrap();
        let facts = judged(data.path(), &bots);
        assert!(!facts.no_delegate_record && facts.author_model.is_none());
        assert!(missing(&facts).contains(&Item::OtherReviewer));
    }
}

#[test]
fn an_unreadable_reviewer_row_is_no_review_and_not_the_jobs_own_one() {
    for table in ["bot_reviews", "bot_projects"] {
        let data = tempfile::tempdir().expect("a folder");
        let folder = data.path().join(record::FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let mut own = wrote("o/n", "claude-opus-5-6");
        own.head = Some("abc".into());
        own.outcome = Some(End::Ok);
        own.review = Some(
            serde_json::from_str::<KeptReview>(
                r#"{"by":"gemini-4-carbon","findings":"","approved":true}"#,
            )
            .unwrap(),
        );
        record::write(&folder, &own).unwrap();
        let bots = reviewing(Arc::new(BotStore::open(data.path()).unwrap()), false);
        let facts = judged(data.path(), &bots);
        assert_eq!(facts.reviewer_model.as_deref(), Some("gemini-4-carbon"));
        assert!(!missing(&facts).contains(&Item::OtherReviewer));

        rusqlite::Connection::open(data.path().join("notchling.db"))
            .unwrap()
            .execute_batch(&format!("ALTER TABLE {table} RENAME TO gone_{table}"))
            .unwrap();
        let facts = judged(data.path(), &bots);
        assert_eq!(facts.reviewer_model, None, "{table}");
        assert!(missing(&facts).contains(&Item::OtherReviewer), "{table}");
    }
}

#[test]
fn the_gate_parses_a_record_once_and_still_sees_one_it_cannot_read() {
    use notchling_engine::delegate::record_cache;
    let data = std::env::temp_dir().join(format!("nl-facts-records-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let folder = data.join(record::FOLDER);
    let github: Arc<dyn GitHub> = Arc::new(FakeGitHub::fake());
    let stores = LiveStores::new(data.clone(), github, Arc::new(|| NOW));
    let parsed = || {
        let cache = record_cache::shared().lock().unwrap();
        cache.parsed_in(&folder)
    };

    record::write(&folder, &wrote("o/n", "claude-opus-5-6")).unwrap();
    for _ in 0..2 {
        let read = stores.records();
        assert_eq!((read.list.len(), read.unread), (1, false));
    }
    assert_eq!(parsed(), 1);

    std::fs::write(folder.join("torn.json"), "{").unwrap();
    let read = stores.records();
    assert_eq!((read.list.len(), read.unread), (1, true));
    assert_eq!(parsed(), 2);
    let none = stores.records_where(&|_| false);
    assert_eq!((none.list.len(), none.unread), (0, true));
    std::fs::remove_dir_all(&data).ok();
}
