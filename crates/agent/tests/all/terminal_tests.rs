#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::cli::{self, Deps};
use notchling_agent::instructions;
use notchling_agent::secrets::MapEnv;
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::Value;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Shared {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).to_string()
    }
}

struct Sit(Duration);

impl Read for Sit {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(self.0);
        Ok(0)
    }
}

struct Run {
    code: i32,
    screen: String,
    out: String,
    err: String,
}

fn models() -> ScriptedAnswer {
    ScriptedAnswer::new(
        200,
        r#"{"data":[{"id":"q","max_model_len":8192},{"id":"other"}]}"#,
    )
}

fn terminal(
    f: &Arc<ScriptedStream>,
    home: &Path,
    folder: &Path,
    input: Box<dyn std::io::BufRead + Send>,
    extra: &[&str],
) -> Run {
    let screen = Shared::default();
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: f.clone(),
        cancel: cancel(),
        default_home: home.to_path_buf(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: Some((input, Box::new(screen.clone()))),
    };
    let mut args: Vec<String> = vec![folder.display().to_string()];
    args.extend(
        [
            "--base-url",
            "http://127.0.0.1:1/v1",
            "--model",
            "q",
            "--tools",
            "full",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    args.extend(extra.iter().map(|s| s.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run(&args, &mut deps, &mut out, &mut err);
    Run {
        code,
        screen: screen.text(),
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn typed(lines: &str) -> Box<dyn std::io::BufRead + Send> {
    Box::new(Cursor::new(lines.as_bytes().to_vec()))
}

fn write_call(id: &str, path: &Path) -> ScriptedAnswer {
    tool_answer(
        id,
        "Write",
        &serde_json::json!({"file_path": path.display().to_string(), "content": "x"}).to_string(),
    )
}

fn files_named(home: &Path, ext: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![home.join("sessions")];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == ext) {
                found.push(p);
            }
        }
    }
    found
}

fn session_id(err: &str) -> String {
    err.split("--resume ").nth(1).unwrap().trim().to_string()
}

#[test]
fn the_terminal_asks_before_a_write_and_obeys_y_and_n_then_exits() {
    let f = fake();
    let (home, folder) = (temp("repl-home"), temp("repl-folder"));
    let (yes, no) = (folder.join("yes.txt"), folder.join("no.txt"));
    f.push(Ok(models()));
    f.push(Ok(write_call("c1", &yes)));
    f.push(Ok(text_answer("Wrote it.")));
    f.push(Ok(write_call("c2", &no)));
    f.push(Ok(text_answer("Left it.")));
    let r = terminal(
        &f,
        &home,
        &folder,
        typed("write one\ny\nwrite two\nn\n/help\n/todos\n/nope\n/exit\n"),
        &[],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(yes.exists());
    assert!(!no.exists());
    assert!(r.screen.contains("[Write] "), "{}", r.screen);
    assert!(r.screen.contains("Allow Write"));
    assert!(r.screen.contains("Wrote it."));
    assert!(r.screen.contains("failed: The user denied this."));
    assert!(r.screen.contains("/exit   leave"));
    assert!(r.screen.contains("No todos."));
    assert!(r.screen.contains("isn't a command"));
    assert!(r.out.is_empty());
    let transcript = std::fs::read_to_string(&files_named(&home, "jsonl")[0]).unwrap();
    assert!(transcript.contains(r#""source":"terminal""#));
    assert!(transcript.contains(r#""window":8192"#));
    assert!(transcript.contains(r#""state":"deny""#));
}

fn transcripts_text(home: &Path) -> String {
    files_named(home, "jsonl")
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

fn last_body(f: &Arc<ScriptedStream>) -> String {
    String::from_utf8(f.requests().last().unwrap().body.clone().unwrap()).unwrap()
}

#[test]
fn a_bang_line_runs_in_the_folder_prints_the_output_and_the_next_turn_sees_it() {
    let f = fake();
    let (home, folder) = (temp("bang-home"), temp("bang-folder"));
    f.push(Ok(models()));
    f.push(Ok(text_answer("It printed it.")));
    let r = terminal(
        &f,
        &home,
        &folder,
        typed("!echo bang-out\nwhat did it print\n/exit\n"),
        &["--no-sandbox"],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.screen.contains("bang-out"), "{}", r.screen);
    assert!(r.screen.contains("It printed it."));
    assert_eq!(f.requests().len(), 2);
    let sent = last_body(&f);
    assert!(sent.contains("!echo bang-out"), "{sent}");
    assert!(sent.contains("bang-out"));
    assert!(sent.contains("what did it print"));
    let transcript = transcripts_text(&home);
    assert!(transcript.contains("!echo bang-out"));
    assert!(transcript.contains("bang-out"));
    assert!(transcript.contains(r#""id":"s1""#));
    assert!(transcript.contains(r#""id":"u1""#));
    assert!(!transcript.contains(r#""state":"waiting""#));
}

#[test]
fn a_bang_line_runs_in_the_session_folder() {
    let f = fake();
    let (home, folder) = (temp("bang-pwd-home"), temp("bang-pwd-folder"));
    f.push(Ok(models()));
    let r = terminal(
        &f,
        &home,
        &folder,
        typed("!pwd\n/exit\n"),
        &["--no-sandbox"],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    let name = folder.file_name().unwrap().to_str().unwrap();
    assert!(r.screen.contains(name), "{}", r.screen);
}

#[test]
fn a_bang_line_obeys_deny_rules_and_plan_mode() {
    let f = fake();
    let (home, folder) = (temp("bang-plan-home"), temp("bang-plan-folder"));
    f.push(Ok(models()));
    let r = terminal(
        &f,
        &home,
        &folder,
        typed("!echo x\n/exit\n"),
        &["--mode", "plan", "--no-sandbox"],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.screen.contains("Plan mode"), "{}", r.screen);
    let transcript = transcripts_text(&home);
    assert!(!transcript.contains(r#""id":"s1""#));
    assert!(transcript.contains(r#""state":"deny""#));

    let f = fake();
    let (home, folder) = (temp("bang-deny-home"), temp("bang-deny-folder"));
    f.push(Ok(models()));
    let r = terminal(
        &f,
        &home,
        &folder,
        typed("!echo x\n/exit\n"),
        &["--no-sandbox", "--deny", "Bash"],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.screen.contains("A rule denies this"), "{}", r.screen);
    assert!(!transcripts_text(&home).contains(r#""id":"s1""#));
}

#[test]
fn a_bare_bang_asks_for_a_command() {
    let f = fake();
    let (home, folder) = (temp("bang-bare-home"), temp("bang-bare-folder"));
    f.push(Ok(models()));
    let r = terminal(&f, &home, &folder, typed("!\n/exit\n"), &["--no-sandbox"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.screen.contains("Type a command after !"), "{}", r.screen);
    assert!(!transcripts_text(&home).contains(r#""id":"s1""#));
    assert_eq!(f.requests().len(), 1);
}

#[test]
fn help_lists_the_bang_command() {
    let f = fake();
    let (home, folder) = (temp("bang-help-home"), temp("bang-help-folder"));
    f.push(Ok(models()));
    let r = terminal(&f, &home, &folder, typed("/help\n/exit\n"), &[]);
    assert!(r.screen.contains("!command"), "{}", r.screen);
}

#[test]
fn a_bang_line_comes_back_on_resume_and_the_next_one_gets_the_next_id() {
    let f = fake();
    let (home, folder) = (temp("bang-resume-home"), temp("bang-resume-folder"));
    f.push(Ok(models()));
    f.push(Ok(text_answer("Hello.")));
    let r = terminal(
        &f,
        &home,
        &folder,
        typed("hello\n!echo again-out\n/exit\n"),
        &["--no-sandbox"],
    );
    let id = session_id(&r.err);
    assert!(transcripts_text(&home).contains(r#""id":"s1""#));

    f.push(Ok(models()));
    f.push(Ok(text_answer("Seen.")));
    let r = terminal(
        &f,
        &home,
        &folder,
        typed("!echo more\nnext question\n/exit\n"),
        &["--no-sandbox", "--resume", &id[..8]],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.screen.contains("more"), "{}", r.screen);
    let sent = last_body(&f);
    assert!(sent.contains("again-out"), "{sent}");
    assert!(sent.contains("!echo more"));
    assert!(sent.contains("next question"));
    let transcript = transcripts_text(&home);
    assert!(transcript.contains(r#""id":"s1""#));
    assert!(transcript.contains(r#""id":"s2""#));
}

#[test]
fn end_of_input_leaves_and_the_session_id_is_printed_for_resume() {
    let f = fake();
    let (home, folder) = (temp("repl-eof-home"), temp("repl-eof-folder"));
    f.push(Ok(models()));
    f.push(Ok(text_answer("Hello.")));
    let r = terminal(&f, &home, &folder, typed("hi\n"), &[]);
    assert_eq!(r.code, 0);
    assert!(r.screen.contains("Hello."));
    assert!(r.err.contains("notchling agent --resume "));
}

#[test]
fn two_ctrl_c_at_the_prompt_leave() {
    let f = fake();
    let (home, folder) = (temp("repl-int-home"), temp("repl-int-folder"));
    f.push(Ok(models()));
    let flag = cancel();
    let screen = Shared::default();
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: f.clone(),
        cancel: flag.clone(),
        default_home: home.to_path_buf(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: Some((
            Box::new(std::io::BufReader::new(Sit(Duration::from_secs(3)))),
            Box::new(screen.clone()),
        )),
    };
    let presser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        flag.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(400));
        flag.store(true, Ordering::SeqCst);
    });
    let args: Vec<String> = [
        folder.display().to_string().as_str(),
        "--base-url",
        "http://127.0.0.1:1/v1",
        "--model",
        "q",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let started = std::time::Instant::now();
    let code = cli::run(&args, &mut deps, &mut Vec::new(), &mut Vec::new());
    presser.join().unwrap();
    assert_eq!(code, 0);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(screen.text().contains("Press Ctrl-C again"));
}

#[test]
fn resume_and_continue_keep_appending_to_the_same_transcript() {
    let f = fake();
    let (home, folder) = (temp("resume-home"), temp("resume-folder"));
    f.push(Ok(models()));
    f.push(Ok(text_answer("First answer.")));
    let r = terminal(&f, &home, &folder, typed("first question\n/exit\n"), &[]);
    let id = session_id(&r.err);
    assert_eq!(files_named(&home, "jsonl").len(), 1);

    f.push(Ok(models()));
    f.push(Ok(text_answer("Second answer.")));
    let r = terminal(
        &f,
        &home,
        &folder,
        typed("second question\n/exit\n"),
        &["--resume", &id[..8]],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    assert_eq!(session_id(&r.err), id);
    let sent = String::from_utf8(f.requests().last().unwrap().body.clone().unwrap()).unwrap();
    assert!(sent.contains("first question") && sent.contains("First answer."));
    assert!(sent.contains("second question"));

    f.push(Ok(models()));
    f.push(Ok(text_answer("Third answer.")));
    let r = terminal(
        &f,
        &home,
        &folder,
        typed("third question\n/exit\n"),
        &["--continue"],
    );
    assert_eq!(session_id(&r.err), id);
    assert_eq!(files_named(&home, "jsonl").len(), 1);
    let text = std::fs::read_to_string(&files_named(&home, "jsonl")[0]).unwrap();
    for needle in ["first question", "second question", "third question"] {
        assert!(text.contains(needle), "{needle}");
    }
    assert!(text.contains(r#""id":"u3""#));
}

#[test]
fn resume_works_with_a_prompt_and_unknown_ids_say_so() {
    let f = fake();
    let (home, folder) = (temp("resume-p-home"), temp("resume-p-folder"));
    f.push(Ok(text_answer("One.")));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let deps = |terminal| Deps {
        env: Box::new(MapEnv::default()),
        http: f.clone(),
        cancel: cancel(),
        default_home: home.clone(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal,
    };
    let base = |extra: &[&str]| -> Vec<String> {
        let mut a = vec![
            folder.display().to_string(),
            "--base-url".into(),
            "http://127.0.0.1:1/v1".into(),
            "--model".into(),
            "q".into(),
            "--json".into(),
            "--tools".into(),
            "full".into(),
        ];
        a.extend(extra.iter().map(|s| s.to_string()));
        a
    };
    assert_eq!(
        cli::run(&base(&["-p", "hello"]), &mut deps(None), &mut out, &mut err),
        0
    );
    let v: Value = serde_json::from_slice(&out).unwrap();
    let id = v["session"].as_str().unwrap().to_string();
    f.push(Ok(text_answer("Two.")));
    out.clear();
    assert_eq!(
        cli::run(
            &base(&["-p", "again", "--resume", &id]),
            &mut deps(None),
            &mut out,
            &mut err
        ),
        0
    );
    let sent = String::from_utf8(f.requests().last().unwrap().body.clone().unwrap()).unwrap();
    assert!(sent.contains("hello") && sent.contains("One.") && sent.contains("again"));
    err.clear();
    let code = cli::run(
        &base(&["-p", "x", "--resume", "nope"]),
        &mut deps(None),
        &mut out,
        &mut err,
    );
    assert_eq!(code, 2);
    assert!(String::from_utf8_lossy(&err).contains("No session nope"));
    let both = cli::parse(&["--resume".into(), "a".into(), "--continue".into()]);
    assert!(both.is_err());
}

#[test]
fn sessions_lists_this_folder_newest_first_and_skips_the_session_folders() {
    let f = fake();
    let (home, folder, other) = (temp("list-home"), temp("list-folder"), temp("list-other"));
    for (dir, prompt) in [
        (&folder, "older one"),
        (&other, "elsewhere"),
        (&folder, "newer one"),
    ] {
        f.push(Ok(models()));
        f.push(Ok(text_answer("ok")));
        terminal(&f, &home, dir, typed(&format!("{prompt}\n/exit\n")), &[]);
        std::thread::sleep(Duration::from_millis(5));
    }
    let transcript = files_named(&home, "jsonl")[0].clone();
    let session_dir = transcript.with_extension("");
    std::fs::create_dir_all(&session_dir).unwrap();
    std::fs::write(session_dir.join("stray.jsonl"), "{}").unwrap();

    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: f.clone(),
        cancel: cancel(),
        default_home: home.clone(),
        retry: None,
        interactive: false,
        vault: None,
        terminal: None,
    };
    let args = vec![
        "sessions".to_string(),
        folder.display().to_string(),
        "--json".to_string(),
    ];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(cli::run(&args, &mut deps, &mut out, &mut err), 0);
    let list: Vec<Value> = serde_json::from_slice(&out).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["firstPrompt"], "newer one");
    assert_eq!(list[1]["firstPrompt"], "older one");
    assert_eq!(list[0]["model"], "q");
    let args = vec!["sessions".to_string(), folder.display().to_string()];
    out.clear();
    assert_eq!(cli::run(&args, &mut deps, &mut out, &mut err), 0);
    let text = String::from_utf8(out).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(text.contains("newer one"));
}

fn git_tree() -> (Temp, PathBuf, Temp) {
    let root = temp("instr-root");
    std::fs::create_dir(root.join(".git")).unwrap();
    let sub = root.join("sub");
    let deep = sub.join("deep");
    std::fs::create_dir_all(&deep).unwrap();
    let home = temp("instr-home");
    (root, deep, home)
}

#[test]
fn instructions_come_root_down_with_claude_md_as_the_fallback_then_the_home_file() {
    let (root, deep, home) = git_tree();
    std::fs::write(root.join("AGENTS.md"), "ROOT RULES").unwrap();
    std::fs::write(root.join("CLAUDE.md"), "ROOT CLAUDE IGNORED").unwrap();
    std::fs::write(root.join("sub/CLAUDE.md"), "SUB FALLBACK").unwrap();
    std::fs::write(deep.join("AGENTS.md"), "DEEP RULES").unwrap();
    std::fs::write(deep.join("CLAUDE.md"), "DEEP CLAUDE IGNORED").unwrap();
    std::fs::write(home.join("AGENTS.md"), "HOME RULES").unwrap();
    let found = instructions::load(&deep, &home);
    let at = |s: &str| found.text.find(s).unwrap_or_else(|| panic!("{s}"));
    assert!(at("ROOT RULES") < at("SUB FALLBACK"));
    assert!(at("SUB FALLBACK") < at("DEEP RULES"));
    assert!(at("DEEP RULES") < at("HOME RULES"));
    assert!(!found.text.contains("IGNORED"));
    assert_eq!(found.files.len(), 4);
    assert!(!found.truncated);
    assert_eq!(found, instructions::load(&deep, &home));
}

#[test]
fn a_folder_outside_git_reads_only_its_own_file() {
    let dir = temp("instr-nogit");
    std::fs::write(dir.join("AGENTS.md"), "LOCAL").unwrap();
    let found = instructions::load(&dir, &temp("instr-nohome"));
    assert_eq!(found.files.len(), 1);
    assert!(found.text.contains("LOCAL"));
}

#[test]
fn instructions_are_cut_at_the_cap_with_a_note() {
    let (root, deep, home) = git_tree();
    std::fs::write(root.join("AGENTS.md"), "a".repeat(instructions::CAP + 5000)).unwrap();
    std::fs::write(deep.join("AGENTS.md"), "LATER").unwrap();
    let found = instructions::load(&deep, &home);
    assert!(found.truncated);
    assert!(found.text.len() <= instructions::CAP + 64);
    assert!(found.text.contains("cut at 32 KB"));
    assert!(!found.text.contains("LATER"));
}

#[test]
fn the_system_prompt_carries_the_instructions_and_the_meta_names_the_files() {
    let (root, deep, home) = git_tree();
    std::fs::write(root.join("AGENTS.md"), "ALWAYS SAY MOO").unwrap();
    let run = |extra: &[&str]| {
        let f = fake();
        f.push(Ok(text_answer("Moo.")));
        let mut deps = Deps {
            env: Box::new(MapEnv::default()),
            http: f.clone(),
            cancel: cancel(),
            default_home: home.clone(),
            retry: Some(vec![Duration::ZERO]),
            interactive: false,
            vault: None,
            terminal: None,
        };
        let mut args = vec![
            deep.display().to_string(),
            "-p".into(),
            "hi".into(),
            "--base-url".into(),
            "http://127.0.0.1:1/v1".into(),
            "--model".into(),
            "q".into(),
            "--tools".into(),
            "full".into(),
            "--trust".into(),
        ];
        args.extend(extra.iter().map(|s| s.to_string()));
        let code = cli::run(&args, &mut deps, &mut Vec::new(), &mut Vec::new());
        assert_eq!(code, 0);
        String::from_utf8(f.requests()[0].body.clone().unwrap()).unwrap()
    };
    let with = run(&[]);
    let v: Value = serde_json::from_str(&with).unwrap();
    let system = v["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("You are Notchling Agent"));
    assert!(system.contains("ALWAYS SAY MOO"));
    assert!(!v["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("MOO"));
    let transcripts = files_named(&home, "jsonl");
    let meta = std::fs::read_to_string(&transcripts[0]).unwrap();
    let first: Value = serde_json::from_str(meta.lines().next().unwrap()).unwrap();
    assert!(first["instructions"][0]
        .as_str()
        .unwrap()
        .ends_with("AGENTS.md"));
    let without = run(&["--no-instructions"]);
    assert!(!without.contains("MOO"));
}

#[test]
fn a_linked_instruction_file_is_never_read() {
    let (root, deep, home) = git_tree();
    let outside = temp("instr-outside");
    std::fs::write(outside.join("secret.txt"), "SECRET FROM OUTSIDE").unwrap();
    std::os::unix::fs::symlink(outside.join("secret.txt"), deep.join("AGENTS.md")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("sub/CLAUDE.md")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("linked")).unwrap();
    std::fs::write(outside.join("AGENTS.md"), "OUTSIDE FOLDER FILE").unwrap();
    std::fs::write(root.join("AGENTS.md"), "ROOT RULES").unwrap();
    let found = instructions::load(&deep, &home);
    assert!(!found.text.contains("SECRET"), "{}", found.text);
    assert!(found.text.contains("ROOT RULES"));
    let through_folder = instructions::load(&root.join("linked"), &home);
    assert!(!through_folder.text.contains("OUTSIDE FOLDER FILE"));
}

struct Feed {
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for Feed {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = {
            let data = std::io::BufRead::fill_buf(self)?;
            let n = data.len().min(out.len());
            out[..n].copy_from_slice(&data[..n]);
            n
        };
        std::io::BufRead::consume(self, n);
        Ok(n)
    }
}

impl std::io::BufRead for Feed {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.pos >= self.buf.len() {
            self.buf = self.rx.recv().unwrap_or_default();
            self.pos = 0;
        }
        Ok(&self.buf[self.pos..])
    }

    fn consume(&mut self, n: usize) {
        self.pos += n;
    }
}

#[test]
fn lines_typed_ahead_are_dropped_before_an_approval_prompt_on_a_terminal() {
    use notchling_agent::permission::{Answer, Prompter, TerminalPrompter};
    use notchling_agent::repl::Lines;
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let feed = Feed {
        rx,
        buf: Vec::new(),
        pos: 0,
    };
    let flag = cancel();
    let lines = Lines::spawn(Box::new(feed), flag.clone()).interactive(true);
    let screen = Shared::default();
    let prompter = TerminalPrompter::new(Box::new(lines.share()), Box::new(screen.clone()))
        .with_drain(lines.drainer());
    tx.send(b"maybe\n".to_vec()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let later = tx.clone();
    let sender = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let _ = later.send(b"n\n".to_vec());
    });
    let stopper = {
        let flag = flag.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(8));
            flag.store(true, Ordering::SeqCst);
        })
    };
    assert_eq!(prompter.confirm("Bash", "ls"), Answer::No);
    sender.join().unwrap();
    assert!(!flag.load(Ordering::SeqCst), "the answer never came");
    assert!(
        !screen.text().contains("Answer y, s or n"),
        "{}",
        screen.text()
    );
    drop(stopper);
}
