use crate::delivery_cli::delivery_text::{self, NOT_WRITTEN};
use crate::delivery_cli::{
    parse, request, shown, wait_for, Action, Args, PROPOSE_WAIT, USAGE, WAIT,
};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::path::PathBuf;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

fn args(action: Action) -> Args {
    Args {
        action,
        project: None,
        json: false,
        socket: None,
    }
}

fn parsed(line: &str) -> Args {
    parse(&words(line)).expect(line)
}

fn refused(line: &str) -> String {
    parse(&words(line)).expect_err(line)
}

#[test]
fn metrics_takes_no_options() {
    assert_eq!(parsed("metrics"), args(Action::Metrics { days: None }));
}

#[test]
fn metrics_takes_a_project_days_json_and_a_socket() {
    let got = parsed("metrics --project octo/hello --days 7 --json --socket /tmp/n.sock");
    assert_eq!(got.action, Action::Metrics { days: Some(7) });
    assert_eq!(got.project.as_deref(), Some("octo/hello"));
    assert!(got.json);
    assert_eq!(got.socket, Some(PathBuf::from("/tmp/n.sock")));
}

#[test]
fn days_is_a_number_from_one_to_ninety() {
    assert_eq!(
        parsed("metrics --days 1").action,
        Action::Metrics { days: Some(1) }
    );
    assert_eq!(
        parsed("metrics --days 90").action,
        Action::Metrics { days: Some(90) }
    );
    for line in [
        "metrics --days 0",
        "metrics --days 91",
        "metrics --days x",
        "metrics --days 1.5",
    ] {
        assert!(
            refused(line).contains("--days needs a number from 1 to 90"),
            "{line}"
        );
    }
}

#[test]
fn days_goes_only_with_metrics() {
    for line in [
        "status --days 7",
        "config get --project octo/hello --days 7",
        "config set size.t0Lines 250 --project octo/hello --days 7",
    ] {
        assert!(refused(line).contains("only with metrics"), "{line}");
    }
}

#[test]
fn status_takes_an_optional_project() {
    assert_eq!(parsed("status"), args(Action::Status));
    assert_eq!(
        parsed("status --project octo/hello").project.as_deref(),
        Some("octo/hello")
    );
}

#[test]
fn config_get_takes_an_optional_key_and_needs_a_project() {
    let whole = parsed("config get --project octo/hello");
    assert_eq!(whole.action, Action::ConfigGet { key: None });
    let one = parsed("config get size.t0Lines --project octo/hello");
    assert_eq!(
        one.action,
        Action::ConfigGet {
            key: Some("size.t0Lines".to_string())
        }
    );
    assert!(refused("config get").contains("--project is needed"));
    assert!(refused("config get size.t0Lines").contains("--project is needed"));
}

#[test]
fn config_set_takes_a_key_and_a_value_and_needs_a_project() {
    let got = parsed("config set size.t0Lines 250 --project octo/hello");
    assert_eq!(
        got.action,
        Action::ConfigSet {
            key: "size.t0Lines".to_string(),
            value: "250".to_string()
        }
    );
    assert!(refused("config set size.t0Lines 250").contains("--project is needed"));
    assert_eq!(
        refused("config set size.t0Lines --project octo/hello"),
        USAGE
    );
    assert_eq!(refused("config set --project octo/hello"), USAGE);
    assert_eq!(refused("config set a b c --project octo/hello"), USAGE);
}

#[test]
fn config_propose_takes_pairs_and_asks_the_propose_op() {
    let got = parsed("config propose size.t0Lines 250 train.batch 2 --project octo/hello");
    assert_eq!(
        got.action,
        Action::ConfigPropose {
            pairs: vec![
                ("size.t0Lines".to_string(), "250".to_string()),
                ("train.batch".to_string(), "2".to_string()),
            ]
        }
    );
    let (op, body) = request(&got);
    assert_eq!(op, ops::DELIVERY_CONFIG_PROPOSE);
    assert_eq!(body["project"], "octo/hello");
    assert_eq!(
        body["changes"][1],
        json!({"key": "train.batch", "value": "2"})
    );
    assert!(refused("config propose size.t0Lines 250").contains("--project is needed"));
    assert_eq!(
        refused("config propose size.t0Lines --project octo/hello"),
        USAGE
    );
    assert_eq!(refused("config propose --project octo/hello"), USAGE);
}

