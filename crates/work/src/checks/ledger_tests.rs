use super::*;
use crate::checks::runner::StepResult;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-ledger-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn hit(at_ms: i64, session: &str) -> Hit {
    Hit {
        at_ms,
        session: session.to_string(),
        source: Source::Review,
        example: Example::default(),
    }
}

const T0: i64 = 1_800_000_000_000;

#[test]
fn normalize_strips_paths_lines_numbers_and_hex() {
    let cases = [
        (
            "error: unused variable `x` at crates/engine/src/x.rs:88:5",
            "error: unused variable x at <path>",
        ),
        (
            "panicked at 0x7ffee3b4 with code 42",
            "panicked at # with code #",
        ),
        ("commit deadbeefcafe1234 broke it", "commit # broke it"),
        ("Expected 3 got 12", "expected # got #"),
        ("see C:\\src\\app.ts(4,5)", "see <path>"),
        ("utf8 and v2 stay", "utf# and v# stay"),
        ("  many   spaces  ", "many spaces"),
    ];
    for (input, want) in cases {
        assert_eq!(normalize(input), want, "{input}");
    }
    assert_eq!(normalize("a/b.rs:1 x 7"), normalize("c/d.rs:900 x 12"));
    assert_eq!(normalize("decade"), "decade");
}

#[test]
fn generic_prints_ignore_paths_and_numbers() {
    let a = generic("unit", "error: 2 failed in src/a.rs:10");
    let b = generic("unit", "error: 17 failed in lib/b.rs:99");
    assert_eq!(a, b);
    assert!(!a.coded);
    assert_eq!(a.kind, Kind::Other);
    assert_ne!(a, generic("lint", "error: 2 failed in src/a.rs:10"));
}

#[test]
fn coded_prints_name_tool_and_code() {
    assert_eq!(
        tool_code("Clippy", "needless_borrow").key,
        "clippy:needless_borrow"
    );
    assert_eq!(tool_code("tsc", "TS2345").key, "tsc:TS2345");
    assert_eq!(
        failing_test("pytest", "test_name[case-3]").key,
        "pytest:test_name"
    );
    assert_eq!(
        ci_step("rust-clippy", Some("Run 2")).key,
        "ci:rust-clippy/run #"
    );
    assert_eq!(
        guard_rule("LINT-NO-APPLESCRIPT").key,
        "guard:LINT-NO-APPLESCRIPT"
    );
    let coded = review_finding("Correctness", Some("R12"), Some("src/a.rs"));
    assert_eq!(coded.key, "review:correctness:R12");
    assert!(coded.coded);
    let loose = review_finding("correctness", None, Some("crates/x/src/a.rs:40"));
    assert_eq!(loose.key, "review:correctness:crates/x/src/*.rs");
    assert!(!loose.coded);
    assert_eq!(file_glob("a.rs"), "*.rs");
    assert_eq!(file_glob("dir/Makefile"), "dir/*");
}

#[test]
fn output_fixtures_give_fingerprints() {
    let clippy = "warning: this expression creates a reference which is immediately dereferenced\n  --> crates/engine/src/x.rs:88:13\n   |\n   = note: `-D clippy::needless-borrow` implied by `-D warnings`\n   = help: for further information visit https://rust-lang.github.io/rust-clippy/master/index.html#needless_borrow\n   = note: `#[deny(clippy::needless_borrow)]` on by default\n";
    let prints = prints_of_output("clippy", clippy);
    assert_eq!(prints.len(), 1);
    assert_eq!(prints[0].0.key, "clippy:needless_borrow");
    assert_eq!(prints[0].1.file.as_deref(), Some("crates/engine/src/x.rs"));
    assert_eq!(prints[0].1.line, Some(88));

    let rustc = "error[E0308]: mismatched types\n --> src/lib.rs:4:5\n";
    let prints = prints_of_output("build", rustc);
    assert_eq!(prints[0].0.key, "rustc:E0308");
    assert_eq!(prints[0].1.line, Some(4));

    let cargo = "test parse::tests::empty ... FAILED\ntest parse::tests::bom ... ok\ntest parse::tests::empty ... FAILED\n";
    let keys: Vec<String> = prints_of_output("unit", cargo)
        .into_iter()
        .map(|p| p.0.key)
        .collect();
    assert_eq!(keys, vec!["cargo-test:parse::tests::empty"]);

    let pytest = "FAILED tests/test_io.py::test_reads_bom - AssertionError: 1 != 2\n";
    assert_eq!(
        prints_of_output("py", pytest)[0].0.key,
        "pytest:test_reads_bom"
    );

    let go = "--- FAIL: TestParse (0.00s)\n";
    assert_eq!(prints_of_output("go", go)[0].0.key, "go-test:TestParse");

    let tsc = "src/a.ts(4,5): error TS2345: Argument of type 'x'\n";
    assert_eq!(prints_of_output("tsc", tsc)[0].0.key, "tsc:TS2345");
}

