use super::*;
use crate::delegate::options::Options;
use std::time::Duration;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn record(tool: Tool, session: Option<&str>, started: f64) -> Delegation {
    let options = Options {
        tool,
        prompt: "Build it".into(),
        model: Some("m1".into()),
        effort: Some("high".into()),
        folder: "/work".into(),
        out: None,
        write: true,
        map: false,
        session: None,
        timeout: Duration::from_secs(60),
        commands: Vec::new(),
    };
    let mut r = Delegation::new("parent", "/work", &options, started, 7);
    r.session = session.map(String::from);
    r
}

fn claude_record() -> Delegation {
    let mut r = record(Tool::Claude, Some("c-1"), 10.0);
    r.account = Some("a@b.c".into());
    r.commands = vec!["cargo test".into(), "git status".into()];
    r
}

fn no_files(_: &str) -> Option<String> {
    None
}

fn args(rest: &[&str]) -> Vec<String> {
    let mut list = words(&["followup"]);
    list.extend(rest.iter().map(|s| s.to_string()));
    list
}

#[test]
fn wants_only_the_followup_word() {
    assert!(wants(&words(&["followup", "x"])));
    assert!(!wants(&words(&["codex", "followup"])));
    assert!(!wants(&[]));
}

#[test]
fn find_matches_a_session_or_an_id_and_the_latest_wins() {
    let first = record(Tool::Codex, Some("s-1"), 10.0);
    let second = record(Tool::Codex, Some("s-1"), 20.0);
    let pending = record(Tool::Agy, None, 30.0);
    let all = vec![first.clone(), second.clone(), pending.clone()];
    assert_eq!(find(&all, "s-1").unwrap().started, 20.0);
    assert_eq!(find(&all, &pending.id()).unwrap().tool, "agy");
    assert_eq!(find(&all, &first.id()).unwrap().started, 10.0);
    assert!(find(&all, "nope").is_none());
    assert!(find(&all, "").is_none());
    assert!(find(&[], "s-1").is_none());
}

#[test]
fn a_short_log_stays_as_it_is() {
    assert_eq!(trim_log("  line one\nline two \n"), "line one\nline two");
}

#[test]
fn a_long_log_keeps_its_error_lines_with_context_and_the_cap() {
    let mut lines: Vec<String> = (0..2000).map(|i| format!("compiling crate {i}")).collect();
    lines[500] = "error[E0308]: mismatched types".into();
    lines[501] = "  --> src/lib.rs:4:5".into();
    lines[1500] = "thread 'a' panicked at src/x.rs".into();
    let log = lines.join("\n");
    assert!(log.len() > LOG_BYTES);
    let out = trim_log(&log);
    assert!(out.starts_with("(trimmed log)\n"));
    assert!(out.len() <= LOG_BYTES);
    assert!(out.contains("error[E0308]: mismatched types"));
    assert!(out.contains("--> src/lib.rs:4:5"));
    assert!(out.contains("compiling crate 498\ncompiling crate 499\nerror[E0308]"));
    assert!(out.contains("panicked at src/x.rs"));
    assert!(out.contains("\n...\n"));
    assert!(!out.contains("compiling crate 10\n"));
}

#[test]
fn a_huge_run_of_errors_is_cut_at_the_cap_keeping_the_end() {
    let lines: Vec<String> = (0..3000).map(|i| format!("error number {i} é")).collect();
    let out = trim_log(&lines.join("\n"));
    assert!(out.len() <= LOG_BYTES);
    assert!(out.ends_with("error number 2999 é"));
    assert!(out.starts_with("(trimmed log)\nerror number "));
}

#[test]
fn a_long_log_with_no_error_keeps_its_tail() {
    let lines: Vec<String> = (0..3000).map(|i| format!("step {i}")).collect();
    let out = trim_log(&lines.join("\n"));
    assert!(out.starts_with("(trimmed log)\nstep "));
    assert!(out.ends_with("step 2999"));
    assert!(out.len() <= LOG_BYTES);
    assert!(!out.contains("step 0\n"));
}

#[test]
fn a_claude_record_gives_the_whole_command() {
    let list = rewrite(
        &args(&["c-1", "--", "fix", "the", "test"]),
        &[claude_record()],
        &no_files,
    )
    .unwrap();
    assert_eq!(
        list,
        words(&[
            "claude",
            "--session",
            "c-1",
            "--model",
            "m1",
            "--effort",
            "high",
            "--folder",
            "/work",
            "--write",
            "--commands",
            "cargo test,git status",
            "--account",
            "a@b.c",
            "--",
            "fix the test",
        ])
    );
}

#[test]
fn a_codex_record_leaves_out_what_only_claude_takes() {
    let mut r = record(Tool::Codex, Some("x-9"), 5.0);
    r.account = Some("ignored".into());
    r.commands = vec!["ls".into()];
    let list = rewrite(&args(&["x-9", "--", "again"]), &[r], &no_files).unwrap();
    assert_eq!(
        list,
        words(&[
            "codex",
            "--session",
            "x-9",
            "--model",
            "m1",
            "--effort",
            "high",
            "--folder",
            "/work",
            "--write",
            "--",
            "again",
        ])
    );
}