#[test]
fn config_propose_text_names_the_pull_request_and_that_the_default_branch_is_unchanged() {
    let reply = json!({
        "project": "octo/hello",
        "adopt": false,
        "pull": {"number": 7, "url": "https://github.com/octo/hello/pull/7", "base": "main"},
        "changes": [{"key": "size.t0Lines", "from": 300, "to": 250}],
    });
    let text = delivery_text::config_propose(&reply);
    assert!(text.starts_with(
        "Opened a pull request for delivery.json: https://github.com/octo/hello/pull/7"
    ));
    assert!(text.contains("size.t0Lines: 300 -> 250"));
    assert!(text.contains("The default branch (main) is unchanged."));
}

#[test]
fn anything_else_is_the_usage() {
    for line in [
        "",
        "nope",
        "metrics extra",
        "config",
        "config nope",
        "status now",
    ] {
        assert_eq!(refused(line), USAGE, "{line:?}");
    }
    assert!(parse(&words("--help")).expect_err("help").contains("Usage"));
    assert!(parse(&words("metrics --bogus")).is_err());
}

#[test]
fn the_usage_names_all_four_commands() {
    for line in [
        "notchling delivery metrics",
        "notchling delivery status",
        "notchling delivery config get",
        "notchling delivery config set",
    ] {
        assert!(USAGE.contains(line), "{line}");
    }
}

#[test]
fn requests_name_the_op_and_carry_only_what_was_given() {
    let (op, body) = request(&args(Action::Metrics { days: None }));
    assert_eq!(op, ops::DELIVERY_METRICS);
    assert_eq!(body, json!({}));
    let mut with = args(Action::Metrics { days: Some(7) });
    with.project = Some("octo/hello".to_string());
    let (op, body) = request(&with);
    assert_eq!(op, ops::DELIVERY_METRICS);
    assert_eq!(body, json!({"project": "octo/hello", "days": 7}));
    let (op, body) = request(&args(Action::Status));
    assert_eq!(op, ops::DELIVERY_STATUS);
    assert_eq!(body, json!({}));
}

#[test]
fn config_get_asks_for_one_key_or_all() {
    let mut get = args(Action::ConfigGet { key: None });
    get.project = Some("octo/hello".to_string());
    let (op, body) = request(&get);
    assert_eq!(op, ops::DELIVERY_CONFIG_GET);
    assert_eq!(body, json!({"project": "octo/hello"}));
    get.action = Action::ConfigGet {
        key: Some("size.t0Lines".to_string()),
    };
    let (_, body) = request(&get);
    assert_eq!(
        body,
        json!({"project": "octo/hello", "key": "size.t0Lines"})
    );
}

#[test]
fn config_set_only_previews_through_the_read_op() {
    let mut set = args(Action::ConfigSet {
        key: "size.t0Lines".to_string(),
        value: "250".to_string(),
    });
    set.project = Some("octo/hello".to_string());
    let (op, body) = request(&set);
    assert_eq!(op, ops::DELIVERY_CONFIG_GET);
    assert_eq!(
        body,
        json!({
            "project": "octo/hello",
            "set": [{"key": "size.t0Lines", "value": "250"}],
        })
    );
}

#[test]
fn json_output_is_the_reply_itself() {
    let reply = json!({"projects": [], "errors": []});
    let mut want = args(Action::Metrics { days: None });
    want.json = true;
    let text = shown(&want, &reply, 0);
    assert_eq!(serde_json::from_str::<Value>(&text).expect("json"), reply);
}