#[test]
fn a_run_without_a_known_code_falls_back_to_the_last_line() {
    let result = RunResult {
        set: "fast".to_string(),
        verdict: Verdict::Fail,
        ms: 1,
        sandboxed: true,
        network: false,
        steps: vec![
            StepResult {
                id: "unit".to_string(),
                layer: None,
                verdict: Verdict::Fail,
                exit: Some(1),
                ms: 1,
                output: "running\nboom at 0x1f in /tmp/x/y.rs:12\n".to_string(),
                output_cut: false,
            },
            StepResult {
                id: "fmt".to_string(),
                layer: None,
                verdict: Verdict::Pass,
                exit: Some(0),
                ms: 1,
                output: "error[E0001]: never read".to_string(),
                output_cut: false,
            },
        ],
    };
    let prints = prints_of_run(&result);
    assert_eq!(prints.len(), 1);
    assert!(prints[0].0.key.starts_with("unit:"));
    assert!(!prints[0].0.coded);
}

#[test]
fn coded_threshold_needs_three_hits_in_two_sessions() {
    let dir = temp("coded");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "needless_borrow");
    assert_eq!(ledger.record("/p", &print, hit(T0, "a"), T0).unwrap(), None);
    assert_eq!(
        ledger
            .record("/p", &print, hit(T0 + 1, "a"), T0 + 1)
            .unwrap(),
        None
    );
    assert_eq!(
        ledger
            .record("/p", &print, hit(T0 + 2, "a"), T0 + 2)
            .unwrap(),
        None
    );
    let raised = ledger
        .record("/p", &print, hit(T0 + 3, "b"), T0 + 3)
        .unwrap();
    assert_eq!(raised.map(|r| r.state), Some(State::Proposed));
    assert_eq!(
        ledger
            .record("/p", &print, hit(T0 + 4, "c"), T0 + 4)
            .unwrap(),
        None
    );
}

#[test]
fn coded_threshold_boundary_is_three() {
    let dir = temp("three");
    let ledger = Ledger::new(&dir);
    let print = tool_code("tsc", "TS2345");
    assert_eq!(ledger.record("/p", &print, hit(T0, "a"), T0).unwrap(), None);
    assert_eq!(
        ledger
            .record("/p", &print, hit(T0 + 1, "b"), T0 + 1)
            .unwrap(),
        None
    );
    assert!(ledger
        .record("/p", &print, hit(T0 + 2, "a"), T0 + 2)
        .unwrap()
        .is_some());
}

#[test]
fn uncoded_threshold_boundary_is_five() {
    let dir = temp("five");
    let ledger = Ledger::new(&dir);
    let print = review_finding("style", None, Some("src/a.rs"));
    for i in 0..4 {
        let session = if i % 2 == 0 { "a" } else { "b" };
        assert_eq!(
            ledger
                .record("/p", &print, hit(T0 + i, session), T0 + i)
                .unwrap(),
            None
        );
    }
    assert!(ledger
        .record("/p", &print, hit(T0 + 4, "a"), T0 + 4)
        .unwrap()
        .is_some());
}

#[test]
fn window_is_fourteen_days() {
    let dir = temp("window");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    ledger.record("/p", &print, hit(T0, "a"), T0).unwrap();
    ledger
        .record("/p", &print, hit(T0 + 1, "b"), T0 + 1)
        .unwrap();
    let late = T0 + WINDOW_DAYS * DAY_MS;
    assert_eq!(
        ledger.record("/p", &print, hit(late, "a"), late).unwrap(),
        None
    );
    let row = ledger.get("/p", "clippy:x").unwrap();
    assert_eq!(row.tally(late).count, 2);

    let dir = temp("window-edge");
    let ledger = Ledger::new(&dir);
    ledger.record("/p", &print, hit(T0, "a"), T0).unwrap();
    ledger
        .record("/p", &print, hit(T0 + 1, "b"), T0 + 1)
        .unwrap();
    let just = T0 + WINDOW_DAYS * DAY_MS - 1;
    assert!(ledger
        .record("/p", &print, hit(just, "a"), just)
        .unwrap()
        .is_some());
}

