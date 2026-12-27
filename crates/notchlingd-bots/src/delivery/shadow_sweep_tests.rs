use super::{results_granted, ShadowApp, ShadowSweep, EVERY_SECS, MAX_PULLS};
use crate::bots_loop::Sweep;
use crate::delivery_facts::{LiveStores, Stores};
use crate::delivery_host::WOULD_ASK_TOLD;
use crate::delivery_train::rig_tests::{config_text, landing_rig, pull, rig, Rig};
use crate::delivery_train::TrainSweep;
use crate::switches::SwitchFlag;
use notchling_locale::delivery as words;
use notchling_work::delivery::config::Config;
use notchling_work::delivery::shadow::{self, End};
use notchling_work::delivery::train::github::Jwt;
use notchling_work::delivery::train::history::Event;
use notchling_work::delivery::train::host::HostError;
use notchling_work::github::write::{WriteResponse, WriteTransport};
use notchling_work::github::write_fake::FAKE_TOKEN;
use notchling_work::github::{installs, Error, FakeGitHub, Repo};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

const MAIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn head(number: u64) -> String {
    format!("{number:040x}")
}

fn row(number: u64) -> Value {
    json!({
        "number": number,
        "draft": false,
        "head": {"sha": head(number), "ref": format!("agent/{number}"), "repo": {"full_name": "octo/hello"}},
        "base": {"ref": "main"},
        "user": {"login": "someone"},
    })
}

#[derive(Default)]
struct GitHub {
    pulls: Mutex<Vec<Value>>,
    ends: Mutex<BTreeMap<u64, Value>>,
    refused: Mutex<Vec<String>>,
    calls: Mutex<Vec<(String, String)>>,
    minted: Mutex<Vec<Value>>,
    lacks: Mutex<Vec<&'static str>>,
}

impl GitHub {
    fn open(&self, rows: Vec<Value>) {
        *self.pulls.lock().expect("lock") = rows;
    }

    fn refuse(&self, path: &str) {
        self.refused.lock().expect("lock").push(path.to_string());
    }

    fn calls(&self) -> Vec<(String, String)> {
        self.calls.lock().expect("lock").clone()
    }
}

fn reply(status: u16, body: Value) -> Result<WriteResponse, Error> {
    Ok(WriteResponse {
        status,
        body: body.to_string().into_bytes(),
    })
}

impl WriteTransport for GitHub {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
        _: &str,
    ) -> Result<WriteResponse, Error> {
        self.calls
            .lock()
            .expect("lock")
            .push((method.to_string(), path.to_string()));
        if path.ends_with("/installation") {
            return reply(200, json!({"id": 42}));
        }
        if path.starts_with("/app/") {
            self.minted
                .lock()
                .expect("lock")
                .extend(body.map(|b| b["permissions"].clone()));
            let lacks = self.lacks.lock().expect("lock").clone();
            if lacks
                .iter()
                .any(|name| body.is_some_and(|b| !b["permissions"][*name].is_null()))
            {
                return reply(422, json!({"message": "permissions not granted"}));
            }
            let expires = notchling_engine::bridge::net::files::iso8601(
                (crate::acting_ops::now_ms() as i64) + 3_600_000,
            );
            return reply(201, json!({"token": FAKE_TOKEN, "expires_at": expires}));
        }
        if self
            .refused
            .lock()
            .expect("lock")
            .iter()
            .any(|r| path.contains(r.as_str()))
        {
            return reply(403, json!({"message": "Resource not accessible"}));
        }
        let tail = path.strip_prefix("/repos/octo/hello").unwrap_or(path);
        if tail == "/git/ref/heads/main" {
            return reply(200, json!({"object": {"sha": MAIN}}));
        }
        if tail.starts_with("/pulls?") {
            let rows = self.pulls.lock().expect("lock").clone();
            let page = tail
                .rsplit("&page=")
                .next()
                .and_then(|p| p.parse::<usize>().ok())
                .unwrap_or(1);
            let shown: Vec<Value> = rows.into_iter().skip((page - 1) * 100).take(100).collect();
            return reply(200, Value::Array(shown));
        }
        if tail.contains("/files?") {
            return reply(200, json!([{"filename": "src/a.rs", "additions": 1}]));
        }
        if tail.contains("/statuses") {
            return reply(200, json!([]));
        }
        if tail.contains("/check-runs") {
            return reply(200, json!({"check_runs": []}));
        }
        if let Some(number) = tail
            .strip_prefix("/pulls/")
            .and_then(|n| n.parse::<u64>().ok())
        {
            let ended = self.ends.lock().expect("lock").get(&number).cloned();
            return reply(
                200,
                ended.unwrap_or_else(
                    || json!({"commits": 1, "state": "open", "head": {"sha": head(number)}}),
                ),
            );
        }
        reply(404, json!({}))
    }
}

