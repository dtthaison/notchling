use notchling_engine::bots::policy::Policy;
use notchling_kit::Ink;
use serde_json::{json, Value};

use super::model::*;
use super::renders::{board, raw, Shown, NOW_MS};
use super::wire::{fetch, projects_of};
use crate::acting::Request;

fn names(cards: &[ProjectCard]) -> Vec<&str> {
    cards.iter().map(|c| c.name.as_str()).collect()
}

fn card<'a>(board: &'a Board, name: &str) -> &'a ProjectCard {
    board
        .active
        .iter()
        .chain(&board.quiet)
        .find(|c| c.name == name)
        .expect("a project")
}

#[test]
fn the_fixture_groups_by_project_and_folds_the_quiet_ones() {
    let board = board(Shown::Busy);
    assert!(board.on);
    assert_eq!(names(&board.active), ["notchling"]);
    assert_eq!(names(&board.quiet), ["docs", "sandbox", "website"]);
    let notchling = card(&board, "notchling");
    assert_eq!(
        notchling
            .bots
            .iter()
            .map(|b| b.bot.as_str())
            .collect::<Vec<_>>(),
        ["planner", "builder", "reviewer"]
    );
    assert_eq!(notchling.organization.as_deref(), Some("personal"));
    assert_eq!(notchling.waiting, 1);
}

#[test]
fn a_bot_row_carries_the_end_of_its_grant_and_says_the_day() {
    let raw = Raw {
        on: true,
        bots: json!({"bots": [
            {"bot": "reviewer", "project": "p", "level": "review_only", "grantEnds": 1_797_076_800_000_i64},
            {"bot": "planner", "project": "p", "level": "watch"}
        ]}),
        ..Default::default()
    };
    let board = Board::from_raw(&raw, NOW_MS);
    let bots = &card(&board, "p").bots;
    assert_eq!(bots[0].ends_ms, Some(1_797_076_800_000));
    assert_eq!(bots[1].ends_ms, None);
    assert_eq!(grant_line_in(1_797_076_800_000, NOW_MS, 0), "Ends Dec 12");
    assert_eq!(
        grant_line_in(1_798_977_600_000, NOW_MS, 0),
        "Ends Jan 3, 2027"
    );
}

#[test]
fn runs_come_newest_first_and_at_most_five() {
    let many: Vec<Value> = (0..9)
        .map(|n| json!({"startedMs": n * 10, "outcome": "pass", "machine": "m1", "tool": "claude"}))
        .collect();
    let runs = runs_of(&json!({ "runs": many }));
    assert_eq!(runs.len(), RUNS_SHOWN);
    assert_eq!(runs[0].started_ms, 80);
    assert!(runs.windows(2).all(|w| w[0].started_ms > w[1].started_ms));
    assert!(runs_of(&json!({"runs": [{"outcome": "pass"}]})).is_empty());
}

#[test]
fn a_parked_item_shows_its_reset_time_from_the_latest_parking_event() {
    let board = board(Shown::Busy);
    let parked = &card(&board, "notchling").parked;
    assert_eq!(parked.len(), 1);
    assert_eq!(parked[0].title, "Review the bots ops");
    assert_eq!(
        parked[0].resets_ms,
        Some(NOW_MS + 2 * 3_600_000 + 5 * 60_000)
    );
    assert_eq!(parked_line(&parked[0], NOW_MS), "Resumes in 2h 5m");
    let due = ParkedRow {
        resets_ms: Some(NOW_MS - 1),
        ..parked[0].clone()
    };
    assert_eq!(parked_line(&due, NOW_MS), "Resumes now");
    let unknown = ParkedRow {
        resets_ms: None,
        ..parked[0].clone()
    };
    assert_eq!(parked_line(&unknown, NOW_MS), "Waits for a limit to reset");
}