#[test]
fn projects_keep_their_own_rows() {
    let dir = temp("projects");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    ledger.record("/a", &print, hit(T0, "a"), T0).unwrap();
    ledger.record("/b", &print, hit(T0, "b"), T0).unwrap();
    assert_eq!(ledger.record("/a", &print, hit(T0, "c"), T0).unwrap(), None);
    assert_eq!(ledger.rows(Some("/a")).len(), 1);
    assert_eq!(ledger.rows(None).len(), 2);
}

#[test]
fn declined_is_not_raised_again_for_thirty_days() {
    let dir = temp("declined");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    for (i, s) in ["a", "b", "a"].iter().enumerate() {
        ledger
            .record("/p", &print, hit(T0 + i as i64, s), T0 + i as i64)
            .unwrap();
    }
    ledger.decline("/p", "clippy:x", T0).unwrap();
    let mut now = T0;
    for _ in 0..29 {
        now += DAY_MS;
        ledger.record("/p", &print, hit(now, "a"), now).unwrap();
        let raised = ledger
            .record("/p", &print, hit(now + 1, "b"), now + 1)
            .unwrap();
        assert_eq!(raised, None);
    }
    let edge = T0 + DECLINE_DAYS * DAY_MS - 2;
    assert_eq!(
        ledger.record("/p", &print, hit(edge, "a"), edge).unwrap(),
        None
    );
    let due = T0 + DECLINE_DAYS * DAY_MS;
    let raised = ledger.record("/p", &print, hit(due, "b"), due).unwrap();
    assert_eq!(raised.map(|r| r.state), Some(State::Proposed));
}

#[test]
fn never_and_ruled_stay_quiet() {
    let dir = temp("never");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    ledger.record("/p", &print, hit(T0, "a"), T0).unwrap();
    ledger.never("/p", "clippy:x").unwrap();
    let far = T0 + 400 * DAY_MS;
    for i in 0..6 {
        let session = if i % 2 == 0 { "a" } else { "b" };
        assert_eq!(
            ledger
                .record("/p", &print, hit(far + i, session), far + i)
                .unwrap(),
            None
        );
    }
    let row = ledger.ruled("/p", "clippy:x", "LINT-X").unwrap();
    assert_eq!(row.state, State::Ruled);
    assert_eq!(row.rule.as_deref(), Some("LINT-X"));
    assert!(ledger.propose("/p", "clippy:x", T0).is_err());
}

#[test]
fn propose_now_raises_below_the_threshold() {
    let dir = temp("propose");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    ledger.record("/p", &print, hit(T0, "a"), T0).unwrap();
    assert_eq!(
        ledger.propose("/p", "clippy:x", T0).unwrap().state,
        State::Proposed
    );
    assert!(ledger.propose("/p", "clippy:nope", T0).is_err());
}

#[test]
fn hits_are_capped() {
    let dir = temp("cap");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    for i in 0..(MAX_HITS as i64 + 10) {
        ledger
            .record("/p", &print, hit(T0 + i, "a"), T0 + i)
            .unwrap();
    }
    assert_eq!(ledger.get("/p", "clippy:x").unwrap().hits.len(), MAX_HITS);
}

#[test]
fn brief_carries_fingerprint_examples_and_acceptance() {
    let dir = temp("brief");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "needless_borrow");
    let mut first = hit(T0, "a");
    first.example = Example {
        run: Some("gr_1".to_string()),
        file: Some("src/x.rs".to_string()),
        line: Some(88),
    };
    ledger.record("/p", &print, first, T0).unwrap();
    ledger
        .record("/p", &print, hit(T0 + DAY_MS, "b"), T0 + DAY_MS)
        .unwrap();
    let row = ledger.get("/p", "clippy:needless_borrow").unwrap();
    let text = brief(&row, Some("docs/feature-map.md"), T0 + DAY_MS);
    assert!(text.contains("clippy:needless_borrow"));
    assert!(text.contains("src/x.rs:88 (gr_1)"));
    assert!(text.contains("-D clippy::needless_borrow"));
    assert!(text.contains("docs/feature-map.md"));
    assert!(text.contains(t::inbox::mistakes_brief_main()));
    let detail = card_detail(&row, T0 + DAY_MS);
    assert!(detail.contains('2'));
    let json = row_json(&row, T0 + DAY_MS);
    assert_eq!(json["count"], 2);
    assert_eq!(json["sessions"], 2);
    assert_eq!(json["state"], "seen");
}

