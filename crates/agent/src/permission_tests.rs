#![cfg(unix)]
use crate::permission::{Answer, Mode, Permissions, Prompter, Request, TerminalPrompter, Verdict};
use crate::tools::ask::Ask;
use crate::tools::todo::TodoWrite;
use crate::tools::{Class, Tool, ToolContext};
use serde_json::json;
use std::io::Cursor;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

struct Scripted {
    answers: Mutex<Vec<Answer>>,
    asked: Mutex<Vec<String>>,
    reply: Option<String>,
}

impl Scripted {
    fn new(answers: Vec<Answer>) -> Arc<Scripted> {
        Arc::new(Scripted {
            answers: Mutex::new(answers),
            asked: Mutex::new(Vec::new()),
            reply: None,
        })
    }
}

impl Prompter for Scripted {
    fn confirm(&self, tool: &str, detail: &str) -> Answer {
        self.asked.lock().unwrap().push(format!("{tool}:{detail}"));
        let mut a = self.answers.lock().unwrap();
        if a.is_empty() {
            Answer::No
        } else {
            a.remove(0)
        }
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        self.reply.clone()
    }
}

fn request(class: Class, tool: &'static str) -> Request<'static> {
    Request {
        class,
        tool,
        detail: "d",
        grant: tool.to_string(),
    }
}

fn decide(p: &mut Permissions, class: Class, tool: &'static str) -> (Verdict, Vec<String>) {
    let mut notes = Vec::new();
    let v = p.decide(&request(class, tool), &mut |s, b, _| {
        notes.push(format!("{s}/{b}"))
    });
    (v, notes)
}

fn refused(v: &Verdict) -> bool {
    matches!(v, Verdict::Refused(_))
}

#[test]
fn modes_parse_and_round_trip() {
    assert_eq!(Mode::parse("ask"), Ok(Mode::Ask));
    assert_eq!(Mode::parse(" Plan "), Ok(Mode::Plan));
    assert_eq!(Mode::parse("edits"), Ok(Mode::Edits));
    assert_eq!(Mode::parse("full"), Ok(Mode::Full));
    for mode in [Mode::Plan, Mode::Ask, Mode::Edits, Mode::Full] {
        assert_eq!(Mode::parse(mode.name()), Ok(mode));
    }
    assert!(Mode::parse("wild").is_err());
}

#[test]
fn ask_mode_headless_allows_reads_and_soft_denies_the_rest() {
    let mut p = Permissions::headless(Mode::Ask);
    for (class, name) in [(Class::Read, "Read"), (Class::Free, "TodoWrite")] {
        let (v, notes) = decide(&mut p, class, name);
        assert_eq!(v, Verdict::Run);
        assert!(notes.is_empty());
    }
    for (class, name) in [
        (Class::Edit, "Write"),
        (Class::Edit, "Edit"),
        (Class::Shell, "Bash"),
        (Class::Question, "Ask"),
    ] {
        let (v, notes) = decide(&mut p, class, name);
        assert!(refused(&v), "{name}");
        assert_eq!(notes, ["deny/mode"]);
    }
    let Verdict::Refused(reason) = decide(&mut p, Class::Shell, "Bash").0 else {
        panic!()
    };
    assert!(reason.contains("no one to ask") && reason.contains("go on"));
}

#[test]
fn plan_mode_allows_reads_and_questions_and_refuses_edits_and_shell() {
    let prompter = Scripted::new(vec![Answer::Yes; 5]);
    let mut p = Permissions::new(Mode::Plan, Some(prompter.clone()));
    assert_eq!(decide(&mut p, Class::Read, "Read").0, Verdict::Run);
    assert_eq!(decide(&mut p, Class::Free, "TodoWrite").0, Verdict::Run);
    assert_eq!(decide(&mut p, Class::Question, "Ask").0, Verdict::Run);
    for (class, name) in [
        (Class::Edit, "Write"),
        (Class::Edit, "Edit"),
        (Class::Shell, "Bash"),
    ] {
        let (v, notes) = decide(&mut p, class, name);
        let Verdict::Refused(reason) = v else {
            panic!("{name}")
        };
        assert!(reason.starts_with("Plan mode: "));
        assert!(reason.contains(name));
        assert_eq!(notes, ["deny/mode"]);
    }
    assert!(prompter.asked.lock().unwrap().is_empty());
}

#[test]
fn ask_mode_with_a_terminal_asks_once_session_grants_and_no_denies() {
    let prompter = Scripted::new(vec![Answer::Yes, Answer::Session, Answer::No]);
    let mut p = Permissions::new(Mode::Ask, Some(prompter.clone()));
    let (v, notes) = decide(&mut p, Class::Edit, "Write");
    assert_eq!(v, Verdict::Run);
    assert_eq!(notes, ["waiting/terminal", "allow/terminal"]);
    let (v, notes) = decide(&mut p, Class::Edit, "Write");
    assert_eq!(v, Verdict::Run);
    assert_eq!(notes, ["waiting/terminal", "session/terminal"]);
    let (v, notes) = decide(&mut p, Class::Edit, "Write");
    assert_eq!(v, Verdict::Run);
    assert_eq!(notes, ["allow/rule"]);
    let (v, notes) = decide(&mut p, Class::Shell, "Bash");
    let Verdict::Refused(reason) = v else {
        panic!()
    };
    assert_eq!(reason, "The user denied this.");
    assert_eq!(notes, ["waiting/terminal", "deny/terminal"]);
    assert_eq!(prompter.asked.lock().unwrap().len(), 3);
}

#[test]
fn a_session_grant_for_bash_covers_only_that_command() {
    let prompter = Scripted::new(vec![Answer::Session, Answer::No]);
    let mut p = Permissions::new(Mode::Ask, Some(prompter));
    let ls = Request {
        class: Class::Shell,
        tool: "Bash",
        detail: "ls",
        grant: "Bash:ls".into(),
    };
    let rm = Request {
        grant: "Bash:rm -rf x".into(),
        detail: "rm -rf x",
        ..request(Class::Shell, "Bash")
    };
    assert_eq!(p.decide(&ls, &mut |_, _, _| {}), Verdict::Run);
    assert_eq!(p.decide(&ls, &mut |_, _, _| {}), Verdict::Run);
    assert!(refused(&p.decide(&rm, &mut |_, _, _| {})));
}

fn terminal(input: &str) -> TerminalPrompter {
    TerminalPrompter::new(
        Box::new(Cursor::new(input.as_bytes().to_vec())),
        Box::new(Vec::new()),
    )
}

#[test]
fn the_terminal_reader_understands_y_s_n_and_eof() {
    let t = terminal("y\nYES\ns\nalways\nn\n\nmaybe\nx\nz\n");
    assert_eq!(t.confirm("Bash", "ls"), Answer::Yes);
    assert_eq!(t.confirm("Bash", "ls"), Answer::Yes);
    assert_eq!(t.confirm("Bash", "ls"), Answer::Session);
    assert_eq!(t.confirm_with_always("Bash", "ls", true), Answer::Always);
    assert_eq!(t.confirm("Bash", "ls"), Answer::No);
    assert_eq!(t.confirm("Bash", "ls"), Answer::No);
    assert_eq!(t.confirm("Bash", "ls"), Answer::No);
    assert_eq!(terminal("").confirm("Bash", "ls"), Answer::No);
    assert_eq!(terminal("a\nn\n").confirm("Bash", "ls"), Answer::No);
}

#[test]
fn the_terminal_prompt_names_the_tool_and_the_choices() {
    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Shared {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let t = TerminalPrompter::new(
        Box::new(Cursor::new(b"2\n".to_vec())),
        Box::new(Shared(seen.clone())),
    );
    assert_eq!(
        t.ask("Which?", &["red".into(), "blue".into()]),
        Some("blue".to_string())
    );
    let shown = String::from_utf8(seen.lock().unwrap().clone()).unwrap();
    assert!(shown.contains("Which?") && shown.contains("1. red") && shown.contains("2. blue"));
    let t = terminal("n\n");
    t.confirm("Bash", "cargo test");
    assert_eq!(
        terminal("free text\n").ask("Q?", &[]),
        Some("free text".to_string())
    );
    assert_eq!(terminal("").ask("Q?", &[]), None);
}

fn ctx(prompter: Option<Arc<dyn Prompter>>) -> ToolContext {
    let mut c = ToolContext::new(std::env::temp_dir(), Arc::new(AtomicBool::new(false)));
    c.prompter = prompter;
    c
}

#[test]
fn the_ask_tool_returns_the_answer_or_says_nobody_is_there() {
    let with = Arc::new(Scripted {
        answers: Mutex::new(Vec::new()),
        asked: Mutex::new(Vec::new()),
        reply: Some("blue".into()),
    });
    let input = json!({"question": "Which?", "options": ["red", "blue"]});
    assert_eq!(
        Ask.run(&input, &ctx(Some(with))).content,
        "The user answered: blue"
    );
    assert!(Ask.run(&input, &ctx(None)).is_error);
    let silent = Scripted::new(Vec::new());
    assert!(Ask.run(&input, &ctx(Some(silent))).is_error);
    assert!(Ask.run(&json!({"options": null}), &ctx(None)).is_error);
}

#[test]
fn todo_write_keeps_the_list_and_checks_it() {
    let c = ctx(None);
    let ok = TodoWrite.run(
        &json!({"todos": [
            {"content": "a", "status": "completed"},
            {"content": "b", "status": "in_progress"},
            {"content": "c", "status": "pending"}]}),
        &c,
    );
    assert_eq!(ok.content, "Todos updated: 1 of 3 done.");
    assert_eq!(c.todos.lock().unwrap().len(), 3);
    let two = TodoWrite.run(
        &json!({"todos": [
            {"content": "a", "status": "in_progress"},
            {"content": "b", "status": "in_progress"}]}),
        &c,
    );
    assert!(two.is_error);
    let bad = TodoWrite.run(&json!({"todos": [{"content": "a", "status": "later"}]}), &c);
    assert!(bad.is_error);
    assert!(TodoWrite.run(&json!({}), &c).is_error);
    assert_eq!(c.todos.lock().unwrap().len(), 3);
}

#[test]
fn the_terminal_prompt_never_prints_control_characters() {
    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Shared {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let t = TerminalPrompter::new(
        Box::new(Cursor::new(b"n\nn\n".to_vec())),
        Box::new(Shared(seen.clone())),
    );
    t.confirm("Bash", "echo ok\r\x1b[2Krm -rf x");
    t.ask("Q\x1b[31m?", &["a\rb".into()]);
    let shown = String::from_utf8(seen.lock().unwrap().clone()).unwrap();
    assert!(!shown.contains('\r') && !shown.contains('\x1b'));
    assert!(shown.contains("rm -rf x"));
}

fn edit_request<'a>(grant: &str, detail: &'a str) -> Request<'a> {
    Request {
        class: Class::Edit,
        tool: "Write",
        detail,
        grant: grant.to_string(),
    }
}

#[test]
fn a_session_grant_covers_one_folder_and_never_dot_paths() {
    use crate::tools::{edit_grant, ONCE};
    assert_eq!(edit_grant("Write", "src/a.rs"), "Write:src");
    assert_eq!(edit_grant("Write", "./src/../src/b.rs"), "Write:src");
    assert_eq!(edit_grant("Write", "a.rs"), "Write:.");
    assert_eq!(edit_grant("Write", "/a/b/../c.txt"), "Write:/a");
    assert_ne!(
        edit_grant("Write", "lib/a.rs"),
        edit_grant("Write", "src/a.rs")
    );
    for path in [
        ".git/hooks/pre-commit",
        "src/.env",
        ".github/x.yml",
        "a/../.git/config",
    ] {
        assert!(edit_grant("Write", path).starts_with(ONCE), "{path}");
    }

    let prompter = Scripted::new(vec![Answer::Session; 5]);
    let mut p = Permissions::new(Mode::Ask, Some(prompter.clone()));
    let ask = |p: &mut Permissions, path: &str| {
        let grant = edit_grant("Write", path);
        p.decide(&edit_request(&grant, path), &mut |_, _, _| {})
    };
    assert_eq!(ask(&mut p, "src/a.rs"), Verdict::Run);
    assert_eq!(ask(&mut p, "src/b.rs"), Verdict::Run);
    assert_eq!(prompter.asked.lock().unwrap().len(), 1);
    assert_eq!(ask(&mut p, "lib/a.rs"), Verdict::Run);
    assert_eq!(prompter.asked.lock().unwrap().len(), 2);
    assert_eq!(ask(&mut p, "src/.env"), Verdict::Run);
    assert_eq!(ask(&mut p, "src/.env"), Verdict::Run);
    assert_eq!(ask(&mut p, ".git/config"), Verdict::Run);
    let asked = prompter.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 5);
    assert!(asked[0].contains("any Write in src"), "{}", asked[0]);
    assert!(asked[3].contains("this once only"), "{}", asked[3]);
}

