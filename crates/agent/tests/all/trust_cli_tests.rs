#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::cli::{self, Deps};
use notchling_agent::secrets::MapEnv;
use notchling_agent::trust;
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::Value;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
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

struct Typed {
    head: Cursor<Vec<u8>>,
    rest: Cursor<Vec<u8>>,
}

impl Typed {
    fn new(text: &str) -> Typed {
        let (head, rest) = text.split_once('\n').unwrap_or((text, ""));
        Typed {
            head: Cursor::new(format!("{head}\n").into_bytes()),
            rest: Cursor::new(rest.as_bytes().to_vec()),
        }
    }
}

impl Read for Typed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.head.position() == 0 {
            std::thread::sleep(Duration::from_millis(400));
        }
        let n = self.head.read(buf)?;
        if n > 0 {
            return Ok(n);
        }
        std::thread::sleep(Duration::from_millis(400));
        self.rest.read(buf)
    }
}

struct Rig {
    home: Temp,
    folder: Temp,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
    screen: String,
    system: Option<String>,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let rig = Rig {
            home: temp(&format!("{tag}-home")),
            folder: temp(&format!("{tag}-folder")),
        };
        std::fs::write(rig.folder.join("AGENTS.md"), "PROJECT RULES").unwrap();
        rig
    }

    fn deps(&self, f: &Arc<ScriptedStream>, env: &[(&str, &str)]) -> Deps {
        Deps {
            env: Box::new(MapEnv(
                env.iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            )),
            http: f.clone(),
            cancel: cancel(),
            default_home: self.home.to_path_buf(),
            retry: Some(vec![Duration::ZERO]),
            interactive: false,
            vault: None,
            terminal: None,
        }
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Ran {
        self.run_on(args, env, matches!(args.first(), Some(&"trust")))
    }

    fn run_on(&self, args: &[&str], env: &[(&str, &str)], terminal: bool) -> Ran {
        let f = fake();
        f.push(Ok(text_answer("ok")));
        let mut deps = self.deps(&f, env);
        deps.interactive = terminal;
        let mut all: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        if !matches!(args.first(), Some(&"trust")) {
            all.extend(
                [
                    "-p",
                    "go",
                    "--base-url",
                    "http://127.0.0.1:1/v1",
                    "--model",
                    "q",
                    "--tools",
                    "full",
                    "--output-format",
                    "stream-json",
                ]
                .map(String::from),
            );
        }
        all.push(self.folder.display().to_string());
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = cli::run(&all, &mut deps, &mut out, &mut err);
        Ran {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
            screen: String::new(),
            system: system_of(&f),
        }
    }

    fn repl(&self, typed: &str) -> Ran {
        self.repl_on(typed, true, &[])
    }

    fn repl_on(&self, typed: &str, terminal: bool, env: &[(&str, &str)]) -> Ran {
        let f = fake();
        f.push(Ok(ScriptedAnswer::new(
            200,
            r#"{"data":[{"id":"q","max_model_len":8192}]}"#,
        )));
        f.push(Ok(text_answer("ok")));
        let screen = Shared::default();
        let mut deps = self.deps(&f, env);
        deps.interactive = terminal;
        deps.terminal = Some((
            Box::new(std::io::BufReader::new(Typed::new(typed))),
            Box::new(screen.clone()),
        ));
        let args: Vec<String> = [
            &self.folder.display().to_string(),
            "--base-url",
            "http://127.0.0.1:1/v1",
            "--model",
            "q",
            "--tools",
            "full",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = cli::run(&args, &mut deps, &mut out, &mut err);
        let shown = screen.0.lock().unwrap().clone();
        Ran {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
            screen: String::from_utf8(shown).unwrap(),
            system: system_of(&f),
        }
    }

    fn trusted(&self) -> bool {
        trust::is_trusted(&self.home, &self.folder)
    }
}

fn system_of(f: &ScriptedStream) -> Option<String> {
    let body = f.requests().into_iter().find_map(|r| {
        let v: Value = serde_json::from_slice(&r.body?).ok()?;
        v["messages"].is_array().then_some(v)
    })?;
    body["messages"][0]["content"].as_str().map(str::to_string)
}

fn has_project(ran: &Ran) -> bool {
    ran.system
        .as_deref()
        .is_some_and(|s| s.contains("PROJECT RULES"))
}

fn skill(base: &Path, name: &str) -> PathBuf {
    let dir = base.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: d\n---\nSteps.\n"),
    )
    .unwrap();
    dir
}