struct Local;

impl Stores for Local {
    fn now(&self) -> u64 {
        0
    }

    fn bot_review(
        &self,
        _: &notchling_work::github::Repo,
        _: u64,
        _: &str,
    ) -> Result<Option<notchling_work::bots::review_state::ReviewRow>, crate::delivery_facts::Unread>
    {
        Ok(None)
    }
    fn records(&self) -> notchling_engine::delegate::record::Records {
        Default::default()
    }

    fn events(&self, _: &str) -> Option<Vec<Event>> {
        Some(Vec::new())
    }

    fn reverts_armed(&self, _: &str, _: &Config, _: &[Event]) -> bool {
        false
    }
}

struct Signer {
    ask: bool,
}

impl Jwt for Signer {
    fn jwt(&self, _: &Repo) -> Result<Zeroizing<String>, HostError> {
        if self.ask {
            Err(HostError::Refused(WOULD_ASK_TOLD.into()))
        } else {
            Ok(Zeroizing::new("jwt".to_string()))
        }
    }
}

struct Setup {
    rig: Rig,
    github: Arc<GitHub>,
    switches: [Arc<SwitchFlag>; 2],
    sweep: ShadowSweep,
}

impl Setup {
    fn repo(&self) -> Repo {
        self.rig.repo()
    }

    fn pass(&self) {
        self.sweep.pass(&self.repo());
    }

    fn later(&self) {
        self.rig.clock.fetch_add(EVERY_SECS, Ordering::SeqCst);
        self.pass();
    }

    fn rows(&self) -> Vec<shadow::Entry> {
        shadow::entries(self.rig.tmp.path(), None).expect("rows")
    }

    fn last(&self) -> crate::delivery_train::shadow_sweep::LastPass {
        self.rig.train.shadow_pass_of(None).expect("a pass").1
    }

    fn counted(&self) -> u64 {
        shadow::report(self.rig.tmp.path(), None, self.rig.train.now())
            .expect("report")
            .passes
    }
}

fn setup_with(tag: &str, app: Option<ShadowApp>, ask: bool) -> Setup {
    let rig = rig(tag, Vec::new(), 3);
    let github = Arc::new(GitHub::default());
    let on = || SwitchFlag::in_memory("test", "off", true);
    let switches = [on(), on()];
    let sweep = ShadowSweep::new(
        rig.train.clone(),
        Arc::new(move |_| app.clone()),
        Arc::new(move |_| Arc::new(Signer { ask }) as Arc<dyn Jwt>),
        github.clone(),
        Arc::new(|_| Arc::new(Local) as Arc<dyn Stores>),
        switches.clone(),
    );
    Setup {
        rig,
        github,
        switches,
        sweep,
    }
}

fn app() -> ShadowApp {
    ShadowApp {
        id: "1".into(),
        key: "key".into(),
        results: Vec::new(),
    }
}

fn setup(tag: &str, numbers: &[u64]) -> Setup {
    let made = setup_with(tag, Some(app()), false);
    made.github.open(numbers.iter().map(|n| row(*n)).collect());
    made
}