fn metrics_reply() -> Value {
    json!({
        "projects": [{
            "project": "octo/hello",
            "branch": "main",
            "days": 30,
            "week": "2026-W49",
            "metrics": {
                "merged": 8,
                "throughput": [
                    {"week": "2026-W48", "merged": 3},
                    {"week": "2026-W49", "merged": 5},
                ],
                "prToMerge": {"count": 5, "p50": 3240, "p90": 55800},
                "issueToMerge": {"count": 0},
                "ci": [{"workflow": "rust", "runs": 4, "p50": 600, "p90": 1500}],
                "flake": {"rate": 0.25, "flaky": 1, "pairs": 4},
                "mainRed": {"count": 2, "shas": ["abc", "def"]},
                "mainCancelled": 1,
                "prsPerIssue": {"ratio": 1.5, "linked": 3, "unlinked": 2},
                "followUps": {"rate": 0.1, "count": 1, "of": 10, "windowDays": 7},
            },
            "notes": ["no .notchling/delivery.json: defaults used"],
        }],
        "errors": [{
            "project": "octo/gone",
            "reason": "not_found",
            "message": "GitHub has no such repository.",
        }],
    })
}

#[test]
fn metrics_text_lists_each_number_on_its_own_line() {
    let text = delivery_text::metrics(&metrics_reply());
    let lines: Vec<&str> = text.lines().collect();
    for want in [
        "octo/hello on main: the last 30 days, read in 2026-W49",
        "  Merged: 8",
        "    2026-W48  3",
        "    2026-W49  5",
        "  Pull request to merge: p50 0.9 h  p90 15.5 h  (5 samples)",
        "  Issue to merge: no data",
        "    rust  4 runs  p50 10 min  p90 25 min",
        "  Flaky: 25.0% (1 of 4 checked)",
        "  Default branch red: 2  abc, def",
        "  Default branch cancelled: 1",
        "  Pull requests per issue: 1.5 (3 linked, 2 with no issue)",
        "  Follow-up fixes: 10.0% (1 of 10 within 7 days)",
        "  Note: no .notchling/delivery.json: defaults used",
        "octo/gone: not read. GitHub has no such repository.",
    ] {
        assert!(lines.contains(&want), "{want}\n{text}");
    }
}

#[test]
fn metrics_text_for_a_quiet_project_says_so() {
    let reply = json!({
        "projects": [{
            "project": "octo/hello",
            "branch": "main",
            "days": 1,
            "week": "2026-W49",
            "metrics": {
                "merged": 0,
                "throughput": [],
                "prToMerge": {"count": 0},
                "issueToMerge": {"count": 0},
                "ci": [],
                "flake": {"rate": null, "flaky": 0, "pairs": 0},
                "mainRed": {"count": 0, "shas": []},
                "mainCancelled": 0,
                "prsPerIssue": {"ratio": null, "linked": 0, "unlinked": 0},
                "followUps": {"rate": null, "count": 0, "of": 0, "windowDays": 7},
            },
            "notes": [],
        }],
        "errors": [],
    });
    let text = delivery_text::metrics(&reply);
    assert!(text.contains("the last 1 day, read in"));
    assert!(text.contains("  CI time: no finished runs"));
    assert!(text.contains("  Flaky: no data (0 of 0 checked)"));
    assert!(text.contains("  Default branch red: 0"));
    assert!(text.contains("  Pull requests per issue: no data (0 linked, 0 with no issue)"));
    assert!(!text.contains("Note:"));
}

#[test]
fn metrics_text_of_two_projects_is_split_by_a_blank_line() {
    let one = metrics_reply()["projects"][0].clone();
    let reply = json!({"projects": [one.clone(), one], "errors": []});
    let text = delivery_text::metrics(&reply);
    assert_eq!(text.matches("octo/hello on main").count(), 2);
    assert!(text.contains("\n\nocto/hello on main"));
}

const NOW: u64 = 1_796_472_000;

