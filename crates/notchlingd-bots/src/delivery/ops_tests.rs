use crate::delivery_ops::{DeliveryOps, HINT};
use crate::op_group::OpGroup;
use notchling_local_api::{ApiError, Caller, ClientKind, ErrorCode, Tier};
use notchling_work::delivery::source::Source;
use notchling_work::github::{Backoff, Error, FakeGitHub, FakeTransport};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const REPO: &str = include_str!("../../../work/tests/fixtures/github/delivery_repo.json");
const CONFIG: &str = include_str!("../../../work/tests/fixtures/github/delivery_config.json");
const PULLS: &str = include_str!("../../../work/tests/fixtures/github/delivery_pulls.json");
const RUNS: &str = include_str!("../../../work/tests/fixtures/github/delivery_runs.json");
const ISSUE: &str = include_str!("../../../work/tests/fixtures/github/delivery_issue.json");

const NOW: u64 = 1_796_472_000;
const WEEK: u64 = 7 * 86_400;

const REPO_ROUTE: &str = "repos/octo/hello";
const CONTENTS_ROUTE: &str = "repos/octo/hello/contents/.notchling/delivery.json";
const PULLS_ROUTE: &str = "repos/octo/hello/pulls";
const RUNS_ROUTE: &str = "repos/octo/hello/actions/runs";
const ISSUES_ROUTE: &str = "repos/octo/hello/issues";

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let dir =
            std::env::temp_dir().join(format!("nl-delivery-ops-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        Tmp(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Rig {
    gh: Arc<FakeGitHub>,
    tmp: Tmp,
    pub clock: Arc<AtomicU64>,
}

fn rig(tag: &str) -> Rig {
    rig_replacing(tag, "", |_| {})
}

fn rig_replacing(tag: &str, route: &str, replace: impl Fn(&FakeTransport)) -> Rig {
    let gh = Arc::new(FakeGitHub::fake());
    let routes = [
        (REPO_ROUTE, REPO),
        (CONTENTS_ROUTE, CONFIG),
        (PULLS_ROUTE, PULLS),
        (RUNS_ROUTE, RUNS),
        (ISSUES_ROUTE, ISSUE),
    ];
    for (name, body) in routes {
        if name == route {
            replace(gh.transport());
        } else {
            gh.transport().ok(name, body, None);
        }
    }
    Rig {
        gh,
        tmp: Tmp::new(tag),
        clock: Arc::new(AtomicU64::new(NOW)),
    }
}

fn known() -> Vec<(String, String)> {
    vec![("hello-app".to_string(), "octo/hello".to_string())]
}

impl Rig {
    fn delivery(&self, projects: Vec<(String, String)>) -> DeliveryOps {
        let source: Arc<dyn Source> = self.gh.clone();
        let clock = self.clock.clone();
        DeliveryOps::build(
            source,
            self.tmp.path().to_path_buf(),
            Arc::new(move || projects.clone()),
        )
        .with_clock(Arc::new(move || clock.load(Ordering::SeqCst)))
    }
}

fn reason(error: &ApiError) -> String {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

fn hello() -> Value {
    json!({"project": "octo/hello"})
}

#[test]
fn metrics_reads_github_and_keeps_the_snapshot() {
    let rig = rig("metrics");
    let delivery = rig.delivery(Vec::new());
    let reply = delivery.metrics(&hello()).expect("metrics");
    let projects = reply["projects"].as_array().expect("projects");
    assert_eq!(projects.len(), 1);
    assert_eq!(reply["errors"], json!([]));
    let snapshot = &projects[0];
    assert_eq!(snapshot["project"], "octo/hello");
    assert_eq!(snapshot["branch"], "main");
    assert_eq!(snapshot["days"], 30);
    assert_eq!(snapshot["at"], NOW);
    assert_eq!(snapshot["week"], "2026-W49");
    assert_eq!(snapshot["config"]["state"], "valid");
    assert!(snapshot["metrics"]["merged"].as_u64().expect("merged") >= 1);
    assert!(snapshot["notes"].is_array());
    let status = delivery.status(&json!({})).expect("status");
    let rows = status["projects"].as_array().expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["project"], "octo/hello");
    assert_eq!(rows[0]["last"]["at"], NOW);
    assert!(rows[0]["previous"].is_null());
    assert!(rows[0]["trend"].is_null());
    assert!(status.get("hint").is_none());
}

#[test]
fn a_second_week_gives_a_trend() {
    let rig = rig("trend");
    let delivery = rig.delivery(Vec::new());
    let first = delivery.metrics(&hello()).expect("first");
    rig.clock.store(NOW + WEEK, Ordering::SeqCst);
    let second = delivery.metrics(&hello()).expect("second");
    assert_eq!(second["projects"][0]["week"], "2026-W50");
    let before = first["projects"][0]["metrics"]["merged"]
        .as_i64()
        .expect("n");
    let after = second["projects"][0]["metrics"]["merged"]
        .as_i64()
        .expect("n");
    let status = delivery.status(&hello()).expect("status");
    let row = &status["projects"][0];
    assert_eq!(row["last"]["week"], "2026-W50");
    assert_eq!(row["previous"]["week"], "2026-W49");
    assert_eq!(row["trend"]["merged"], after - before);
}

#[test]
fn the_same_week_replaces_the_snapshot() {
    let rig = rig("same-week");
    let delivery = rig.delivery(Vec::new());
    delivery.metrics(&hello()).expect("first");
    delivery.metrics(&hello()).expect("second");
    let status = delivery.status(&hello()).expect("status");
    assert!(status["projects"][0]["previous"].is_null());
}

#[test]
fn another_span_of_days_gives_no_trend() {
    let rig = rig("days");
    let delivery = rig.delivery(Vec::new());
    delivery.metrics(&hello()).expect("first");
    rig.clock.store(NOW + WEEK, Ordering::SeqCst);
    delivery
        .metrics(&json!({"project": "octo/hello", "days": 14}))
        .expect("second");
    let status = delivery.status(&hello()).expect("status");
    let row = &status["projects"][0];
    assert_eq!(row["last"]["days"], 14);
    assert_eq!(row["previous"]["days"], 30);
    assert!(row["trend"].is_null());
}

#[test]
fn days_out_of_range_are_refused() {
    let rig = rig("days-range");
    let delivery = rig.delivery(known());
    for days in [json!(0), json!(91), json!("x"), json!(1.5), json!(-3)] {
        let error = delivery
            .metrics(&json!({"project": "octo/hello", "days": days}))
            .expect_err("refused");
        assert!(matches!(error.code, ErrorCode::BadRequest), "{days}");
        assert_eq!(reason(&error), "bad_value", "{days}");
    }
    assert!(rig.gh.transport().requests().is_empty());
    for days in [1, 90] {
        delivery
            .metrics(&json!({"project": "octo/hello", "days": days}))
            .expect("in range");
    }
}

#[test]
fn no_project_and_no_bot_projects_is_a_plain_error() {
    let rig = rig("no-project");
    let delivery = rig.delivery(Vec::new());
    let error = delivery.metrics(&json!({})).expect_err("no project");
    assert!(matches!(error.code, ErrorCode::BadRequest));
    assert_eq!(reason(&error), "no_project");
    assert!(error.message.contains("--project"));
    assert!(rig.gh.transport().requests().is_empty());
}

#[test]
fn a_project_the_bots_know_is_found_by_its_name() {
    let rig = rig("by-name");
    let delivery = rig.delivery(known());
    let reply = delivery
        .metrics(&json!({"project": "hello-app"}))
        .expect("metrics");
    assert_eq!(reply["projects"][0]["project"], "octo/hello");
}

#[test]
fn a_name_nobody_knows_is_refused() {
    let rig = rig("unknown-name");
    let delivery = rig.delivery(known());
    let error = delivery
        .metrics(&json!({"project": "nothing"}))
        .expect_err("unknown");
    assert_eq!(reason(&error), "no_project");
}

#[test]
fn without_a_project_metrics_reads_every_bot_project() {
    let rig = rig("all-bots");
    let delivery = rig.delivery(vec![
        ("one".to_string(), "octo/hello".to_string()),
        ("two".to_string(), "octo/hello".to_string()),
    ]);
    let reply = delivery.metrics(&json!({})).expect("metrics");
    assert_eq!(reply["projects"].as_array().expect("projects").len(), 1);
}

#[test]
fn a_missing_config_gives_defaults_and_a_note() {
    let rig = rig_replacing("missing", CONTENTS_ROUTE, |t| {
        t.status(CONTENTS_ROUTE, 404, &[]);
    });
    let delivery = rig.delivery(Vec::new());
    let reply = delivery.metrics(&hello()).expect("metrics");
    let snapshot = &reply["projects"][0];
    assert_eq!(snapshot["config"]["state"], "missing");
    assert_eq!(snapshot["branch"], "main");
    let notes = snapshot["notes"].as_array().expect("notes");
    assert!(notes
        .iter()
        .filter_map(Value::as_str)
        .any(|note| note.contains("defaults used")));
}

#[test]
fn a_broken_config_gives_defaults_and_says_why() {
    let rig = rig("broken");
    let gh = Arc::new(FakeGitHub::fake());
    gh.transport().ok(REPO_ROUTE, REPO, None);
    gh.transport().ok(CONTENTS_ROUTE, "not json", None);
    gh.transport().ok(PULLS_ROUTE, PULLS, None);
    gh.transport().ok(RUNS_ROUTE, RUNS, None);
    gh.transport().ok(ISSUES_ROUTE, ISSUE, None);
    let rig = Rig { gh, ..rig };
    let delivery = rig.delivery(Vec::new());
    let reply = delivery.metrics(&hello()).expect("metrics");
    let snapshot = &reply["projects"][0];
    assert_eq!(snapshot["config"]["state"], "broken");
    assert!(snapshot["config"]["problem"].is_string());
    let notes = snapshot["notes"].as_array().expect("notes");
    assert!(notes
        .iter()
        .filter_map(Value::as_str)
        .any(|note| note.contains("broken")));
}

#[test]
fn github_refusing_access_is_forbidden() {
    let rig = rig_replacing("forbidden", REPO_ROUTE, |t| {
        t.fail(REPO_ROUTE, Error::Forbidden);
    });
    let delivery = rig.delivery(Vec::new());
    let error = delivery.metrics(&hello()).expect_err("forbidden");
    assert!(matches!(error.code, ErrorCode::Failed));
    assert_eq!(reason(&error), "forbidden");
    let status = delivery.status(&json!({})).expect("status");
    assert_eq!(status["projects"], json!([]));
}

#[test]
fn a_repository_github_does_not_have_is_not_found() {
    let rig = rig_replacing("not-found", REPO_ROUTE, |t| {
        t.fail(REPO_ROUTE, Error::NotFound);
    });
    let delivery = rig.delivery(Vec::new());
    let error = delivery.metrics(&hello()).expect_err("not found");
    assert_eq!(reason(&error), "not_found");
}

#[test]
fn an_unreachable_github_is_unavailable() {
    let rig = rig_replacing("unavailable", REPO_ROUTE, |t| {
        t.fail(REPO_ROUTE, Error::Timeout);
    });
    let delivery = rig.delivery(Vec::new());
    let error = delivery.metrics(&hello()).expect_err("unavailable");
    assert_eq!(reason(&error), "github_unavailable");
}

#[test]
fn one_failing_project_does_not_hide_the_others() {
    let rig = rig("partial");
    rig.gh
        .transport()
        .fail("repos/octo/broken", Error::Forbidden);
    let delivery = rig.delivery(vec![
        ("hello-app".to_string(), "octo/hello".to_string()),
        ("broken-app".to_string(), "octo/broken".to_string()),
    ]);
    let reply = delivery.metrics(&json!({})).expect("partial");
    assert_eq!(reply["projects"].as_array().expect("projects").len(), 1);
    assert_eq!(reply["projects"][0]["project"], "octo/hello");
    let errors = reply["errors"].as_array().expect("errors");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["project"], "octo/broken");
    assert_eq!(errors[0]["reason"], "forbidden");
    assert!(errors[0]["message"].is_string());
}

