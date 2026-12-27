use super::*;
use std::path::PathBuf;

fn sh(script: &str) -> TurnSpec {
    TurnSpec {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), script.into()],
        cwd: "/".into(),
        env: Vec::new(),
        own_group: false,
        stdin: None,
        keep_fd: None,
    }
}

fn drain(process: &Arc<dyn ToolProcess>) -> (Vec<ToolLine>, ExitInfo) {
    let mut lines = Vec::new();
    loop {
        match process.next() {
            Next::Line(line) => lines.push(line),
            Next::Exited(info) => return (lines, info),
        }
    }
}

fn out(text: &str) -> ToolLine {
    ToolLine {
        stream: Stream::Out,
        text: text.into(),
    }
}

#[test]
fn the_prompt_reaches_the_tool_on_stdin() {
    let mut spec = sh("cat");
    spec.stdin = Some("a long prompt\nsecond line".into());
    let process = RealSpawner.spawn(&spec).expect("starts");
    let (lines, exit) = drain(&process);
    assert_eq!(exit.code, Some(0));
    let outs: Vec<String> = lines
        .iter()
        .filter(|l| l.stream == Stream::Out)
        .map(|l| l.text.clone())
        .collect();
    assert_eq!(outs, vec!["a long prompt", "second line"]);
}

#[test]
fn it_reads_both_streams_and_the_exit_code() {
    let process = RealSpawner
        .spawn(&sh("echo one; echo two 1>&2; echo three; exit 3"))
        .expect("starts");
    let (lines, exit) = drain(&process);
    assert_eq!(exit.code, Some(3));
    assert!(!exit.signaled);
    let outs: Vec<_> = lines.iter().filter(|l| l.stream == Stream::Out).collect();
    assert_eq!(outs, [&out("one"), &out("three")]);
    assert!(lines
        .iter()
        .any(|l| l.stream == Stream::Err && l.text == "two"));
    assert_eq!(process.next(), Next::Exited(exit));
}

#[test]
fn no_color_is_never_passed_and_the_environment_applies() {
    std::env::set_var("NO_COLOR", "1");
    let mut spec = sh("echo [${NO_COLOR-unset}][${NL_PROBE-unset}]");
    spec.env.push(("NL_PROBE".into(), Some("x".into())));
    let (lines, _) = drain(&RealSpawner.spawn(&spec).expect("starts"));
    assert_eq!(lines, [out("[unset][x]")]);
}

#[test]
fn the_callers_session_is_not_passed_on_and_what_the_turn_sets_wins() {
    for name in ["CLAUDE_CODE_SESSION_ID", "CLAUDE_JOB_DIR", "CLAUDE_EFFORT"] {
        std::env::set_var(name, "of the caller");
    }
    let mut spec = sh(
        "echo [${CLAUDE_CODE_SESSION_ID-unset}][${CLAUDE_JOB_DIR-unset}][${CLAUDE_EFFORT-unset}]",
    );
    spec.env.push(("CLAUDE_EFFORT".into(), Some("high".into())));
    let (lines, _) = drain(&RealSpawner.spawn(&spec).expect("starts"));
    assert_eq!(lines, [out("[unset][unset][high]")]);
}

#[test]
fn it_runs_in_the_given_folder() {
    let (lines, _) = drain(&RealSpawner.spawn(&sh("pwd")).expect("starts"));
    assert_eq!(lines, [out("/")]);
}

#[test]
fn interrupt_is_sigint_and_a_stop_is_not_a_failure() {
    let process = RealSpawner
        .spawn(&sh(
            "trap 'kill $child; exit 130' INT; sleep 30 & child=$!; echo ready; wait",
        ))
        .expect("starts");
    assert_eq!(process.next(), Next::Line(out("ready")));
    process.interrupt();
    let (_, exit) = drain(&process);
    assert!(exit.signaled || exit.code == Some(130), "{exit:?}");
    assert_eq!(super::super::plan::failure_of(&exit, ""), None);
    process.interrupt();
}

#[test]
fn a_line_over_the_cap_is_cut_not_buffered() {
    let (lines, exit) = drain(
        &RealSpawner
            .spawn(&sh(
                "head -c 3000000 /dev/zero | tr '\\0' 'a'; echo; echo after",
            ))
            .expect("starts"),
    );
    assert_eq!(exit.code, Some(0));
    assert_eq!(lines.len(), 2, "{}", lines.len());
    assert_eq!(lines[0].text.len(), MAX_LINE_BYTES);
    assert_eq!(lines[1], out("after"));
}

