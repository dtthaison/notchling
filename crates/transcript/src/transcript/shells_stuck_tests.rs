use super::*;

const SELF_LOOP: &str =
    "while pgrep -f cargo-build-worker > /dev/null; do sleep 5; done; echo done";
const QUOTED: &str = "while pgrep -f \"npm run dev\"; do sleep 10; done";
const BRACKET: &str = "while pgrep -f '[c]argo-build-worker'; do sleep 5; done";
const WRAPPED: &str = "bash -c 'until ! pgrep -fl vite; do sleep 2; done && echo ok'";
const NAME_ONLY: &str = "while pgrep vite >/dev/null; do sleep 5; done";
const EXACT: &str = "while pgrep -fx 'sleep 100'; do sleep 5; done";
const BUILD: &str = "cargo build --release 2>&1 | tail -20";
const PLAIN_SLEEP: &str = "sleep 600 && echo done";

#[test]
fn a_pgrep_f_pattern_in_its_own_command_matches_itself() {
    assert!(matches_itself(SELF_LOOP));
    assert!(matches_itself(QUOTED));
    assert!(matches_itself(WRAPPED));
    assert_eq!(
        looks_stuck(SELF_LOOP, Some(10)),
        Some(Stuck::Itself),
        "at any age"
    );
    assert_eq!(looks_stuck(SELF_LOOP, None), Some(Stuck::Itself));
}

#[test]
fn the_bracket_trick_the_exact_flag_and_a_name_only_pgrep_do_not_match_themselves() {
    assert!(!matches_itself(BRACKET));
    assert!(!matches_itself(EXACT));
    assert!(!matches_itself(NAME_ONLY));
    assert!(!matches_itself(BUILD));
}

#[test]
fn patterns_come_out_of_the_command() {
    assert_eq!(pgrep_patterns(SELF_LOOP), vec!["cargo-build-worker"]);
    assert_eq!(pgrep_patterns(QUOTED), vec!["npm run dev"]);
    assert_eq!(pgrep_patterns(BRACKET), vec!["[c]argo-build-worker"]);
    assert_eq!(pgrep_patterns(WRAPPED), vec!["vite"]);
    assert_eq!(
        pgrep_patterns("while pgrep -u me -f worker; do sleep 1; done"),
        vec!["worker"]
    );
    assert_eq!(
        pgrep_patterns("while pgrep -af worker; do sleep 1; done"),
        vec!["worker"]
    );
    assert!(pgrep_patterns(NAME_ONLY).is_empty());
}

#[test]
fn a_wait_loop_needs_a_loop_pgrep_and_sleep() {
    assert!(is_wait_loop(SELF_LOOP));
    assert!(is_wait_loop(NAME_ONLY));
    assert!(is_wait_loop(WRAPPED));
    assert!(!is_wait_loop(PLAIN_SLEEP));
    assert!(!is_wait_loop("pgrep -f vite; sleep 5"));
    assert!(!is_wait_loop("while true; do sleep 5; done"));
    assert!(!is_wait_loop("echo meanwhile pgrep sleep"));
}

#[test]
fn a_wait_loop_looks_stuck_only_after_thirty_minutes() {
    assert_eq!(looks_stuck(NAME_ONLY, Some(STUCK_AFTER_S)), None);
    assert_eq!(looks_stuck(NAME_ONLY, None), None);
    assert_eq!(
        looks_stuck(NAME_ONLY, Some(STUCK_AFTER_S + 1)),
        Some(Stuck::LongLoop)
    );
    assert_eq!(looks_stuck(BUILD, Some(99_999)), None);
    assert_eq!(looks_stuck(PLAIN_SLEEP, Some(99_999)), None);
}

#[test]
fn running_time_comes_from_the_start() {
    assert_eq!(running_secs(Some(1000.0), 1047.0), Some(47));
    assert_eq!(running_secs(Some(1000.0), 900.0), Some(0));
    assert_eq!(running_secs(None, 900.0), None);
    assert_eq!(running_secs(Some(0.0), 900.0), None);
}

#[test]
fn only_a_loop_that_keeps_going_while_the_match_exists_waits_for_itself() {
    assert!(!matches_itself("pgrep -f my-dev-server || npm run dev"));
    assert!(!matches_itself(
        "pkill -f old; pgrep -f old || ./run-server"
    ));
    assert!(!matches_itself(
        "until pgrep -f my-server; do sleep 1; done && npm test"
    ));
    assert!(!matches_itself(
        "while ! pgrep -f my-server; do sleep 1; done && npm test"
    ));
    assert!(matches_itself(
        "until ! pgrep -f my-server; do sleep 1; done && npm test"
    ));
    assert!(matches_itself("while pgrep -f my-server; do sleep 1; done"));
    assert_eq!(
        looks_stuck("pgrep -f my-dev-server || npm run dev", Some(5)),
        None
    );
}

#[test]
fn a_pgrep_scoped_to_a_parent_pidfile_group_session_or_terminal_cannot_match_itself() {
    for scoped in [
        "while pgrep -P 123 -f worker; do sleep 1; done",
        "while pgrep -F app.pid -f worker; do sleep 1; done",
        "while pgrep -g 55 -f worker; do sleep 1; done",
        "while pgrep -s 55 -f worker; do sleep 1; done",
        "while pgrep -t ttys001 -f worker; do sleep 1; done",
        "while pgrep -vf worker; do sleep 1; done",
        "while pgrep --parent 123 --full worker; do sleep 1; done",
        "while pgrep --pidfile=app.pid --full worker; do sleep 1; done",
    ] {
        assert!(!matches_itself(scoped), "{scoped}");
    }
    assert!(matches_itself(
        "while pgrep --uid me --full worker; do sleep 1; done"
    ));
}