#[test]
fn a_rate_limited_issue_read_stops_the_issue_reads() {
    let rig = rig_replacing("rate-limit", ISSUES_ROUTE, |t| {
        t.fail(ISSUES_ROUTE, Error::RateLimited(Backoff::NONE));
    });
    let delivery = rig.delivery(Vec::new());
    let reply = delivery.metrics(&hello()).expect("metrics");
    let asked = rig
        .gh
        .transport()
        .requests()
        .iter()
        .filter(|request| request.path.starts_with("repos/octo/hello/issues/"))
        .count();
    assert_eq!(asked, 1);
    assert_eq!(reply["projects"][0]["complete"], false);
    let notes = reply["projects"][0]["notes"].as_array().expect("notes");
    assert!(notes
        .iter()
        .filter_map(Value::as_str)
        .any(|note| note.contains("not read")));
}

#[test]
fn projects_after_the_time_limit_are_reported_not_read() {
    let rig = rig("out-of-time");
    let delivery = rig
        .delivery(vec![
            ("hello-app".to_string(), "octo/hello".to_string()),
            ("other-app".to_string(), "octo/other".to_string()),
        ])
        .with_budget(std::time::Duration::ZERO);
    let reply = delivery.metrics(&json!({})).expect("partial");
    assert_eq!(reply["projects"].as_array().expect("projects").len(), 1);
    let errors = reply["errors"].as_array().expect("errors");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["project"], "octo/other");
    assert_eq!(errors[0]["reason"], "out_of_time");
}

