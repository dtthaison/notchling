use super::*;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use notchling_engine::machines::runner::{Call, CommandResult, ScriptedRunner};

const ME: u32 = 501;
const STARTED: &str = "Tue Dec 22 06:05:00 2026";
const BUNDLED: &str = "/Applications/Notchling.app/Contents/MacOS/notchling";
const BUILT: &str = "/repo/target/debug/notchling";

fn left() -> Seen {
    Seen {
        uid: ME,
        pid: 4242,
        generation: Some(1),
        serves_socket: true,
        exe: None,
        exe_gone: true,
        saved: Some(PathBuf::from(BUNDLED)),
    }
}

fn said(code: i32, out: &str) -> CommandResult {
    CommandResult::new(code, out, "")
}

fn machine(starts: &'static [&'static str], dies: bool) -> ScriptedRunner {
    let runner = ScriptedRunner::new();
    let asked = Arc::new(AtomicUsize::new(0));
    runner
        .on_call(
            |argv| argv[0].ends_with("ps"),
            move |_: &Call| {
                let n = asked.fetch_add(1, Ordering::SeqCst);
                said(0, starts[n.min(starts.len() - 1)])
            },
        )
        .on(|argv| argv[1] == "-TERM", said(0, ""))
        .on(|argv| argv[1] == "-0", said(i32::from(dies), ""));
    runner
}

fn signals(runner: &ScriptedRunner) -> Vec<String> {
    runner
        .calls()
        .into_iter()
        .filter(|c| c.argv[0].ends_with("kill") && c.argv[1] != "-0")
        .map(|c| c.argv[1..].join(" "))
        .collect()
}

fn run(seen: Seen, runner: &ScriptedRunner, may_signal: bool) -> Replaced {
    replace(
        &move || Some(seen.clone()),
        runner,
        ME,
        Duration::from_millis(300),
        may_signal,
    )
}

#[test]
fn one_that_quits_a_moment_after_the_signal_is_waited_for() {
    let runner = ScriptedRunner::new();
    let polls = Arc::new(AtomicUsize::new(0));
    let asked = polls.clone();
    runner
        .on_call(
            |argv| argv[1] == "-0",
            move |_: &Call| said(i32::from(asked.fetch_add(1, Ordering::SeqCst) > 0), ""),
        )
        .on(|argv| argv[0].ends_with("ps"), said(0, STARTED));
    let stopped = replace(&|| Some(left()), &runner, ME, Duration::from_secs(20), true);
    assert_eq!(stopped, Replaced::Stopped(4242));
    assert_eq!(polls.load(Ordering::SeqCst), 2);
}

#[test]
fn a_leftover_gets_one_term_and_is_reported_stopped() {
    let runner = machine(&[STARTED], true);
    assert_eq!(run(left(), &runner, true), Replaced::Stopped(4242));
    assert_eq!(signals(&runner), ["-TERM 4242"]);
}

#[test]
fn one_that_stays_is_never_killed() {
    let runner = machine(&[STARTED], false);
    assert_eq!(
        run(left(), &runner, true),
        Replaced::Stuck(Holder::Stuck { pid: 4242 })
    );
    assert_eq!(signals(&runner), ["-TERM 4242"]);
}

#[test]
fn a_reused_pid_is_not_signalled() {
    let runner = machine(&[STARTED, "Tue Dec 22 06:06:00 2026"], true);
    assert!(matches!(run(left(), &runner, true), Replaced::Left(_)));
    assert_eq!(signals(&runner), Vec::<String>::new());
}

#[test]
fn a_socket_that_changed_hands_is_not_signalled() {
    let runner = machine(&[STARTED], true);
    let looked = AtomicUsize::new(0);
    let look = || {
        let pid = 4242 + looked.fetch_add(1, Ordering::SeqCst) as u32;
        Some(Seen { pid, ..left() })
    };
    let got = replace(&look, &runner, ME, Duration::from_millis(300), true);
    assert!(matches!(got, Replaced::Left(_)));
    assert_eq!(signals(&runner), Vec::<String>::new());
}

#[test]
fn what_is_not_a_leftover_is_left_running_and_named() {
    let built = PathBuf::from(BUILT);
    let cases = [
        (Seen { uid: 0, ..left() }, Holder::OtherUser { pid: 4242 }),
        (
            Seen {
                exe: Some(built.clone()),
                exe_gone: false,
                saved: Some(built.clone()),
                ..left()
            },
            Holder::Program {
                pid: 4242,
                program: built,
            },
        ),
        (
            Seen {
                exe_gone: false,
                saved: None,
                ..left()
            },
            Holder::Unnamed { pid: 4242 },
        ),
    ];
    for (seen, holder) in cases {
        let runner = machine(&[STARTED], true);
        assert_eq!(run(seen, &runner, true), Replaced::Left(holder));
        assert!(runner.calls().is_empty());
    }
}

#[test]
fn after_the_one_try_nothing_more_is_signalled() {
    let runner = machine(&[STARTED], true);
    assert!(matches!(run(left(), &runner, false), Replaced::Left(_)));
    assert!(runner.calls().is_empty());
}

#[test]
fn nobody_on_the_socket_is_nothing_to_do() {
    let runner = machine(&[STARTED], true);
    let got = replace(&|| None, &runner, ME, Duration::from_millis(300), true);
    assert_eq!(got, Replaced::Nobody);
}