#[test]
fn the_shadow_is_separate_and_records_with_train_and_merge_off() {
    let made = setup("sweep-off", &[1]);
    assert!(!made.rig.train.switch().is_on());
    assert!(!made.rig.train.merge_switch("octo/hello").is_on());
    made.sweep.sweep(0);
    let rows = made.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].pull, rows[0].end), (1, End::Open));
    assert!(!rows[0].because.is_empty() && rows[0].full.is_some());
    assert_eq!(made.counted(), 1);
    assert!(made.last().complete, "{:?}", made.last());
    for (method, path) in made.github.calls() {
        let token = method == "POST" && path.ends_with("/access_tokens");
        assert!(method == "GET" || token, "{method} {path}");
    }
    for asked in made.github.minted.lock().expect("lock").iter() {
        let asked = asked.as_object().expect("permissions");
        assert!(asked.values().all(|v| v == "read"), "{asked:?}");
        assert!(!asked.contains_key("checks"));
    }
    assert_eq!(made.rig.host.with(|s| s.calls), 0);
}

#[test]
fn a_draft_is_not_recorded() {
    let made = setup("sweep-draft", &[]);
    let mut draft = row(1);
    draft["draft"] = json!(true);
    made.github.open(vec![draft]);
    made.pass();
    assert!(made.rows().is_empty());
    assert!(made.last().complete);
}

#[test]
fn a_key_that_would_ask_records_nothing_and_says_why() {
    let made = setup_with("sweep-ask", Some(app()), true);
    made.github.open(vec![row(1)]);
    made.pass();
    assert!(made.rows().is_empty());
    let last = made.last();
    assert!(!last.complete);
    assert_eq!(last.error.as_deref(), Some(WOULD_ASK_TOLD));
    assert_eq!(made.counted(), 0);
}

#[test]
fn without_any_app_nothing_is_read_and_the_reason_says_so() {
    let made = setup_with("sweep-noapp", None, false);
    made.pass();
    assert!(made.rows().is_empty());
    assert!(made.github.calls().is_empty());
    let why = made.last().error.expect("why");
    assert!(
        why.contains(&words::shadow_no_app(
            notchling_work::delivery::config::FILE
        )),
        "{why}"
    );
}

#[test]
fn with_the_bots_or_the_vault_off_nothing_is_read() {
    for off in 0..2 {
        let made = setup("sweep-switch", &[1]);
        made.switches[off].set(false);
        made.sweep.sweep(0);
        assert!(made.github.calls().is_empty());
        assert!(made.rows().is_empty());
    }
}

#[test]
fn what_was_merged_or_closed_is_settled_on_the_next_pass() {
    let made = setup("sweep-end", &[1, 2, 3]);
    made.pass();
    made.github.open(vec![row(3)]);
    let mut ends = made.github.ends.lock().expect("lock");
    ends.insert(
        1,
        json!({"state": "closed", "merged": true, "head": {"sha": head(1)}}),
    );
    ends.insert(
        2,
        json!({"state": "closed", "merged": false, "head": {"sha": head(2)}}),
    );
    drop(ends);
    made.later();
    let rows = made.rows();
    let end = |n: u64| rows.iter().find(|r| r.pull == n).expect("row").end;
    assert_eq!(end(1), End::Merged);
    assert_eq!(end(2), End::Closed);
    assert_eq!(end(3), End::Open);
}

#[test]
fn a_pull_that_ended_on_another_head_is_not_compared() {
    let made = setup("sweep-other-head", &[1, 2]);
    made.pass();
    made.github.open(Vec::new());
    let mut ends = made.github.ends.lock().expect("lock");
    ends.insert(
        1,
        json!({"state": "closed", "merged": true, "head": {"sha": head(9)}}),
    );
    ends.insert(
        2,
        json!({"state": "closed", "merged": true, "head": {"sha": head(2)}}),
    );
    drop(ends);
    made.later();
    let ended: Vec<(u64, End)> = made.rows().iter().map(|r| (r.pull, r.end)).collect();
    assert_eq!(ended, [(2, End::Merged)]);
}