#[test]
fn a_writing_job_without_commands_keeps_none_and_agy_keeps_its_list() {
    let mut claude = record(Tool::Claude, Some("c-2"), 5.0);
    claude.commands.clear();
    let list = rewrite(&args(&["c-2", "--", "again"]), &[claude], &no_files).unwrap();
    let at = list.iter().position(|a| a == "--commands").unwrap();
    assert_eq!(list[at + 1], NO_COMMANDS);
    let mut agy = record(Tool::Agy, Some("g-5"), 5.0);
    agy.commands = vec!["cargo test".into(), "git diff".into()];
    let list = rewrite(&args(&["g-5", "--", "again"]), &[agy], &no_files).unwrap();
    let at = list.iter().position(|a| a == "--commands").unwrap();
    assert_eq!(list[at + 1], "cargo test,git diff");
    let mut read = record(Tool::Claude, Some("c-3"), 5.0);
    read.write = false;
    let list = rewrite(&args(&["c-3", "--", "again"]), &[read], &no_files).unwrap();
    assert!(!list.iter().any(|a| a == "--commands"));
    assert_eq!(kept_commands(&[]), NO_COMMANDS);
}

#[test]
fn flags_the_user_passes_win_and_pass_through() {
    let list = rewrite(
        &args(&[
            "c-1",
            "--model",
            "other",
            "--timeout",
            "90",
            "--json",
            "--write",
            "--account",
            "z@y.x",
            "--commands",
            "ls",
            "--",
            "go",
        ]),
        &[claude_record()],
        &no_files,
    )
    .unwrap();
    assert_eq!(
        list,
        words(&[
            "claude",
            "--session",
            "c-1",
            "--effort",
            "high",
            "--folder",
            "/work",
            "--model",
            "other",
            "--timeout",
            "90",
            "--json",
            "--write",
            "--account",
            "z@y.x",
            "--commands",
            "ls",
            "--",
            "go",
        ])
    );
}

#[test]
fn a_job_id_finds_its_record() {
    let r = record(Tool::Agy, Some("g-2"), 3.0);
    let list = rewrite(&args(&[&r.id(), "--", "more"]), &[r], &no_files).unwrap();
    assert_eq!(&list[..3], &words(&["agy", "--session", "g-2"])[..]);
}

#[test]
fn map_passes_through_to_the_delegate_command() {
    let list = rewrite(
        &args(&["c-1", "--map", "--", "go"]),
        &[claude_record()],
        &no_files,
    )
    .unwrap();
    assert!(list.contains(&"--map".to_string()));
    assert_eq!(list.last().unwrap(), "go");
}

#[test]
fn without_a_record_the_tool_flag_names_the_session_anyway() {
    let list = rewrite(
        &args(&["--tool", "antigravity", "abc-1", "--json", "--", "hi"]),
        &[],
        &no_files,
    )
    .unwrap();
    assert_eq!(
        list,
        words(&["agy", "--session", "abc-1", "--json", "--", "hi"])
    );
}

#[test]
fn each_mistake_has_its_words() {
    let one = [claude_record()];
    let err = |list: &[&str]| rewrite(&args(list), &one, &no_files).unwrap_err();
    assert_eq!(
        err(&["--", "text"]),
        "followup needs a job: the session id of the job."
    );
    assert_eq!(err(&["c-1"]), "followup needs the text to send after --.");
    assert_eq!(
        err(&["c-1", "--"]),
        "followup needs the text to send after --."
    );
    assert_eq!(
        err(&["nope", "--", "x"]),
        "No delegated job nope here. Pass --tool <codex|agy|claude> to continue that session anyway."
    );
    assert_eq!(
        err(&["c-1", "--file", "/missing.log", "--", "x"]),
        "Couldn't read /missing.log."
    );
    assert_eq!(err(&["c-1", "--model"]), "--model needs a value.");
    assert_eq!(err(&["c-1", "--tool"]), "--tool needs a value.");
    assert_eq!(err(&["c-1", "--file", "--", "x"]), "--file needs a value.");
    assert_eq!(
        err(&["c-1", "--bogus", "--", "x"]),
        "Unknown option --bogus."
    );
    assert_eq!(
        err(&["--tool", "gemini", "nope", "--", "x"]),
        "Unknown tool gemini. Use codex, agy or claude."
    );
}

#[test]
fn a_log_file_is_trimmed_and_appended_after_the_text() {
    let read = |path: &str| (path == "build.log").then(|| "error: boom\nmore".to_string());
    let list = rewrite(
        &args(&["--file", "build.log", "c-1", "--", "fix it"]),
        &[claude_record()],
        &read,
    )
    .unwrap();
    assert_eq!(list.last().unwrap(), "fix it\n\nLog:\nerror: boom\nmore");
    let big = |_: &str| Some(format!("{}\nerror: x", "ok line\n".repeat(5000)));
    let list = rewrite(
        &args(&["--file", "b.log", "c-1", "--", "fix it"]),
        &[claude_record()],
        &big,
    )
    .unwrap();
    let text = list.last().unwrap();
    assert!(text.starts_with("fix it\n\nLog:\n(trimmed log)\n"));
    assert!(text.len() < "fix it\n\nLog:\n".len() + LOG_BYTES + 1);
}

#[test]
fn the_line_names_the_session_the_tool_and_the_account() {
    let mut o = Outcome::new(Tool::Agy);
    assert_eq!(line(&o), None);
    o.session = Some("s-3".into());
    assert_eq!(
        line(&o).unwrap(),
        "notchling delegate followup s-3 --tool agy --"
    );
    o.tool = Tool::Claude;
    o.account = Some("a@b.c".into());
    assert_eq!(
        line(&o).unwrap(),
        "notchling delegate followup s-3 --tool claude --account a@b.c --"
    );
}

#[test]
fn a_second_word_before_the_separator_is_refused() {
    assert!(scan(&args(&["s-1", "extra", "--", "x"])).is_err());
    assert!(scan(&args(&["s-1", "--", "x"])).is_ok());
}