#[test]
fn the_time_limit_also_counts_after_a_failed_project() {
    let rig = rig_replacing("late", REPO_ROUTE, |t| {
        t.fail(REPO_ROUTE, Error::Timeout);
    });
    let delivery = rig
        .delivery(vec![
            ("hello-app".to_string(), "octo/hello".to_string()),
            ("other-app".to_string(), "octo/other".to_string()),
        ])
        .with_budget(std::time::Duration::ZERO);
    let error = delivery.metrics(&json!({})).expect_err("all failed");
    assert_eq!(reason(&error), "github_unavailable");
    let asked = rig
        .gh
        .transport()
        .requests()
        .iter()
        .filter(|request| request.path.starts_with("repos/octo/other"))
        .count();
    assert_eq!(asked, 0);
}

#[test]
fn every_project_failing_returns_the_first_error() {
    let rig = rig("all-fail");
    rig.gh
        .transport()
        .fail("repos/octo/broken", Error::Forbidden);
    rig.gh.transport().fail("repos/octo/gone", Error::NotFound);
    let delivery = rig.delivery(vec![
        ("one".to_string(), "octo/broken".to_string()),
        ("two".to_string(), "octo/gone".to_string()),
    ]);
    let error = delivery.metrics(&json!({})).expect_err("all fail");
    assert_eq!(reason(&error), "forbidden");
}