#[test]
fn a_pattern_built_by_the_shell_or_not_a_regex_is_not_called_itself() {
    for built in [
        "while pgrep -f $(cat pidfile); do sleep 1; done",
        "while pgrep -f \"${PATTERN}\"; do sleep 1; done",
        "while pgrep -f \"$PATTERN\"; do sleep 1; done",
        "while pgrep -f `cat name`; do sleep 1; done",
        "while pgrep -f 'a(b'; do sleep 1; done",
        "while pgrep -f 'zzz$'; do sleep 1; done",
    ] {
        assert!(!matches_itself(built), "{built}");
    }
}

#[test]
fn an_escaped_quote_stays_inside_a_double_quoted_pattern() {
    let command = r#"while pgrep -f "say \"hi\" now"; do sleep 1; done"#;
    assert_eq!(pgrep_patterns(command), vec![r#"say "hi" now"#]);
    assert!(!matches_itself(command));
    let plain = r#"while pgrep -f "a\\b"; do sleep 1; done"#;
    assert_eq!(pgrep_patterns(plain), vec![r"a\b"]);
}

#[test]
fn an_empty_quoted_argument_does_not_end_the_parse() {
    for command in [
        r#"while pgrep -u "" -f worker; do sleep 1; done"#,
        "while pgrep -u '' -f worker; do sleep 1; done",
    ] {
        assert_eq!(pgrep_patterns(command), vec!["worker"], "{command}");
        assert!(matches_itself(command), "{command}");
    }
    assert_eq!(
        pgrep_patterns("while pgrep -f ''; do sleep 1; done"),
        vec![""]
    );
}

#[test]
fn a_loop_followed_by_a_real_command_is_not_a_long_wait() {
    let then_run = "until ! pgrep postgres; do sleep 1; done && ./run-app";
    assert!(!is_wait_loop(then_run));
    assert_eq!(looks_stuck(then_run, Some(STUCK_AFTER_S + 1)), None);
    assert!(is_wait_loop(
        "while pgrep vite; do sleep 1; done && echo ready"
    ));
    assert!(is_wait_loop("while pgrep vite; do sleep 1; done; true"));
    assert!(is_wait_loop("while pgrep vite; do sleep 1; done"));
}

#[test]
fn a_shape_is_the_same_whether_computed_or_cached() {
    let shape = shape_of(SELF_LOOP);
    assert!(shape.itself && shape.wait_loop);
    assert_eq!(shape_of(SELF_LOOP), shape);
    assert_eq!(stuck_by(shape, Some(1)), Some(Stuck::Itself));
    assert_eq!(stuck_by(Shape::default(), Some(99_999)), None);
}

fn odd_inputs() -> Vec<String> {
    let pieces = [
        "pgrep", " ", "-f", "-a", "\"", "'", "\\", "$", "`", "x", ";", "&&", "while", "do", "done",
        "sleep", "\n", "é", "--full", "-u", "=",
    ];
    let mut out: Vec<String> = vec![
        "pgrep \"-f".into(),
        "pgrep \"-a".into(),
        "pgrep \"--full".into(),
        "sh -c \"pgrep -a\" && echo \"-f".into(),
        "while pgrep -f \"worker; do sleep 1; done".into(),
        "pgrep -f 'worker".into(),
        "pgrep x\"-f".into(),
        "pgrep -f \"a\\".into(),
    ];
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    for _ in 0..4000 {
        let mut text = String::new();
        for _ in 0..(seed % 9 + 1) {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            text.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
        }
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        out.push(text);
    }
    out
}

#[test]
fn odd_commands_always_finish() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for command in odd_inputs() {
            let _ = (
                pgrep_patterns(&command),
                matches_itself(&command),
                is_wait_loop(&command),
            );
        }
        let _ = tx.send(());
    });
    assert!(
        rx.recv_timeout(std::time::Duration::from_secs(20)).is_ok(),
        "a parse never ends"
    );
}

#[test]
fn an_unclosed_quote_ends_the_parse_without_a_pattern() {
    for command in [
        "while pgrep \"-f worker; do sleep 1; done",
        "while pgrep -f 'worker; do sleep 1; done",
    ] {
        assert!(pgrep_patterns(command).is_empty(), "{command}");
        assert!(!matches_itself(command), "{command}");
    }
}

#[test]
fn servers_and_watchers_are_quiet_by_nature() {
    for command in [
        "npm run dev",
        "cd site && PORT=3000 pnpm --filter web dev 2>&1 | tee dev.log",
        "nohup npx vite --host > vite.log 2>&1 &",
        "yarn start; echo \"exit $?\"",
        "cargo watch -x test",
        "tsc -w",
        "npm test -- --watch",
        "python3 -m http.server 8000",
        "python manage.py runserver",
        "bundle exec rails s",
        "docker compose -f dev.yml up",
        "docker logs -f api | grep --line-buffered ERROR",
        "kubectl -n prod port-forward svc/api 8080:80",
        "tail -n 50 -F app.log",
        "ssh -N -L 8080:localhost:80 host",
    ] {
        assert!(quiet_by_nature(command), "{command}");
    }
}

#[test]
fn a_command_that_should_end_is_not_quiet_by_nature() {
    for command in [
        "cargo test --workspace",
        "npm run build",
        "npm test",
        "vite build",
        "gh pr checks 12 --watch",
        "gh run watch 123",
        "until [ -f build.done ]; do sleep 5; done",
        "tail -f app.log | grep -q ready",
        "tail -f app.log | head -1",
        "npm run dev | grep -m1 listening",
        "docker compose up -d",
        "npm run dev & sleep 5 && cargo test",
        "echo 'npm run dev'",
        "read answer",
        "echo \"unclosed",
        "",
    ] {
        assert!(!quiet_by_nature(command), "{command}");
    }
}