#[test]
fn a_park_without_a_reset_time_reads_as_unknown() {
    let at = 1_000;
    let forever = json!({"events": [{"atMs": at, "to": "parked:queued", "count": i64::MAX}]});
    assert_eq!(reset_of(&forever), None);
    let none = json!({"events": [{"atMs": at, "to": "parked:queued"}]});
    assert_eq!(reset_of(&none), None);
    let earlier = json!({"events": [
        {"atMs": 10, "to": "parked:queued", "count": 500},
        {"atMs": 20, "to": "queued"},
        {"atMs": 30, "to": "parked:review", "count": 900}
    ]});
    assert_eq!(reset_of(&earlier), Some(900));
    assert_eq!(reset_of(&json!({})), None);
}

#[test]
fn quiet_means_nothing_parked_waiting_running_or_recent() {
    let board = board(Shown::Busy);
    let docs = card(&board, "docs");
    assert!(is_quiet(docs, NOW_MS));
    assert!(!is_quiet(docs, NOW_MS - 12 * 3_600_000));
    let mut busy = docs.clone();
    busy.waiting = 1;
    assert!(!is_quiet(&busy, NOW_MS));
    let mut parked = docs.clone();
    parked.parked.push(ParkedRow {
        id: "w".into(),
        title: "t".into(),
        resets_ms: None,
    });
    assert!(!is_quiet(&parked, NOW_MS));
    let mut running = docs.clone();
    running.runs.insert(
        0,
        RunRow {
            outcome: None,
            started_ms: 0,
            machine: String::new(),
            tool: String::new(),
            note: None,
        },
    );
    assert!(!is_quiet(&running, NOW_MS));
    let sandbox = card(&board, "sandbox");
    assert!(sandbox.runs.is_empty() && is_quiet(sandbox, NOW_MS));
}

#[test]
fn a_project_whose_bots_are_all_paused_is_paused() {
    let board = board(Shown::Busy);
    assert!(card(&board, "website").paused);
    assert!(!card(&board, "notchling").paused);
    assert_eq!(project_dot(card(&board, "website")), Ink::TextFaint);
}

#[test]
fn outcomes_map_to_dot_colours() {
    assert_eq!(outcome_ink(None), Ink::Working);
    assert_eq!(outcome_ink(Some("pass")), Ink::Done);
    assert_eq!(outcome_ink(Some("issues")), Ink::Needs);
    assert_eq!(outcome_ink(Some("blocked")), Ink::Needs);
    assert_eq!(outcome_ink(Some("parked")), Ink::Working);
    assert_eq!(outcome_ink(Some("failed")), Ink::Expired);
    assert_eq!(outcome_ink(Some("interrupted")), Ink::TextFaint);
    assert_eq!(outcome_ink(Some("something new")), Ink::TextFaint);
}

#[test]
fn a_project_dot_follows_what_needs_you_first() {
    let board = board(Shown::Busy);
    assert_eq!(project_dot(card(&board, "notchling")), Ink::Needs);
    let mut parked = card(&board, "notchling").clone();
    parked.waiting = 0;
    assert_eq!(project_dot(&parked), Ink::Working);
    parked.parked.clear();
    assert_eq!(
        project_dot(&parked),
        Ink::Working,
        "its newest run is running"
    );
    assert_eq!(project_dot(card(&board, "docs")), Ink::Done);
}

#[test]
fn no_bots_is_the_empty_state() {
    let empty = board(Shown::Empty);
    assert!(empty.is_empty());
    assert!(empty.on);
    assert!(Board::default().is_empty());
    assert!(!board(Shown::Busy).is_empty());
}

#[test]
fn the_board_follows_the_switch() {
    let mut r = raw(Shown::Busy);
    r.on = false;
    assert!(!Board::from_raw(&r, NOW_MS).on);
}

#[test]
fn the_repository_notice_requires_a_known_missing_repository() {
    let raw = Raw {
        bots: json!({"bots": [
            {"bot": "reviewer", "project": "missing", "hasRepository": false},
            {"bot": "reviewer", "project": "configured", "hasRepository": true},
            {"bot": "reviewer", "project": "older-daemon"},
        ]}),
        ..Raw::default()
    };
    let board = Board::from_raw(&raw, NOW_MS);
    assert_eq!(
        card(&board, "missing").repository_notice(),
        Some("No repository set: runs stop until you set one")
    );
    assert_eq!(card(&board, "configured").repository_notice(), None);
    assert_eq!(card(&board, "older-daemon").repository_notice(), None);
}