#[test]
fn the_brief_leaves_the_commit_to_notchling() {
    let dir = temp("brief-commit");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "needless_borrow");
    ledger.record("me/app", &print, hit(T0, "a"), T0).unwrap();
    let row = ledger.get("me/app", "clippy:needless_borrow").unwrap();
    let text = brief(&row, None, T0);
    let ours = "Leave the change in the folder; Notchling commits it";
    assert!(text.contains(ours), "{text}");
    let rest = text.replace(ours, "");
    assert!(!rest.to_lowercase().contains("commit"), "{rest}");
}

#[test]
fn train_ejections_and_guard_blocks_become_hits() {
    use crate::delivery::train::history::{Event, Kind as TrainKind};
    let mut event = Event {
        at: 1_800_000_000,
        project: "me/app".to_string(),
        kind: TrainKind::Ejected,
        prs: vec![12],
        sha: Some("abc".to_string()),
        reason: Some("rust-clippy failed on run 4417".to_string()),
        waited: Vec::new(),
        lines: 0,
        unattended: false,
    };
    let (print, hit) = from_train(&event).unwrap();
    assert_eq!(print.key, "ci:rust-clippy failed on run #");
    assert_eq!(hit.session, "pr-12");
    assert_eq!(hit.at_ms, T0);
    assert_eq!(hit.source, Source::Ci);
    event.kind = TrainKind::Landed;
    assert!(from_train(&event).is_none());

    let mut row = notchling_engine::guard::spool::Logged {
        ts: 1_800_000_000.0,
        session: "s1".to_string(),
        agent: String::new(),
        tool: "Bash".to_string(),
        rule: "poll".to_string(),
        action: "block".to_string(),
    };
    let (print, hit) = from_guard(&row).unwrap();
    assert_eq!(print.key, "guard:poll");
    assert_eq!(hit.source, Source::Guard);
    row.action = "note".to_string();
    assert!(from_guard(&row).is_none());
}

#[test]
fn quiet_hits_wait_for_the_sweep() {
    let dir = temp("sweep");
    let ledger = Ledger::new(&dir);
    let print = ci_step("rust-clippy", None);
    for (i, s) in ["pr-1", "pr-2", "pr-1"].iter().enumerate() {
        ledger
            .record_quiet("me/app", &print, hit(T0 + i as i64, s))
            .unwrap();
    }
    assert_eq!(ledger.get("me/app", &print.key).unwrap().state, State::Seen);
    let raised = ledger.sweep(T0 + 3).unwrap();
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0].state, State::Proposed);
    assert!(ledger.sweep(T0 + 4).unwrap().is_empty());
}

#[test]
fn gate_retries_in_one_session_count_once_and_replays_are_dropped() {
    let dir = temp("retries");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "needless_borrow");
    let gate = |at: i64, session: &str| Hit {
        source: Source::Gate,
        ..hit(at, session)
    };
    ledger.record("/p", &print, gate(T0, "a"), T0).unwrap();
    ledger
        .record("/p", &print, gate(T0 + 1, "a"), T0 + 1)
        .unwrap();
    let raised = ledger
        .record("/p", &print, gate(T0 + 2, "b"), T0 + 2)
        .unwrap();
    assert_eq!(raised, None);
    assert_eq!(ledger.get("/p", &print.key).unwrap().hits.len(), 2);
    let guard = guard_rule("no-force-push");
    let one = Hit {
        source: Source::Guard,
        ..hit(T0, "s")
    };
    ledger.record_quiet("/p", &guard, one.clone()).unwrap();
    ledger.record_quiet("/p", &guard, one).unwrap();
    assert_eq!(ledger.get("/p", &guard.key).unwrap().hits.len(), 1);
}

#[test]
fn an_unreadable_ledger_is_kept_and_writes_are_refused() {
    let dir = temp("unreadable");
    let ledger = Ledger::new(&dir);
    let path = dir.join(FILE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let broken: &[u8] = b"[{\"project\": ";
    std::fs::write(&path, broken).unwrap();
    let print = tool_code("clippy", "x");
    assert!(ledger.record("/p", &print, hit(T0, "a"), T0).is_err());
    assert!(ledger.sweep(T0).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), broken);
    assert!(ledger.rows(None).is_empty());
}