fn kept(at: u64, complete: bool) -> Value {
    json!({
        "at": at,
        "week": "2026-W49",
        "days": 30,
        "complete": complete,
        "metrics": {
            "merged": 8,
            "mainRed": {"count": 2},
            "flake": {"rate": 0.25},
            "mainCancelled": 1,
            "followUps": {"rate": 0.1},
        },
    })
}

#[test]
fn status_text_shows_age_numbers_and_trend() {
    let reply = json!({"projects": [{
        "project": "octo/hello",
        "last": kept(NOW - 7200, true),
        "previous": {"week": "2026-W48", "days": 30},
        "trend": {"merged": 3, "mainRed": -1, "flakeRate": -0.05},
    }]});
    let text = delivery_text::status(&reply, NOW);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines,
        vec![
            "octo/hello: read 2 h ago (2026-W49, 30 days)",
            "  merged 8, main red 2, flaky 25.0%, cancelled 1, follow-ups 10.0%",
            "  since the one before: merged +3, main red -1, flaky -5.0 points",
        ]
    );
}

#[test]
fn status_text_says_when_there_is_nothing_to_compare() {
    let alone = json!({"projects": [{
        "project": "octo/hello",
        "last": kept(NOW, true),
        "previous": null,
        "trend": null,
    }]});
    assert!(delivery_text::status(&alone, NOW).contains("  nothing before it to compare with"));
    let other_days = json!({"projects": [{
        "project": "octo/hello",
        "last": kept(NOW, true),
        "previous": {"week": "2026-W48", "days": 14},
        "trend": null,
    }]});
    assert!(delivery_text::status(&other_days, NOW)
        .contains("  the one before covered other days: no comparison"));
}

#[test]
fn status_text_marks_a_partial_read() {
    let reply = json!({"projects": [{
        "project": "octo/hello",
        "last": kept(NOW, false),
        "previous": null,
        "trend": null,
    }]});
    let text = delivery_text::status(&reply, NOW);
    assert!(text.contains("(2026-W49, 30 days, partly read)"));
    assert!(text.contains("read just now"));
}

#[test]
fn status_text_with_nothing_kept_gives_the_hint() {
    let empty = json!({"projects": [], "hint": "Run it."});
    assert_eq!(
        delivery_text::status(&empty, NOW),
        "No delivery numbers are kept yet.\nRun it."
    );
    let none = json!({"projects": [{"project": "octo/hello", "last": null}]});
    assert_eq!(
        delivery_text::status(&none, NOW),
        "octo/hello: nothing kept yet"
    );
}

fn config_reply(state: &str) -> Value {
    json!({
        "project": "octo/hello",
        "branch": "main",
        "path": ".notchling/delivery.json",
        "state": state,
        "problem": null,
        "unknown": [],
        "config": {"size": {"t0Lines": 300}},
        "value": 300,
    })
}

#[test]
fn config_get_text_shows_one_key_or_the_whole_file() {
    let reply = config_reply("valid");
    let one = delivery_text::config_get(&reply, Some("size.t0Lines"));
    assert_eq!(
        one,
        "octo/hello: .notchling/delivery.json on main is valid\nsize.t0Lines = 300"
    );
    let all = delivery_text::config_get(&reply, None);
    assert!(all.starts_with("octo/hello: .notchling/delivery.json on main is valid\n"));
    assert!(all.contains("\"t0Lines\": 300"));
}

#[test]
fn config_get_text_says_what_is_wrong_with_the_file() {
    let mut missing = config_reply("missing");
    missing["value"] = json!("abc");
    let text = delivery_text::config_get(&missing, Some("k"));
    assert!(text.contains("is missing (the file is not there; defaults are shown)"));
    assert!(text.contains("k = abc"));
    let mut broken = config_reply("broken");
    broken["problem"] = json!("size.t0Lines must be a number");
    broken["unknown"] = json!(["x", "y"]);
    let text = delivery_text::config_get(&broken, None);
    assert!(text.contains("is broken (defaults are shown)"));
    assert!(text.contains("Problem: size.t0Lines must be a number"));
    assert!(text.contains("Unknown keys: x, y"));
}