#[test]
fn a_pull_that_left_the_list_but_is_still_open_stays_open() {
    let made = setup("sweep-still-open", &[1]);
    made.pass();
    made.github.open(Vec::new());
    made.later();
    assert_eq!(made.rows()[0].end, End::Open);
}

#[test]
fn one_pull_that_cannot_be_read_leaves_the_others_and_the_day_does_not_count() {
    let made = setup("sweep-one-bad", &[1, 2]);
    made.github.refuse("/pulls/1/files");
    made.pass();
    let rows = made.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].pull, 2);
    let last = made.last();
    assert!(!last.complete);
    assert!(last.error.expect("why").starts_with("#1: "));
    assert_eq!(made.counted(), 0);
}

#[test]
fn check_runs_that_are_refused_name_the_checks_permission() {
    let made = setup("sweep-checks", &[1]);
    made.github.refuse("/check-runs");
    made.pass();
    assert!(made.rows().is_empty());
    let why = made.last().error.expect("why");
    assert!(why.contains(words::shadow_needs_checks()), "{why}");
    assert_eq!(made.counted(), 0);
}

#[test]
fn links_that_cannot_be_read_are_no_judgement_and_the_day_does_not_count() {
    let made = setup("sweep-links", &[1]);
    let limited = Arc::new(FakeGitHub::fake());
    let stores: Arc<dyn Stores> = Arc::new(LiveStores::new(
        made.rig.tmp.path().to_path_buf(),
        limited,
        Arc::new(|| 0),
    ));
    let sweep = ShadowSweep::new(
        made.rig.train.clone(),
        Arc::new(|_| Some(app())),
        Arc::new(|_| Arc::new(Signer { ask: false }) as Arc<dyn Jwt>),
        made.github.clone(),
        Arc::new(move |_| stores.clone()),
        made.switches.clone(),
    );
    sweep.pass(&made.repo());
    assert!(made.rows().is_empty(), "{:?}", made.rows());
    assert!(!made.last().complete);
    assert!(made.last().error.expect("why").starts_with("#1: "));
    assert_eq!(made.counted(), 0);
}

#[test]
fn the_delivery_app_of_the_file_is_asked_for_the_check_results_too() {
    let made = setup_with("sweep-file-app", None, false);
    let mut config: Value =
        serde_json::from_str(&config_text(3)).expect("the rig's config is JSON");
    config["deliveryAppId"] = json!("77");
    config["deliveryAppKey"] = json!("delivery-key");
    *made.rig.source.config.lock().expect("lock") = Some(config.to_string());
    made.github.open(vec![row(1)]);
    made.pass();
    assert!(made.last().complete, "{:?}", made.last());
    let minted = made.github.minted.lock().expect("lock");
    assert!(!minted.is_empty());
    for asked in minted.iter() {
        assert_eq!(asked["checks"], "read", "{asked}");
        assert_eq!(asked["statuses"], "read", "{asked}");
    }
}

#[test]
fn a_token_refused_for_a_permission_names_what_the_app_may_lack() {
    let results = ShadowApp {
        results: vec!["checks", "statuses"],
        ..app()
    };
    for (app, lacks, told) in [
        (
            results,
            "checks",
            "The GitHub App needs read access to Checks and Commit statuses.",
        ),
        (
            app(),
            "issues",
            "The GitHub App needs read access to Contents, Issues and Pull requests.",
        ),
    ] {
        let made = setup_with(&format!("sweep-lacks-{lacks}"), Some(app), false);
        made.github.lacks.lock().expect("lock").push(lacks);
        made.github.open(vec![row(1)]);
        made.pass();
        assert!(!made.last().complete);
        assert_eq!(made.last().error.as_deref(), Some(told));
        let kept = made.rig.train.shadow_error_of("octo/hello");
        assert_eq!(kept.as_deref(), Some(told));
        assert_eq!(made.rig.train.shadow_error_of("octo/other"), None);
    }
}