#[test]
fn status_on_an_empty_store_says_what_to_run() {
    let rig = rig("empty");
    let delivery = rig.delivery(Vec::new());
    let reply = delivery.status(&json!({})).expect("status");
    assert_eq!(reply["projects"], json!([]));
    assert_eq!(reply["hint"], HINT);
    assert!(rig.gh.transport().requests().is_empty());
}

#[test]
fn status_for_a_project_with_nothing_kept_has_a_null_last() {
    let rig = rig("nothing-kept");
    let delivery = rig.delivery(Vec::new());
    let reply = delivery.status(&hello()).expect("status");
    let row = &reply["projects"][0];
    assert_eq!(row["project"], "octo/hello");
    assert!(row["last"].is_null());
    assert_eq!(reply["hint"], HINT);
}

#[test]
fn status_says_why_the_last_shadow_pass_was_not_complete() {
    let rig = rig("shadow-error");
    let delivery = rig.delivery(Vec::new());
    let why = notchling_locale::delivery::shadow_app_needs_results();
    delivery.bind_shadow_errors(Arc::new(move |project| {
        (project == "octo/hello").then(|| why.to_string())
    }));
    let reply = delivery.status(&hello()).expect("status");
    assert_eq!(reply["projects"][0]["shadowError"], why);
    let text = crate::delivery_cli::delivery_text::status(&reply, NOW);
    assert!(text.contains("Checks and Commit statuses."), "{text}");
    delivery.metrics(&hello()).expect("metrics");
    let kept = delivery.status(&hello()).expect("status");
    assert!(crate::delivery_cli::delivery_text::status(&kept, NOW).contains(why));
    let other = delivery
        .status(&json!({"project": "octo/other"}))
        .expect("status");
    assert!(other["projects"][0].get("shadowError").is_none());
}