#[test]
fn config_set_text_shows_the_changes_the_file_and_that_nothing_was_written() {
    let mut reply = config_reply("valid");
    reply["edit"] = json!({
        "path": ".notchling/delivery.json",
        "content": "{\n  \"version\": 1\n}\n",
        "changes": [{"key": "size.t0Lines", "from": 300, "to": 250}],
        "unknown": ["x"],
    });
    let text = delivery_text::config_set(&reply);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.contains(&"Changes"));
    assert!(lines.contains(&"  size.t0Lines: 300 -> 250"));
    assert!(lines.contains(&"Unknown keys kept: x"));
    assert!(lines.contains(&"New .notchling/delivery.json:"));
    assert!(lines.contains(&"  \"version\": 1"));
    assert_eq!(lines.last(), Some(&NOT_WRITTEN));
}

#[test]
fn config_set_text_with_no_change_says_so() {
    let mut reply = config_reply("valid");
    reply["edit"] = json!({
        "path": ".notchling/delivery.json",
        "content": "{}\n",
        "changes": [],
        "unknown": [],
    });
    let text = delivery_text::config_set(&reply);
    assert!(text.contains("No change: the file already says this."));
    assert!(!text.contains("Changes\n"));
    assert!(text.ends_with(NOT_WRITTEN));
}

#[test]
fn shown_picks_the_text_for_the_action() {
    let reply = config_reply("valid");
    let get = args(Action::ConfigGet {
        key: Some("size.t0Lines".to_string()),
    });
    assert!(shown(&get, &reply, NOW).contains("size.t0Lines = 300"));
    let status = args(Action::Status);
    assert!(shown(&status, &json!({"projects": []}), NOW).starts_with("No delivery numbers"));
}

#[test]
fn small_formatters_round_the_way_the_text_says() {
    assert_eq!(delivery_text::hours(3240), "0.9 h");
    assert_eq!(delivery_text::short(30), "30 s");
    assert_eq!(delivery_text::short(600), "10 min");
    assert_eq!(delivery_text::short(7200), "2.0 h");
    assert_eq!(delivery_text::percent(None), "no data");
    assert_eq!(delivery_text::percent(Some(0.125)), "12.5%");
    assert_eq!(delivery_text::signed(0), "0");
    assert_eq!(delivery_text::signed(3), "+3");
    assert_eq!(delivery_text::signed(-2), "-2");
    assert_eq!(delivery_text::points(None), "no data");
    assert_eq!(delivery_text::points(Some(0.0)), "unchanged");
    assert_eq!(delivery_text::points(Some(0.05)), "+5.0 points");
    assert_eq!(delivery_text::points(Some(-0.025)), "-2.5 points");
    assert_eq!(delivery_text::age(NOW, NOW - 30), "just now");
    assert_eq!(delivery_text::age(NOW, NOW - 600), "10 min ago");
    assert_eq!(delivery_text::age(NOW, NOW - 7200), "2 h ago");
    assert_eq!(delivery_text::age(NOW, NOW - 86_400), "1 day ago");
    assert_eq!(delivery_text::age(NOW, NOW - 3 * 86_400), "3 days ago");
    assert_eq!(delivery_text::age(NOW, NOW + 100), "just now");
}

#[test]
fn train_commands_parse_and_name_their_ops() {
    assert_eq!(parsed("train status"), args(Action::TrainStatus));
    let run = parsed("train run --project octo/hello --off");
    assert_eq!(run.action, Action::TrainRun { off: true });
    let (op, body) = request(&run);
    assert_eq!(op, ops::DELIVERY_TRAIN_RUN);
    assert_eq!(body, json!({"project": "octo/hello", "off": true}));
    let hold = parsed("train hold 12 --project octo/hello --reason wait");
    let (op, body) = request(&hold);
    assert_eq!(op, ops::DELIVERY_TRAIN_HOLD);
    assert_eq!(
        body,
        json!({"project": "octo/hello", "pr": 12, "reason": "wait"})
    );
    let resume = parsed("train resume --project octo/hello");
    let (op, body) = request(&resume);
    assert_eq!(op, ops::DELIVERY_TRAIN_RESUME);
    assert_eq!(body, json!({"project": "octo/hello"}));
}