#[test]
fn a_grandchild_holding_the_pipe_does_not_hold_the_turn_open() {
    let started = Instant::now();
    let (lines, exit) = drain(
        &RealSpawner
            .spawn(&sh("echo done; sleep 20 &"))
            .expect("starts"),
    );
    assert_eq!(exit.code, Some(0));
    assert_eq!(lines, [out("done")]);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_program_that_is_not_there_is_a_spawn_error() {
    let spec = TurnSpec {
        program: PathBuf::from("/no/such/codex"),
        args: Vec::new(),
        cwd: "/".into(),
        env: Vec::new(),
        own_group: false,
        stdin: None,
        keep_fd: None,
    };
    assert!(RealSpawner.spawn(&spec).is_err());
    let mut spec = sh("true");
    spec.cwd = "/no/such/folder".into();
    assert!(RealSpawner.spawn(&spec).is_err());
}

#[test]
fn the_capped_reader_handles_the_edges() {
    let read = |bytes: &[u8], cap: usize| {
        let mut got = Vec::new();
        read_capped_lines(bytes, cap, |l| {
            got.push(l);
            true
        });
        got
    };
    assert_eq!(read(b"a\nb\n", 10), ["a", "b"]);
    assert_eq!(read(b"a\r\nb", 10), ["a", "b"], "no final newline, CRLF");
    assert_eq!(read(b"abcdef\nxy\n", 3), ["abc", "xy"]);
    assert_eq!(read(b"\n\n", 3), ["", ""]);
    assert!(read(b"", 3).is_empty());
    let mut count = 0;
    read_capped_lines(&b"a\nb\nc\n"[..], 10, |_| {
        count += 1;
        false
    });
    assert_eq!(count, 1, "stops when asked");
}

#[test]
fn a_process_in_its_own_group_takes_its_children_down_when_killed() {
    let mut spec = sh("sleep 60 & echo $!; wait");
    spec.own_group = true;
    let process = RealSpawner.spawn(&spec).expect("starts");
    let Next::Line(line) = process.next() else {
        panic!("no line");
    };
    let child: i32 = line.text.trim().parse().expect("a pid");
    assert_eq!(unsafe { libc::kill(child, 0) }, 0);
    process.kill();
    let (_, exit) = drain(&process);
    assert!(exit.signaled);
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while unsafe { libc::kill(child, 0) } == 0 && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(unsafe { libc::kill(child, 0) }, -1);
}

#[test]
fn a_group_is_still_stopped_after_its_leader_was_reaped() {
    let mut spec = sh("sleep 30 >/dev/null 2>&1 & echo $!");
    spec.own_group = true;
    let process = RealSpawner.spawn(&spec).expect("starts");
    let (lines, exit) = drain(&process);
    assert_eq!(exit.code, Some(0));
    let left: i32 = lines[0].text.trim().parse().expect("a pid");
    // SAFETY: signal 0 delivers nothing; `kill` only checks that the process exists.
    assert_eq!(unsafe { libc::kill(left, 0) }, 0, "the grandchild runs");
    process.kill();
    process.kill();
    let deadline = Instant::now() + Duration::from_secs(5);
    // SAFETY: as above.
    while unsafe { libc::kill(left, 0) } == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: as above.
    assert_ne!(
        unsafe { libc::kill(left, 0) },
        0,
        "the grandchild was stopped"
    );
}

#[test]
fn a_reaped_leader_whose_pid_now_names_another_process_is_not_signalled() {
    assert!(group_still_ours(true, Some(5), Some(9)));
    assert!(group_still_ours(false, Some(5), None));
    assert!(group_still_ours(false, None, None));
    assert!(group_still_ours(false, Some(5), Some(5)));
    assert!(!group_still_ours(false, Some(5), Some(9)));
    assert!(!group_still_ours(false, None, Some(9)));
}

#[test]
fn the_leader_start_is_known_while_it_runs() {
    let mut spec = sh("sleep 30");
    spec.own_group = true;
    let process = RealSpawner.spawn(&spec).expect("starts");
    let pid = process.pid().expect("a pid");
    let start = start_of(pid);
    assert!(start.is_some());
    assert_eq!(start, start_of(pid));
    process.kill();
    let (_, exit) = drain(&process);
    assert!(exit.signaled);
    assert_ne!(start_of(pid), start);
}