#[test]
fn typeahead_is_dropped_before_a_prompt_when_a_drain_is_set() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let dropped = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = dropped.clone();
    let t = TerminalPrompter::new(Box::new(Cursor::new(b"n\n".to_vec())), Box::new(Sink(seen)))
        .with_drain(Box::new(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
    assert_eq!(t.confirm("Bash", "ls"), Answer::No);
    assert_eq!(dropped.load(std::sync::atomic::Ordering::SeqCst), 1);
}

fn typed(mode: Mode, access: &crate::sandbox_permissions::Access) -> (Verdict, Vec<String>) {
    let mut p = Permissions::headless(mode);
    let mut notes = Vec::new();
    let verdict = p.decide_typed(
        &request(Class::Shell, "Bash"),
        access,
        &json!({"command": "ls"}),
        &crate::secrets::Masker::none(),
        &mut |state, by, _| notes.push(format!("{state}/{by}")),
    );
    (verdict, notes)
}

#[test]
fn a_typed_command_runs_without_a_prompt_unless_plan_mode_or_a_blocked_path_refuses_it() {
    use crate::sandbox_permissions::Access;
    let (verdict, notes) = typed(Mode::Ask, &Access::Shell { sandboxed: true });
    assert_eq!(verdict, Verdict::Run);
    assert_eq!(notes, ["allow/terminal"]);
    let (verdict, _) = typed(Mode::Ask, &Access::Shell { sandboxed: false });
    assert_eq!(verdict, Verdict::Run);
    let (verdict, _) = typed(Mode::Plan, &Access::Shell { sandboxed: true });
    assert_eq!(verdict, Verdict::Run);
    let (verdict, notes) = typed(Mode::Plan, &Access::Shell { sandboxed: false });
    let Verdict::Refused(reason) = verdict else {
        panic!()
    };
    assert!(reason.starts_with("Plan mode: "));
    assert_eq!(notes, ["deny/mode"]);
    let (verdict, notes) = typed(Mode::Full, &Access::Blocked);
    assert!(refused(&verdict));
    assert_eq!(notes, ["deny/mode"]);
}