#[test]
fn train_ask_and_log_parse_and_name_their_ops() {
    let ask = parsed("train ask --reason approved --project octo/hello");
    assert_eq!(
        ask.action,
        Action::TrainAsk {
            reason: "approved".to_string()
        }
    );
    let (op, body) = request(&ask);
    assert_eq!(op, ops::DELIVERY_TRAIN_ASK);
    assert_eq!(body, json!({"project": "octo/hello", "reason": "approved"}));
    let log = parsed("train log --limit 5");
    assert_eq!(log.action, Action::TrainLog { limit: Some(5) });
    let (op, body) = request(&log);
    assert_eq!(op, ops::DELIVERY_TRAIN_LOG);
    assert_eq!(body, json!({"limit": 5}));
    assert_eq!(request(&parsed("train log")).1, json!({}));
}

#[test]
fn train_ask_and_log_refuse_what_they_cannot_take() {
    assert!(refused("train ask").contains("--reason"));
    assert!(refused("train log --reason why").contains("--reason"));
    assert!(refused("train log --limit 0").contains("--limit"));
    assert!(refused("train log --limit 201").contains("--limit"));
    assert!(refused("train status --limit 3").contains("--limit"));
}

#[test]
fn the_train_log_prints_events_and_the_summary() {
    let reply = json!({
        "events": [
            {"at": 940, "project": "octo/hello", "kind": "ejected", "prs": [7], "reason": "it conflicts"},
            {"at": 100, "project": "octo/hello", "kind": "landed", "prs": [3, 4], "sha": "abc"}
        ],
        "metrics": {
            "last7": {"days": 7, "batches": 1, "prs": 2, "ejected": 1, "held": 0},
            "last30": {"days": 30, "batches": 1, "prs": 2, "ejected": 1, "held": 0},
            "medianWaitSeconds": 600
        }
    });
    let text = delivery_text::train_log(&reply, 1000);
    assert!(
        text.contains("octo/hello  ejected #7: it conflicts"),
        "{text}"
    );
    assert!(text.contains("landed #3 #4"), "{text}");
    assert!(text.contains("7 days: 2 pull requests landed in 1 batch, 1 sent back, 0 held"));
    assert!(text.contains("Median wait from approval to land: 10 min"));
}

#[test]
fn train_commands_refuse_what_they_cannot_take() {
    assert!(refused("train hold --project octo/hello").contains("--reason"));
    assert!(refused("train hold --reason wait").contains("--project"));
    assert!(refused("train resume").contains("--project"));
    assert!(refused("train hold zero --project octo/hello --reason wait").contains("<pr>"));
    assert!(refused("status --off").contains("--off"));
    assert!(refused("status --reason wait").contains("--reason"));
}

#[test]
fn proposing_waits_past_the_vault_approval_and_the_other_commands_keep_their_wait() {
    let propose = Action::ConfigPropose {
        pairs: vec![("size.t0Lines".to_string(), "250".to_string())],
    };
    assert_eq!(wait_for(&propose), PROPOSE_WAIT);
    assert!(PROPOSE_WAIT >= crate::vault_ops::APPROVAL_WAIT + std::time::Duration::from_secs(60));
    for action in [
        Action::Status,
        Action::Metrics { days: None },
        Action::ConfigGet { key: None },
        Action::ConfigSet {
            key: "a".to_string(),
            value: "b".to_string(),
        },
        Action::TrainRun { off: false },
    ] {
        assert_eq!(wait_for(&action), WAIT, "{action:?}");
    }
}

