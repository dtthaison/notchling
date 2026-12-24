use super::{
    gate_facts, is_trusted, repro_of, trusted_of, verified_by, Runs, Stores, VERIFIED_LABEL,
};
use notchling_engine::delegate::record::Delegation;
use notchling_work::delivery::config::{Caps, Config};
use notchling_work::delivery::evidence::Facts;
use notchling_work::delivery::model::FileChange;
use notchling_work::delivery::train::checks::{CheckRun, CheckState};
use notchling_work::delivery::train::gates::{Changes, GatePull, Reserved};
use notchling_work::delivery::train::history::{Event, Kind};
use notchling_work::github::{Repo, TimelineEvent};

const NOW: u64 = 1_000_000;

struct Fake {
    events: Option<Vec<Event>>,
    armed: bool,
    beta: Option<bool>,
    verified: bool,
}

impl Fake {
    fn quiet() -> Fake {
        Fake {
            events: Some(Vec::new()),
            armed: false,
            beta: None,
            verified: false,
        }
    }
}

impl Stores for Fake {
    fn now(&self) -> u64 {
        NOW
    }
    fn records(&self) -> Vec<Delegation> {
        Vec::new()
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
    fn beta_ahead(&self, _feed: &str) -> Option<bool> {
        self.beta
    }
    fn issues_verified(&self, _repo: &Repo, _pull: u64, _config: &Config) -> bool {
        self.verified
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
    gate_facts(
        stores,
        config,
        &repo(),
        &pull(who),
        "main1",
        &changes(10),
        &Runs {
            checks: runs,
            repro: false,
            reserved: Reserved::default(),
        },
    )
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
fn the_repro_fact_is_the_hosts_answer_for_the_verifiers_app_only() {
    use crate::delivery_train::rig_tests::FakeHost;
    let host = FakeHost::new(Vec::new());
    host.with(|s| s.repro = Some(("repro".into(), 77)));
    let mut set = config();
    set.verifier_app_id = Some("77".into());
    assert!(repro_of(&*host, &repo(), &set, "abc"));
    set.verifier_app_id = Some("78".into());
    assert!(!repro_of(&*host, &repo(), &set, "abc"));
    set.verifier_app_id = None;
    assert!(!repro_of(&*host, &repo(), &set, "abc"));
    set.verifier_app_id = Some("77".into());
    set.bug_repro.check = String::new();
    assert!(!repro_of(&*host, &repo(), &set, "abc"));
    set.bug_repro.check = "other".into();
    assert!(!repro_of(&*host, &repo(), &set, "abc"));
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

fn label(event: &str, actor: &str, app: Option<u64>) -> TimelineEvent {
    TimelineEvent {
        event: event.into(),
        label: Some(VERIFIED_LABEL.into()),
        actor: Some(actor.into()),
        created_at: None,
        app_id: app,
    }
}

#[test]
fn only_the_verifier_apps_label_event_verifies_an_issue() {
    let apps = vec!["notchling-agents[bot]".to_string()];
    assert!(verified_by(
        &[label("labeled", "v[bot]", Some(9))],
        9,
        &apps
    ));
    assert!(!verified_by(&[label("labeled", "maint", None)], 9, &apps));
    assert!(!verified_by(
        &[label("labeled", "w[bot]", Some(8))],
        9,
        &apps
    ));
    assert!(!verified_by(
        &[label("labeled", "notchling-agents[bot]", Some(9))],
        9,
        &apps
    ));
    assert!(!verified_by(&[], 9, &apps));
    let removed = [
        label("labeled", "v[bot]", Some(9)),
        label("unlabeled", "maint", None),
    ];
    assert!(!verified_by(&removed, 9, &apps));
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
fn the_linked_issue_the_beta_and_the_revert_come_from_the_stores() {
    let mut stores = Fake::quiet();
    let none = facts_with(&stores, &config(), "maint", &[]);
    assert!(!none.verified_issue && !none.beta_first && !none.auto_revert);
    stores.verified = true;
    stores.beta = Some(true);
    stores.armed = true;
    let all = facts_with(&stores, &config(), "maint", &[]);
    assert!(all.verified_issue && all.beta_first && all.auto_revert);
    stores.beta = Some(false);
    assert!(!facts_with(&stores, &config(), "maint", &[]).beta_first);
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

#[test]
fn beta_first_is_missing_when_the_project_names_no_release_feed() {
    let mut stores = Fake::quiet();
    stores.beta = Some(true);
    let mut set = config();
    set.release_feed = None;
    assert!(!facts_with(&stores, &set, "maint", &[]).beta_first);
}

struct Feeds {
    asked: std::sync::Mutex<Vec<String>>,
}

impl notchling_engine::machines::release_download::ReleaseDownloads for Feeds {
    fn fetch(&self, url: &str, dest: &std::path::Path, _max: u64) -> Result<(), String> {
        self.asked.lock().unwrap().push(url.to_string());
        let text = "<item><title>Version 2.2.0-beta.1</title><sparkle:version>2.2.0-beta.1</sparkle:version><sparkle:channel>beta</sparkle:channel></item><item><title>Version 2.1.0</title><sparkle:version>2.1.0</sparkle:version></item>";
        std::fs::write(dest, text).map_err(|e| e.to_string())
    }
}

#[test]
fn the_live_store_reads_each_projects_own_feed_and_keeps_it_a_while() {
    let tmp = crate::limits_ops_tests::TempDir::new("facts-feed");
    let feeds = std::sync::Arc::new(Feeds {
        asked: std::sync::Mutex::new(Vec::new()),
    });
    let stores = super::LiveStores::new(
        tmp.path("data"),
        std::sync::Arc::new(notchling_work::github::FakeGitHub::fake()),
        feeds.clone(),
        std::sync::Arc::new(|| NOW),
    );
    let a = stores.beta_ahead("https://a.example/appcast.xml");
    stores.beta_ahead("https://a.example/appcast.xml");
    stores.beta_ahead("https://b.example/appcast.xml");
    assert!(a.is_some());
    assert_eq!(
        *feeds.asked.lock().unwrap(),
        vec![
            "https://a.example/appcast.xml".to_string(),
            "https://b.example/appcast.xml".to_string()
        ]
    );
}