#[test]
fn the_issue_policy_reads_from_the_daemon_and_defaults_to_ask() {
    let raw = Raw {
        bots: json!({"bots": [
            {"bot": "reviewer", "project": "small", "issuePolicy": "small"},
            {"bot": "reviewer", "project": "off", "issuePolicy": "off"},
            {"bot": "reviewer", "project": "older-daemon"},
            {"bot": "reviewer", "project": "odd", "issuePolicy": "always"},
        ]}),
        ..Raw::default()
    };
    let board = Board::from_raw(&raw, NOW_MS);
    assert_eq!(card(&board, "small").issue_policy, Policy::Small);
    assert_eq!(card(&board, "off").issue_policy, Policy::Off);
    assert_eq!(card(&board, "older-daemon").issue_policy, Policy::Ask);
    assert_eq!(card(&board, "odd").issue_policy, Policy::Ask);
}

#[test]
fn a_run_carries_the_reason_it_failed_and_an_older_daemon_gives_none() {
    let runs = runs_of(&json!({"runs": [
        {"startedMs": 2, "outcome": "failed", "note": "GitHub answered 500"},
        {"startedMs": 1, "outcome": "failed", "note": null},
        {"startedMs": 0, "outcome": "pass"},
    ]}));
    let notes: Vec<Option<&str>> = runs.iter().map(|r| r.note.as_deref()).collect();
    assert_eq!(notes, [Some("GitHub answered 500"), None, None]);
}

#[test]
fn run_lines_say_when_where_and_with_what() {
    let run = RunRow {
        outcome: Some("pass".into()),
        started_ms: NOW_MS - 2 * 3_600_000,
        machine: "m1".into(),
        tool: "claude".into(),
        note: None,
    };
    assert_eq!(run_line(&run, NOW_MS), "2h ago on m1 with claude");
    let fresh = RunRow {
        started_ms: NOW_MS - 5_000,
        machine: String::new(),
        ..run
    };
    assert_eq!(run_line(&fresh, NOW_MS), "Just now on - with claude");
}

#[test]
fn the_fetch_asks_per_project_and_survives_a_failed_side_read() {
    let calls = std::cell::RefCell::new(Vec::<(String, Value)>::new());
    let raw = fetch(&|request: &Request| {
        calls
            .borrow_mut()
            .push((request.op.to_owned(), request.args.clone()));
        match request.op {
            "bots.list" => Ok(json!({"on": true, "bots": [
                {"bot": "reviewer", "project": "a", "level": "active", "paused": false},
                {"bot": "planner", "project": "a", "level": "active", "paused": false},
                {"bot": "reviewer", "project": "b", "level": "watch", "paused": false}
            ]})),
            "bots.triggers" if request.args["bot"] == "planner" => Err("down".into()),
            "bots.triggers" => Ok(json!({"triggers": []})),
            "bots.runs" if request.args["project"] == "b" => Err("down".into()),
            "bots.runs" => Ok(json!({"runs": []})),
            "work.list" => Ok(json!({"items": [
                {"id": "w1", "title": "t", "state": "parked:build"},
                {"id": "w2", "title": "u", "state": "queued"}
            ]})),
            "work.get" => Ok(json!({"events": []})),
            other => Err(format!("unexpected {other}")),
        }
    })
    .expect("a board");
    assert!(raw.on);
    assert_eq!(raw.runs.len(), 1);
    assert_eq!(raw.items.len(), 2);
    assert_eq!(raw.details.len(), 2);
    assert_eq!(raw.triggers.len(), 2);
    assert_eq!(
        &calls.borrow()[..4],
        &[
            ("bots.list".into(), json!({})),
            (
                "bots.triggers".into(),
                json!({"project": "a", "bot": "reviewer"})
            ),
            (
                "bots.triggers".into(),
                json!({"project": "a", "bot": "planner"})
            ),
            (
                "bots.triggers".into(),
                json!({"project": "b", "bot": "reviewer"})
            ),
        ],
    );
    let board = Board::from_raw(&raw, NOW_MS);
    assert_eq!(card(&board, "a").bots[0].schedule, Some(vec![]));
    assert_eq!(card(&board, "a").bots[1].schedule, None);
    let ops: Vec<String> = calls.borrow().iter().map(|c| c.0.clone()).collect();
    assert_eq!(ops.iter().filter(|o| *o == "bots.list").count(), 1);
    assert_eq!(ops.iter().filter(|o| *o == "work.get").count(), 2);
    assert!(calls
        .borrow()
        .iter()
        .any(|c| c.0 == "bots.runs" && c.1 == json!({"project": "a", "limit": 5})));
    assert_eq!(projects_of(&raw.bots), ["a", "b"]);
}