#[test]
fn quarantine_commands_parse_and_name_their_ops() {
    let list = parsed("quarantine list --project octo/hello");
    assert_eq!(list.action, Action::QuarantineList);
    let (op, body) = request(&list);
    assert_eq!(op, ops::DELIVERY_QUARANTINE_LIST);
    assert_eq!(body, json!({"project": "octo/hello"}));
    let remove = parsed("quarantine remove rust-test --project octo/hello --reason fixed");
    assert_eq!(wait_for(&remove.action), PROPOSE_WAIT);
    let (op, body) = request(&remove);
    assert_eq!(op, ops::DELIVERY_QUARANTINE_PROPOSE);
    assert_eq!(
        body,
        json!({"project": "octo/hello", "test": "rust-test", "reason": "fixed"})
    );
}

#[test]
fn quarantine_commands_refuse_what_they_cannot_take() {
    assert!(refused("quarantine list").contains("--project"));
    assert!(refused("quarantine remove rust-test --project octo/hello").contains("--reason"));
    assert!(refused("quarantine remove --project octo/hello --reason x").contains("Usage"));
    assert!(refused("quarantine remove a --reason x").contains("--project"));
    assert!(refused("quarantine list --project octo/hello --reason x").contains("--reason"));
}

#[test]
fn quarantine_replies_read_in_plain_words() {
    let none =
        json!({"project": "octo/hello", "state": "missing", "path": ".notchling/quarantine.json"});
    assert!(delivery_text::quarantine_list(&none).contains("nothing is quarantined"));
    let broken =
        json!({"project": "octo/hello", "state": "broken", "path": "q.json", "problem": "bad"});
    assert!(delivery_text::quarantine_list(&broken).contains("can't be read: bad"));
    let valid = json!({
        "project": "octo/hello", "state": "valid", "path": "q.json", "branch": "main", "max": 15,
        "entries": [
            {"test": "a", "check": "unit", "issue": 4, "expires": "2099-01-01", "expired": false},
            {"test": "b", "check": "unit", "os": "linux", "issue": 5, "expires": "2020-01-01", "expired": true},
        ],
    });
    let text = delivery_text::quarantine_list(&valid);
    assert!(text.contains("2 of 15 quarantined"));
    assert!(text.contains("a (unit): #4, until 2099-01-01"));
    assert!(text.contains("b (unit on linux): #5, ended 2020-01-01"));
    let removed =
        json!({"removed": ["a"], "pull": {"url": "https://github.com/o/n/pull/9", "base": "main"}});
    let text = delivery_text::quarantine_remove(&removed);
    assert!(text.contains("takes a out of the quarantine"));
    assert!(text.contains("pull/9"));
}

#[test]
fn shadow_and_merge_commands_parse_and_name_their_ops() {
    assert_eq!(parsed("shadow").action, Action::Shadow);
    assert_eq!(request(&parsed("shadow")).0, ops::DELIVERY_SHADOW);
    assert_eq!(
        request(&parsed("merge status --project octo/hello")).0,
        ops::DELIVERY_MERGE_STATUS
    );
    assert_eq!(
        request(&parsed("merge off --project octo/hello")).0,
        ops::DELIVERY_MERGE_OFF
    );
    let ask = parsed("merge ask --project octo/hello --reason ready");
    assert_eq!(
        ask.action,
        Action::MergeAsk {
            reason: "ready".to_string()
        }
    );
    let (op, body) = request(&ask);
    assert_eq!(op, ops::DELIVERY_MERGE_ASK);
    assert_eq!(body, json!({"project": "octo/hello", "reason": "ready"}));
    assert!(refused("merge ask --project octo/hello").contains("needs --reason"));
    assert!(refused("merge status").contains("need --project"));
    assert!(refused("merge status --project octo/hello --reason x").contains("--reason goes only"));
    assert!(refused("merge on").contains("Usage"));
}