#[test]
fn status_lists_a_known_repository_with_a_shadow_error_and_nothing_kept() {
    let rig = rig("shadow-error-listed");
    let delivery = rig.delivery(vec![
        ("one".to_string(), "Octo/Hello".to_string()),
        ("again".to_string(), "octo/hello".to_string()),
        ("two".to_string(), "octo/quiet".to_string()),
    ]);
    delivery.bind_shadow_errors(Arc::new(|project| {
        project
            .eq_ignore_ascii_case("octo/hello")
            .then(|| "no App".to_string())
    }));
    let reply = delivery.status(&json!({})).expect("status");
    let rows = reply["projects"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["project"], "Octo/Hello");
    assert_eq!(rows[0]["shadowError"], "no App");
    assert!(rows[0]["last"].is_null());
    assert_eq!(reply["hint"], HINT);
    let text = crate::delivery_cli::delivery_text::status(&reply, NOW);
    assert!(text.contains("no App"), "{text}");
    delivery.metrics(&hello()).expect("metrics");
    let kept = delivery.status(&json!({})).expect("status");
    let rows = kept["projects"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0]["last"].is_object());
    assert_eq!(rows[0]["shadowError"], "no App");
}

#[test]
fn config_get_reads_one_key() {
    let rig = rig("get-key");
    let delivery = rig.delivery(Vec::new());
    let reply = delivery
        .config_get(&json!({"project": "octo/hello", "key": "size.t0Lines"}))
        .expect("get");
    assert_eq!(reply["project"], "octo/hello");
    assert_eq!(reply["branch"], "main");
    assert_eq!(reply["path"], ".notchling/delivery.json");
    assert_eq!(reply["state"], "valid");
    assert_eq!(reply["value"], 300);
    assert!(reply["hash"].is_string());
    assert!(reply["problem"].is_null());
    assert!(reply.get("edit").is_none());
}

#[test]
fn config_get_without_a_key_reads_the_whole_file() {
    let rig = rig("get-all");
    let delivery = rig.delivery(Vec::new());
    let reply = delivery.config_get(&hello()).expect("get");
    assert_eq!(reply["config"]["size"]["t0Lines"], 300);
    assert_eq!(reply["config"]["main"], "release");
    assert!(reply.get("value").is_none());
}

#[test]
fn config_get_on_a_missing_file_shows_defaults() {
    let rig = rig_replacing("get-missing", CONTENTS_ROUTE, |t| {
        t.status(CONTENTS_ROUTE, 404, &[]);
    });
    let delivery = rig.delivery(Vec::new());
    let reply = delivery.config_get(&hello()).expect("get");
    assert_eq!(reply["state"], "missing");
    assert!(reply["hash"].is_null());
    assert!(reply["config"].is_object());
}

#[test]
fn config_get_needs_a_project() {
    let rig = rig("get-no-project");
    let delivery = rig.delivery(known());
    let error = delivery.config_get(&json!({})).expect_err("no project");
    assert_eq!(reason(&error), "no_project");
}