#[test]
fn only_the_builder_says_where_its_checks_run() {
    let asked = std::cell::RefCell::new(Vec::<Value>::new());
    let place_of = |at: &str, missing: Value| {
        let raw = fetch(&|request: &Request| match request.op {
            "bots.list" => Ok(json!({"on": true, "bots": [
                {"bot": "reviewer", "project": "a", "level": "active"},
                {"bot": "builder", "project": "a", "level": "active"}
            ]})),
            "bots.get" => {
                asked.borrow_mut().push(request.args.clone());
                let run = json!({"at": at, "text": "x", "missing": missing.clone()});
                Ok(json!({"bot": "builder", "checksRun": run}))
            }
            _ => Ok(json!({})),
        })
        .expect("a board");
        let board = Board::from_raw(&raw, NOW_MS);
        let bots = &card(&board, "a").bots;
        assert_eq!(bots[0].checks_run, None);
        bots[1].checks_run.clone()
    };
    let place = |at: &str| place_of(at, Value::Null);
    let says = |text: &str| Some(text.to_string());
    assert_eq!(place("this_mac"), says("Its checks run on this Mac"));
    assert_eq!(
        place("machine"),
        says("Its checks run on a machine marked for checks")
    );
    assert_eq!(place("none"), says("No machine can run these checks."));
    assert_eq!(
        place_of("none", json!(["cargo", "git"])),
        says("No machine can run these checks. Missing on this Mac: cargo, git")
    );
    assert_eq!(place("somewhere_new"), None);
    let wanted = json!({"project": "a", "bot": "builder"});
    assert_eq!(*asked.borrow(), vec![wanted; 5]);
}

#[test]
fn a_failed_first_read_is_an_error_not_an_empty_board() {
    let result = fetch(&|_| Err("daemon is not running".into()));
    assert_eq!(result.unwrap_err(), "daemon is not running");
}

#[test]
fn the_stop_requests_are_the_documented_ones() {
    use super::wire::{resume_request, stop_all_request, stop_request};
    let all = stop_all_request();
    assert_eq!((all.op, all.args), ("bots.stop", json!({"all": true})));
    let one = stop_request("p");
    assert_eq!((one.op, one.args), ("bots.stop", json!({"project": "p"})));
    let resume = resume_request("p");
    assert_eq!(
        (resume.op, resume.args),
        ("projects.set", json!({"project": "p", "paused": false}))
    );
}

#[test]
fn a_bot_this_version_never_starts_does_not_read_as_active() {
    let raw = Raw {
        on: true,
        bots: json!({"bots": [
            {"bot": "scout", "project": "p", "level": "active", "canRun": false},
            {"bot": "planner", "project": "p", "level": "active", "canRun": true},
            {"bot": "reviewer", "project": "p", "level": "active"}
        ]}),
        ..Raw::default()
    };
    let board = Board::from_raw(&raw, NOW_MS);
    let words: Vec<(String, bool)> = card(&board, "p")
        .bots
        .iter()
        .map(|b| (b.standing(), b.works()))
        .collect();
    assert_eq!(
        words,
        [
            ("Doesn't run in this version".to_string(), false),
            ("Active".to_string(), true),
            ("Active".to_string(), true)
        ]
    );
}
