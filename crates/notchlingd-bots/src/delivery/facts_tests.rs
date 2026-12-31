use super::{gate_facts, is_trusted, records_here, trusted_of, Runs, Standing, Stores, Unread};
use notchling_engine::delegate::options::{Options, Tool};
use notchling_engine::delegate::record::{Delegation, Records, KEEP_SECS};
use notchling_work::bots::review_state::ReviewRow;
use notchling_work::delivery::config::{Caps, Config};
use notchling_work::delivery::evidence::{missing, Facts, Item};
use notchling_work::delivery::model::FileChange;
use notchling_work::delivery::train::checks::{CheckRun, CheckState};
use notchling_work::delivery::train::gates::{Changes, GatePull, Reserved};
use notchling_work::delivery::train::history::{Event, Kind};
use notchling_work::delivery::train::host::HostError;
use notchling_work::github::Repo;

const NOW: u64 = 10_000_000;

struct Fake {
    events: Option<Vec<Event>>,
    armed: bool,
    standing: Standing,
    review: Option<ReviewRow>,
    records: Vec<Delegation>,
    folder_on: Option<String>,
}

impl Fake {
    fn quiet() -> Fake {
        Fake {
            events: Some(Vec::new()),
            armed: false,
            standing: Standing::default(),
            review: None,
            records: Vec::new(),
            folder_on: None,
        }
    }
}

impl Stores for Fake {
    fn now(&self) -> u64 {
        NOW
    }
    fn records(&self) -> Records {
        Records {
            list: self.records.clone(),
            unread: false,
        }
    }
    fn remotes(&self, record: &Delegation) -> Vec<String> {
        let name = record.folder.as_deref().unwrap_or_default();
        vec![format!("https://github.com/{name}.git")]
    }
    fn branch_of(&self, _record: &Delegation) -> Option<String> {
        self.folder_on.clone()
    }
    fn events(&self, _project: &str) -> Option<Vec<Event>> {
        self.events.clone()
    }
    fn reverts_armed(
        &self,
        _project: &str,
        _: &notchling_work::delivery::config::Config,
        _events: &[Event],
    ) -> bool {
        self.armed
    }
    fn bot_review(&self, _: &Repo, _: u64, _: &str) -> Result<Option<ReviewRow>, Unread> {
        Ok(self.review.clone())
    }
    fn standing(&self, _: &Repo, _: u64, _: &str, _: &Config) -> Result<Standing, HostError> {
        Ok(self.standing)
    }
}

fn config() -> Config {
    let mut config = Config::defaults();
    config.approvers = vec!["maint".into()];
    config.author_apps = vec!["notchling-agents[bot]".into()];
    config.checks.pr = vec!["guard".into()];
    config.bug_repro.check = "repro".into();
    config.release_feed = Some("https://example.com/appcast.xml".into());
    config
}

fn pull(author: &str) -> GatePull {
    GatePull {
        number: 7,
        head: "abc".into(),
        draft: false,
        branch: "agent/x".into(),
        author: author.into(),
        created: Some(NOW - 60),
    }
}

fn changes(lines: u64) -> Changes {
    Changes {
        commits: 1,
        cut: false,
        files: vec![FileChange {
            path: "src/a.rs".into(),
            previous: None,
            added: false,
            removed: false,
            weakened: false,
            lines,
        }],
    }
}

fn run(name: &str, state: CheckState) -> CheckRun {
    CheckRun {
        name: name.into(),
        state,
        attempt: 1,
    }
}

fn repo() -> Repo {
    Repo::parse("o/n").expect("repo")
}

fn facts_with(stores: &Fake, config: &Config, who: &str, runs: &[CheckRun]) -> Facts {
    facts_for(stores, config, &pull(who), runs)
}

fn facts_for(stores: &Fake, config: &Config, pull: &GatePull, runs: &[CheckRun]) -> Facts {
    gate_facts(
        stores,
        config,
        &repo(),
        pull,
        "main1",
        &changes(10),
        &Runs {
            checks: runs,
            reserved: Reserved::default(),
        },
    )
    .expect("the facts are read")
}

#[test]
fn ci_is_green_only_when_the_required_checks_pass() {
    let ok = facts_with(
        &Fake::quiet(),
        &config(),
        "maint",
        &[run("guard", CheckState::Success)],
    );
    assert!(ok.ci_green);
    assert_eq!(ok.ci_main.as_deref(), Some("main1"));
    let failing = facts_with(
        &Fake::quiet(),
        &config(),
        "maint",
        &[run("guard", CheckState::Failure)],
    );
    assert!(!failing.ci_green);
    assert_eq!(failing.ci_main, None);
    let none = facts_with(&Fake::quiet(), &config(), "maint", &[]);
    assert!(!none.ci_green);
}

#[test]
fn an_author_outside_the_approvers_and_apps_is_not_trusted() {
    assert!(!facts_with(&Fake::quiet(), &config(), "stranger", &[]).trusted_author);
    assert!(facts_with(&Fake::quiet(), &config(), "maint", &[]).trusted_author);
    assert!(facts_with(&Fake::quiet(), &config(), "Notchling-Agents[bot]", &[]).trusted_author);
    assert!(!facts_with(&Fake::quiet(), &config(), "", &[]).trusted_author);
}