#[test]
fn a_prompt_run_in_an_untrusted_folder_loads_no_project_files_and_says_so() {
    let rig = Rig::new("p-untrusted");
    let ran = rig.run(&[], &[]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(!has_project(&ran));
    assert!(
        ran.out.contains("\"kind\":\"untrusted_folder\""),
        "{}",
        ran.out
    );
    assert!(ran.out.contains("pass --trust"));
    assert!(!rig.trusted());
}

#[test]
fn trust_on_the_command_line_loads_the_files_for_that_run_only() {
    let rig = Rig::new("p-flag");
    let ran = rig.run(&["--trust"], &[]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(has_project(&ran));
    assert!(!ran.out.contains("untrusted_folder"));
    assert!(!rig.trusted());
    assert!(!has_project(&rig.run(&[], &[])));
}

#[test]
fn a_folder_with_nothing_to_load_gets_no_note() {
    let rig = Rig::new("p-bare");
    std::fs::remove_file(rig.folder.join("AGENTS.md")).unwrap();
    let ran = rig.run(&[], &[]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(!ran.out.contains("untrusted_folder"));
}

#[test]
fn the_trust_command_saves_the_folder_and_the_next_run_loads_its_files() {
    let rig = Rig::new("p-command");
    let said = rig.run(&["trust", "--json"], &[]);
    assert_eq!(said.code, 0, "{}", said.err);
    let v: Value = serde_json::from_str(said.out.trim()).unwrap();
    assert_eq!(v["trusted"], true);
    assert_eq!(v["already"], false);
    assert!(rig.trusted());
    let again = rig.run(&["trust"], &[]);
    assert!(again.out.contains("already trusted"), "{}", again.out);
    assert!(has_project(&rig.run(&[], &[])));
}

#[test]
fn a_session_cannot_trust_a_folder() {
    let rig = Rig::new("p-agent");
    let ran = rig.run(&["trust"], &[("NOTCHLING_AGENT_SESSION", "abc")]);
    assert_eq!(ran.code, cli::DENIED);
    assert!(ran.err.contains("A session can't trust a folder"));
    assert!(!rig.trusted());
    let flagged = rig.run(&["--trust"], &[("NOTCHLING_AGENT_SESSION", "abc")]);
    assert_eq!(flagged.code, cli::DENIED);
    assert!(!has_project(&flagged));
    let missing = rig.run(&["trust", "/no/such/folder"], &[]);
    assert_eq!(missing.code, cli::BAD_REQUEST);
}

#[test]
fn the_trust_command_refuses_without_a_terminal_and_saves_nothing() {
    let rig = Rig::new("p-notty");
    let ran = rig.run_on(&["trust"], &[], false);
    assert_eq!(ran.code, cli::NOT_TERMINAL);
    assert_eq!(ran.code, 4);
    assert!(ran.err.contains("needs a terminal"), "{}", ran.err);
    assert!(ran.out.is_empty());
    assert!(!rig.trusted());
    let json = rig.run_on(&["trust", "--json"], &[], false);
    assert_eq!(json.code, 4);
    assert!(!rig.trusted());
}

#[test]
fn project_skills_follow_the_trust_list_in_the_skills_command() {
    let rig = Rig::new("p-skills");
    skill(&rig.folder.join(".claude/skills"), "proj-skill");
    skill(&rig.home.join("skills"), "own-skill");
    let names = |extra: &[&str]| -> Vec<String> {
        let f = fake();
        let mut deps = rig.deps(&f, &[]);
        let mut args: Vec<String> = ["skills", "--json"].map(String::from).into();
        args.extend(extra.iter().map(|s| s.to_string()));
        args.push(rig.folder.display().to_string());
        let mut out = Vec::new();
        assert_eq!(cli::run(&args, &mut deps, &mut out, &mut Vec::new()), 0);
        let rows: Value = serde_json::from_slice(&out).unwrap();
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names(&[]), ["own-skill"]);
    assert_eq!(names(&["--trust"]), ["own-skill", "proj-skill"]);
}

#[test]
fn the_terminal_asks_once_and_always_saves_the_folder() {
    let rig = Rig::new("r-always");
    let ran = rig.repl("a\nhi\n");
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(ran.screen.contains("Folder trust"), "{}", ran.screen);
    assert!(has_project(&ran));
    assert!(rig.trusted());
    let second = rig.repl("hi\n");
    assert!(!second.screen.contains("Folder trust"));
    assert!(has_project(&second));
}

#[test]
fn a_yes_trusts_the_session_only_and_a_no_loads_nothing() {
    let rig = Rig::new("r-yes-no");
    let yes = rig.repl("y\nhi\n");
    assert!(has_project(&yes));
    assert!(!rig.trusted());
    let no = rig.repl("n\nhi\n");
    assert_eq!(no.code, 0, "{}", no.err);
    assert!(!has_project(&no));
    assert!(no.err.contains("isn't trusted"), "{}", no.err);
    assert!(!rig.trusted());
}

#[test]
fn the_terminal_does_not_ask_in_a_folder_with_nothing_to_load() {
    let rig = Rig::new("r-bare");
    std::fs::remove_file(rig.folder.join("AGENTS.md")).unwrap();
    let ran = rig.repl("hi\n");
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(!ran.screen.contains("Folder trust"));
    assert!(ran.out.is_empty() || !ran.out.contains("trust"));
}

#[test]
fn typed_answers_through_a_pipe_never_trust_a_folder() {
    let rig = Rig::new("r-piped");
    for typed in ["a\nhi\n", "y\nhi\n"] {
        let ran = rig.repl_on(typed, false, &[]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        assert!(!ran.screen.contains("Folder trust"), "{}", ran.screen);
        assert!(!has_project(&ran));
        assert!(ran.err.contains("isn't trusted"), "{}", ran.err);
        assert!(!rig.trusted());
    }
}

#[test]
fn a_session_is_never_asked_to_trust_a_folder() {
    let rig = Rig::new("r-session");
    let ran = rig.repl_on("a\nhi\n", true, &[("NOTCHLING_AGENT_SESSION", "abc")]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(!ran.screen.contains("Folder trust"), "{}", ran.screen);
    assert!(!has_project(&ran));
    assert!(!rig.trusted());
}

#[test]
fn saved_folder_rules_alone_make_the_terminal_ask_and_a_prompt_run_say_so() {
    let rig = Rig::new("r-saved");
    std::fs::remove_file(rig.folder.join("AGENTS.md")).unwrap();
    let saved = rig.home.join("folders").join(format!(
        "{}.json",
        notchling_engine::bridge::net::crypto::sha256_hex(
            rig.folder
                .canonicalize()
                .unwrap()
                .as_os_str()
                .as_encoded_bytes()
        )
    ));
    std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
    std::fs::write(&saved, r#"{"permissions":{"allow":["Read"]}}"#).unwrap();
    let said = rig.run(&[], &[]);
    assert!(
        said.out.contains("\"kind\":\"untrusted_folder\""),
        "{}",
        said.out
    );
    let asked = rig.repl("n\nhi\n");
    assert!(asked.screen.contains("Folder trust"), "{}", asked.screen);
}

#[test]
fn a_session_cannot_pass_trust_to_a_prompt_run_before_anything_starts() {
    let rig = Rig::new("p-early");
    let ran = rig.run(&["--trust"], &[("NOTCHLING_AGENT_SESSION", "abc")]);
    assert_eq!(ran.code, cli::DENIED);
    assert!(ran.err.contains("A session can't trust a folder"));
    assert!(ran.out.is_empty(), "{}", ran.out);
}