#[test]
fn a_refused_token_of_the_reads_names_the_permissions_too() {
    let told = super::unread(&Error::Status(422));
    assert_eq!(told, words::shadow_app_needs_basics());
    assert_eq!(super::unread(&Error::Status(500)), "GitHub answered 500");
}

#[test]
fn the_facts_are_read_as_the_app_the_pulls_are_read_as() {
    let made = setup("sweep-same-app", &[1]);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let lent = Arc::new(Mutex::new(Vec::new()));
    let (seen, taken) = (asked.clone(), lent.clone());
    let repo = made.repo();
    let sweep = ShadowSweep::new(
        made.rig.train.clone(),
        Arc::new(|_| Some(app())),
        Arc::new(move |app| {
            seen.lock().expect("lock").push(app.id.clone());
            Arc::new(Signer { ask: false }) as Arc<dyn Jwt>
        }),
        made.github.clone(),
        Arc::new(move |tokens| {
            let token = tokens.token(&repo).and_then(Result::ok);
            taken
                .lock()
                .expect("lock")
                .push(token.map(|t| t.to_string()));
            Arc::new(Local) as Arc<dyn Stores>
        }),
        made.switches.clone(),
    );
    sweep.pass(&made.repo());
    assert_eq!(*asked.lock().expect("lock"), ["1"]);
    assert_eq!(*lent.lock().expect("lock"), [Some(FAKE_TOKEN.to_string())]);
}

#[test]
fn two_passes_within_ten_minutes_read_github_once() {
    let made = setup("sweep-rate", &[1]);
    made.pass();
    let first = made.github.calls().len();
    made.rig.clock.fetch_add(EVERY_SECS - 1, Ordering::SeqCst);
    made.pass();
    assert_eq!(made.github.calls().len(), first);
    made.rig.clock.fetch_add(1, Ordering::SeqCst);
    made.pass();
    assert!(made.github.calls().len() > first);
}

#[test]
fn a_list_longer_than_the_limit_is_an_incomplete_pass() {
    let numbers: Vec<u64> = (1..=MAX_PULLS as u64 + 1).collect();
    let made = setup("sweep-cut", &numbers);
    made.pass();
    assert_eq!(made.rows().len(), MAX_PULLS);
    assert!(!made.last().complete);
    assert_eq!(made.counted(), 0);
}

#[test]
fn results_count_as_granted_only_when_the_installation_row_has_them() {
    let row = |account: &str, permissions: Value| installs::Row {
        account: account.into(),
        permissions,
        ..Default::default()
    };
    let granted = |row: installs::Row| results_granted(&[row], "octo");
    assert_eq!(granted(row("Octo", json!({"checks": "read"}))), ["checks"]);
    assert_eq!(
        granted(row("octo", json!({"checks": "write", "statuses": "read"}))),
        ["checks", "statuses"]
    );
    assert!(granted(row("octo", json!({"contents": "read"}))).is_empty());
    assert!(granted(row("other", json!({"checks": "read"}))).is_empty());
    let paused = installs::Row {
        suspended: true,
        ..row("octo", json!({"checks": "read"}))
    };
    assert!(granted(paused).is_empty());
}

#[test]
fn a_sweep_with_the_train_off_reads_nothing_and_records_nothing() {
    let rig = landing_rig("sweep-train-off", vec![pull(1)], 3);
    assert!(!rig.train.switch().is_on());
    TrainSweep::new(rig.train.clone()).sweep(0);
    assert_eq!(rig.host.with(|s| s.calls), 0);
    assert!(shadow::entries(rig.tmp.path(), None)
        .expect("rows")
        .is_empty());
    assert!(rig.host.with(|s| s.landed.is_empty() && s.built.is_empty()));
}