#[test]
fn trust_ignores_case_but_never_the_bot_suffix() {
    let trusted = trusted_of(&config());
    assert!(is_trusted(&trusted, "MAINT"));
    assert!(is_trusted(&trusted, "notchling-agents[bot]"));
    assert!(!is_trusted(&trusted, "notchling-agents"));
    assert!(!is_trusted(&trusted, "maint[bot]"));
    assert!(!is_trusted(&trusted, "maint2"));
    assert!(!is_trusted(&trusted, "[bot]"));
}

#[test]
fn an_unreadable_train_log_leaves_the_caps_and_the_revert_missing() {
    let mut capped = config();
    capped.caps.merges_per_day = 2;
    let mut stores = Fake::quiet();
    stores.armed = true;
    stores.events = None;
    let facts = facts_with(&stores, &capped, "maint", &[]);
    assert!(!facts.caps_ok);
    assert!(!facts.auto_revert);
}

#[test]
fn the_linked_issue_and_the_revert_come_from_the_stores() {
    let mut stores = Fake::quiet();
    let none = facts_with(&stores, &config(), "maint", &[]);
    assert!(!none.verified_issue && !none.auto_revert);
    assert!(!none.repro_checked && !none.fixes_a_bug);
    stores.standing = Standing {
        issues_verified: true,
        passed: true,
        fixes_a_bug: true,
    };
    stores.armed = true;
    let all = facts_with(&stores, &config(), "maint", &[]);
    assert!(all.verified_issue && all.auto_revert);
    assert!(all.repro_checked && all.fixes_a_bug);
}

#[test]
fn caps_hold_only_when_set_and_not_reached() {
    let none = facts_with(&Fake::quiet(), &config(), "maint", &[]);
    assert!(!none.caps_ok);
    let mut capped = config();
    capped.caps.merges_per_day = 2;
    capped.caps.lines_per_day = 100;
    let mut stores = Fake::quiet();
    assert!(facts_with(&stores, &capped, "maint", &[]).caps_ok);
    let landed = |n: u64| Event {
        at: NOW - 60,
        project: "o/n".into(),
        kind: Kind::Landed,
        prs: vec![n],
        sha: Some(format!("s{n}")),
        reason: None,
        waited: Vec::new(),
        lines: 5,
        unattended: false,
    };
    stores.events = Some(vec![landed(1), landed(2)]);
    assert!(!facts_with(&stores, &capped, "maint", &[]).caps_ok);
}