#[test]
fn config_get_names_a_key_that_is_not_there() {
    let rig = rig("get-no-key");
    let delivery = rig.delivery(Vec::new());
    let error = delivery
        .config_get(&json!({"project": "octo/hello", "key": "size.nope"}))
        .expect_err("no such key");
    assert!(matches!(error.code, ErrorCode::BadRequest));
    assert_eq!(reason(&error), "no_such_key");
}

#[test]
fn config_get_with_a_key_that_is_not_text_is_refused() {
    let rig = rig("get-key-shape");
    let delivery = rig.delivery(Vec::new());
    let error = delivery
        .config_get(&json!({"project": "octo/hello", "key": 3}))
        .expect_err("shape");
    assert_eq!(reason(&error), "bad_value");
}

#[test]
fn config_get_previews_a_change_without_writing() {
    let rig = rig("get-preview");
    let delivery = rig.delivery(Vec::new());
    let reply = delivery
        .config_get(&json!({
            "project": "octo/hello",
            "set": [{"key": "size.t0Lines", "value": "250"}],
        }))
        .expect("preview");
    let edit = &reply["edit"];
    assert_eq!(edit["path"], ".notchling/delivery.json");
    assert!(edit["content"].as_str().expect("content").contains("250"));
    assert_eq!(edit["changes"][0]["key"], "size.t0Lines");
    assert_eq!(edit["changes"][0]["from"], 300);
    assert_eq!(edit["changes"][0]["to"], 250);
    assert_eq!(reply["config"]["size"]["t0Lines"], 300);
    assert_eq!(std::fs::read_dir(rig.tmp.path()).expect("dir").count(), 0);
}

#[test]
fn config_get_takes_a_number_as_a_value() {
    let rig = rig("get-number");
    let delivery = rig.delivery(Vec::new());
    let reply = delivery
        .config_get(&json!({
            "project": "octo/hello",
            "set": [{"key": "size.t1Files", "value": 25}],
        }))
        .expect("preview");
    assert_eq!(reply["edit"]["changes"][0]["to"], 25);
}

#[test]
fn a_set_that_is_not_a_list_of_pairs_is_refused() {
    let rig = rig("set-shape");
    let delivery = rig.delivery(Vec::new());
    for set in [
        json!("size.t0Lines=250"),
        json!([{"key": "size.t0Lines"}]),
        json!([{"value": "1"}]),
        json!([{"key": "", "value": "1"}]),
    ] {
        let error = delivery
            .config_get(&json!({"project": "octo/hello", "set": set}))
            .expect_err("shape");
        assert_eq!(reason(&error), "bad_value", "{set}");
    }
}

#[test]
fn each_way_an_edit_fails_has_its_own_reason() {
    let rig = rig("edit-errors");
    let delivery = rig.delivery(Vec::new());
    let cases = [
        ("version", "2", "read_only"),
        ("nope", "1", "no_such_key"),
        ("size.nope", "1", "no_such_key"),
        ("a.b.c", "1", "no_such_key"),
        ("size.t0Lines", "abc", "bad_value"),
    ];
    for (key, value, why) in cases {
        let error = delivery
            .config_get(&json!({
                "project": "octo/hello",
                "set": [{"key": key, "value": value}],
            }))
            .expect_err(key);
        assert!(matches!(error.code, ErrorCode::BadRequest), "{key}");
        assert_eq!(reason(&error), why, "{key}");
    }
}

#[test]
fn editing_a_file_that_cannot_be_read_says_so() {
    let rig = rig("edit-unreadable");
    let gh = Arc::new(FakeGitHub::fake());
    gh.transport().ok(REPO_ROUTE, REPO, None);
    gh.transport().ok(CONTENTS_ROUTE, "not json", None);
    let rig = Rig { gh, ..rig };
    let delivery = rig.delivery(Vec::new());
    let plain = delivery.config_get(&hello()).expect("get");
    assert_eq!(plain["state"], "broken");
    assert!(plain["problem"].is_string());
    let error = delivery
        .config_get(&json!({
            "project": "octo/hello",
            "set": [{"key": "size.t0Lines", "value": "250"}],
        }))
        .expect_err("unreadable");
    assert_eq!(reason(&error), "unreadable");
}