#[test]
fn a_proposed_row_whose_card_lapsed_is_offered_again() {
    let dir = temp("lapsed");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    for (at, s) in [(T0, "a"), (T0 + 1, "b")] {
        ledger.record("/p", &print, hit(at, s), at).unwrap();
    }
    let raised = ledger
        .record("/p", &print, hit(T0 + 2, "c"), T0 + 2)
        .unwrap();
    assert_eq!(raised.map(|r| r.state), Some(State::Proposed));
    let later = T0 + 3 * DAY_MS;
    ledger.record("/p", &print, hit(later, "d"), later).unwrap();
    assert!(ledger.sweep(later).unwrap().is_empty());
    let lapsed = T0 + (CARD_DAYS + 1) * DAY_MS;
    for (at, s) in [(lapsed - 2, "e"), (lapsed - 1, "f")] {
        ledger.record_quiet("/p", &print, hit(at, s)).unwrap();
    }
    let again = ledger.sweep(lapsed).unwrap();
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].proposed_ms, Some(lapsed));
}

#[test]
fn write_it_is_refused_for_never_ruled_and_a_running_builder() {
    let dir = temp("accept");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    ledger.record_quiet("/p", &print, hit(T0, "a")).unwrap();
    ledger.never("/p", &print.key).unwrap();
    assert!(ledger.accept("/p", &print.key).is_err());
    let other = tool_code("clippy", "y");
    ledger.record_quiet("/p", &other, hit(T0, "a")).unwrap();
    ledger.accept("/p", &other.key).unwrap();
    let builder = Builder {
        tool: "agy".to_string(),
        branch: branch_for(&other.key),
        folder: "/w".to_string(),
        started_ms: T0,
        state: BuildState::Running,
        model: None,
        code: None,
        error: None,
        head: None,
        pull: None,
    };
    ledger.set_builder("/p", &other.key, builder).unwrap();
    assert!(ledger.accept("/p", &other.key).is_err());
    assert_eq!(ledger.stop_running("the daemon restarted").unwrap(), 1);
    assert!(ledger.accept("/p", &other.key).is_ok());
    ledger.ruled("/p", &other.key, "LINT-Y").unwrap();
    assert!(ledger.accept("/p", &other.key).is_err());
}

#[test]
fn a_proposed_row_from_before_proposed_ms_is_stamped_not_raised() {
    let dir = temp("legacy");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    for (at, s) in [(T0, "a"), (T0 + 1, "b"), (T0 + 2, "c")] {
        ledger.record_quiet("/p", &print, hit(at, s)).unwrap();
    }
    ledger.propose("/p", &print.key, T0).unwrap();
    let path = dir.join(FILE);
    let mut rows: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    rows[0].as_object_mut().unwrap().remove("proposedMs");
    std::fs::write(&path, serde_json::to_vec(&rows).unwrap()).unwrap();
    let now = T0 + 20 * DAY_MS;
    for (at, s) in [(now - 2, "d"), (now - 1, "e"), (now, "f")] {
        ledger.record_quiet("/p", &print, hit(at, s)).unwrap();
    }
    assert!(ledger.sweep(now).unwrap().is_empty());
    assert_eq!(ledger.get("/p", &print.key).unwrap().proposed_ms, Some(now));
    let lapsed = now + (CARD_DAYS + 1) * DAY_MS;
    for (at, s) in [(lapsed - 2, "g"), (lapsed - 1, "h"), (lapsed, "i")] {
        ledger.record_quiet("/p", &print, hit(at, s)).unwrap();
    }
    assert_eq!(ledger.sweep(lapsed).unwrap().len(), 1);
}

#[test]
fn accept_with_sets_the_builder_in_the_same_step() {
    let dir = temp("accept-with");
    let ledger = Ledger::new(&dir);
    let print = tool_code("clippy", "x");
    ledger.record_quiet("/p", &print, hit(T0, "a")).unwrap();
    let running = |row: &Row| {
        Some(Builder {
            tool: "agy".to_string(),
            branch: format!("b{}", row.builder.is_some()),
            folder: "/w".to_string(),
            started_ms: T0,
            state: BuildState::Running,
            model: None,
            code: None,
            error: None,
            head: None,
            pull: None,
        })
    };
    let row = ledger.accept_with("/p", &print.key, running).unwrap();
    assert_eq!(row.state, State::Accepted);
    assert_eq!(row.builder.unwrap().branch, "bfalse");
    assert!(ledger.accept_with("/p", &print.key, running).is_err());
}

#[test]
fn notchlings_own_failures_have_their_own_source_name() {
    assert_eq!(Source::Own.as_str(), "own");
    assert_eq!(Source::parse("own"), Some(Source::Own));
    assert_ne!(Source::parse("own"), Source::parse("delegate"));
}