#[test]
fn caps_parse_from_the_delivery_file() {
    let parsed: Caps =
        serde_json::from_str(r#"{"mergesPerDay": 3, "linesPerDay": 500}"#).expect("parse");
    assert_eq!(parsed.merges_per_day, 3);
    assert_eq!(parsed.lines_per_day, 500);
    assert!(Config::defaults().caps.is_unset());
}

#[path = "facts_store_tests.rs"]
mod store;

pub(super) fn bot_row(head: &str) -> ReviewRow {
    ReviewRow {
        project: "p1".into(),
        repo: "o/n".into(),
        pull: 7,
        head_sha: head.into(),
        run: "run".into(),
        output: "out".into(),
        verdict: "merge".into(),
        total: 0,
        high: 0,
        medium: 0,
        low: 0,
        too_large: false,
        created_ms: 1,
        model: Some("claude-sonnet-5-6".into()),
    }
}

#[test]
fn the_bots_review_stands_alone_only_for_the_projects_own_authors() {
    let fake = Fake {
        review: Some(bot_row("abc")),
        ..Fake::quiet()
    };
    let own = facts_with(&fake, &config(), "maint", &[]);
    assert_eq!(own.reviewer_model.as_deref(), Some("claude-sonnet-5-6"));
    assert!(own.reviewer_approved && own.no_delegate_record);
    assert!(!missing(&own).contains(&Item::OtherReviewer));
    let stranger = facts_with(&fake, &config(), "stranger", &[]);
    assert!(!stranger.no_delegate_record);
    assert!(missing(&stranger).contains(&Item::OtherReviewer));
}

fn wrote(repository: &str, model: &str) -> Delegation {
    let options = Options {
        tool: Tool::Claude,
        prompt: "build it".into(),
        model: Some(model.into()),
        effort: None,
        folder: repository.into(),
        out: None,
        write: true,
        session: None,
        timeout: std::time::Duration::from_secs(30),
        commands: Vec::new(),
        map: false,
    };
    let mut record = Delegation::new("parent", repository, &options, 0.0001, 1);
    record.ended = Some(0.0002);
    record.branch = Some("agent/x".into());
    record
}

#[test]
fn a_writing_job_dropped_for_another_repository_leaves_the_writer_unknown() {
    let theirs = Fake {
        review: Some(bot_row("abc")),
        records: vec![wrote("octo/other", "claude-opus-5-6")],
        ..Fake::quiet()
    };
    let facts = facts_with(&theirs, &config(), "maint", &[]);
    assert!(!facts.no_delegate_record && facts.author_model.is_none());
    assert!(missing(&facts).contains(&Item::OtherReviewer));
    let mut reading = wrote("octo/other", "claude-opus-5-6");
    reading.write = false;
    let read_only = Fake {
        records: vec![reading],
        ..theirs
    };
    let facts = facts_with(&read_only, &config(), "maint", &[]);
    assert!(facts.no_delegate_record);
    assert!(!missing(&facts).contains(&Item::OtherReviewer));
    let ours = Fake {
        records: vec![wrote("o/n", "claude-sonnet-5-6")],
        ..read_only
    };
    let facts = facts_with(&ours, &config(), "maint", &[]);
    assert!(missing(&facts).contains(&Item::OtherReviewer));
    let mut same_head = wrote("octo/other", "claude-sonnet-5-6");
    same_head.head = Some("abc".into());
    let moved = Fake {
        records: vec![same_head],
        ..ours
    };
    let facts = facts_with(&moved, &config(), "maint", &[]);
    assert!(missing(&facts).contains(&Item::OtherReviewer));
}

#[test]
fn no_record_counts_only_for_a_pull_younger_than_half_of_what_is_kept() {
    let fake = Fake {
        review: Some(bot_row("abc")),
        ..Fake::quiet()
    };
    let kept = KEEP_SECS as u64;
    for (created, counts) in [
        (Some(NOW - 60), true),
        (Some(NOW - kept / 2 + 60), true),
        (Some(NOW - kept / 2 - 60), false),
        (Some(NOW - kept + 60), false),
        (Some(NOW - kept - 60), false),
        (None, false),
    ] {
        let one = GatePull {
            created,
            ..pull("maint")
        };
        let facts = facts_for(&fake, &config(), &one, &[]);
        assert_eq!(facts.no_delegate_record, counts, "{created:?}");
        assert_eq!(
            !missing(&facts).contains(&Item::OtherReviewer),
            counts,
            "{created:?}"
        );
    }
}

#[test]
fn a_running_job_is_found_on_the_branch_its_folder_is_on_now() {
    let mut running = wrote("o/n", "claude-opus-5-6");
    running.ended = None;
    running.branch = Some("main".into());
    let elsewhere = Fake {
        review: Some(bot_row("abc")),
        records: vec![running],
        ..Fake::quiet()
    };
    let facts = facts_with(&elsewhere, &config(), "maint", &[]);
    assert!(!missing(&facts).contains(&Item::OtherReviewer));
    let moved = Fake {
        folder_on: Some("agent/x".into()),
        ..elsewhere
    };
    let facts = facts_with(&moved, &config(), "maint", &[]);
    assert!(!facts.no_delegate_record && facts.author_model.is_none());
    assert!(missing(&facts).contains(&Item::OtherReviewer));
}

#[test]
fn the_gate_takes_only_the_records_that_can_count_for_a_pull() {
    let made = |name: &str| {
        let mut record = wrote("o/n", name);
        record.branch = Some("main".into());
        record
    };
    let on_branch = wrote("o/n", "on-branch");
    let mut on_head = made("on-head");
    on_head.head = Some("abc".into());
    let mut running = made("running");
    running.ended = None;
    let mut reading = made("running-reader");
    reading.ended = None;
    reading.write = false;
    let fake = Fake {
        records: vec![on_branch, on_head, running, made("ended"), reading],
        ..Fake::quiet()
    };
    let repo = Repo::parse("o/n").expect("a repository");
    let here = records_here(&fake, &repo, "agent/x", "abc");
    let taken: Vec<&str> = here
        .records
        .iter()
        .filter_map(|r| r.model.as_deref())
        .collect();
    assert_eq!(taken, ["on-branch", "on-head", "running"]);
}

#[test]
fn a_newer_record_does_not_name_the_writer_of_a_pull_older_than_half_of_what_is_kept() {
    let mut newer = wrote("o/n", "claude-sonnet-5-6");
    newer.head = Some("abc".into());
    let mut row = bot_row("abc");
    row.model = Some("claude-opus-5-6".into());
    let fake = Fake {
        review: Some(row),
        records: vec![newer],
        ..Fake::quiet()
    };
    let young = facts_with(&fake, &config(), "maint", &[]);
    assert_eq!(young.author_model.as_deref(), Some("claude-sonnet-5-6"));
    assert!(!missing(&young).contains(&Item::OtherReviewer));
    let kept = KEEP_SECS as u64;
    for created in [Some(NOW - kept + 60), Some(NOW - kept - 60), None] {
        let old = GatePull {
            created,
            ..pull("maint")
        };
        let facts = facts_for(&fake, &config(), &old, &[]);
        assert_eq!(facts.author_model, None, "{created:?}");
        assert!(
            missing(&facts).contains(&Item::OtherReviewer),
            "{created:?}"
        );
    }
}