#[test]
fn config_set_returns_the_new_file_and_writes_nothing() {
    let rig = rig("set");
    let delivery = rig.delivery(Vec::new());
    let reply = delivery
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [{"key": "size.t0Lines", "value": "250"}],
        }))
        .expect("set");
    assert_eq!(reply["project"], "octo/hello");
    assert_eq!(reply["branch"], "main");
    assert_eq!(reply["path"], ".notchling/delivery.json");
    assert!(reply["content"].as_str().expect("content").contains("250"));
    assert_eq!(reply["changes"][0]["key"], "size.t0Lines");
    assert_eq!(reply["changes"][0]["to"], 250);
    assert_eq!(reply["base"]["state"], "valid");
    assert!(reply["base"]["hash"].is_string());
    assert!(reply["unknown"].is_array());
    assert_eq!(std::fs::read_dir(rig.tmp.path()).expect("dir").count(), 0);
}

#[test]
fn config_set_on_a_missing_file_starts_from_defaults() {
    let rig = rig_replacing("set-missing", CONTENTS_ROUTE, |t| {
        t.status(CONTENTS_ROUTE, 404, &[]);
    });
    let delivery = rig.delivery(Vec::new());
    let reply = delivery
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [
                {"key": "approvers", "value": ["octocat"]},
                {"key": "size.t0Lines", "value": "250"},
            ],
        }))
        .expect("set");
    assert_eq!(reply["base"]["state"], "missing");
    assert!(reply["base"]["hash"].is_null());
    assert!(reply["content"].as_str().expect("content").contains("250"));
}

#[test]
fn config_set_with_nothing_to_change_is_refused() {
    let rig = rig("set-empty");
    let delivery = rig.delivery(Vec::new());
    for args in [
        json!({"project": "octo/hello"}),
        json!({"project": "octo/hello", "changes": []}),
    ] {
        let error = delivery.config_set(&args).expect_err("empty");
        assert_eq!(reason(&error), "bad_value");
    }
}

#[test]
fn config_set_refuses_a_key_that_cannot_change() {
    let rig = rig("set-readonly");
    let delivery = rig.delivery(Vec::new());
    let error = delivery
        .config_set(&json!({
            "project": "octo/hello",
            "changes": [{"key": "version", "value": "2"}],
        }))
        .expect_err("read only");
    assert_eq!(reason(&error), "read_only");
}

#[test]
fn the_group_answers_its_four_ops_and_no_others() {
    let rig = rig("group");
    let delivery = rig.delivery(Vec::new());
    for op in [
        "delivery.metrics",
        "delivery.status",
        "delivery.config.get",
        "delivery.config.set",
    ] {
        assert!(delivery.spec(op).is_some(), "{op}");
    }
    assert!(delivery.spec("delivery.nope").is_none());
    assert!(delivery.spec("delivery").is_none());
}

#[test]
fn the_group_dispatches_each_op() {
    let rig = rig("dispatch");
    let delivery = rig.delivery(Vec::new());
    let caller = agent();
    let status = delivery
        .call(&caller, "delivery.status", &json!({}))
        .expect("status");
    assert!(status["projects"].is_array());
    let got = delivery
        .call(&caller, "delivery.config.get", &hello())
        .expect("get");
    assert_eq!(got["state"], "valid");
    let metrics = delivery
        .call(&caller, "delivery.metrics", &hello())
        .expect("metrics");
    assert_eq!(metrics["projects"][0]["project"], "octo/hello");
    let set = delivery
        .call(
            &caller,
            "delivery.config.set",
            &json!({
                "project": "octo/hello",
                "changes": [{"key": "size.t0Lines", "value": "250"}],
            }),
        )
        .expect("set");
    assert!(set["content"].is_string());
    assert!(delivery.call(&caller, "delivery.nope", &json!({})).is_err());
}
