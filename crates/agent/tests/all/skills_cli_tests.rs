#![cfg(unix)]
use crate::common;

use common::{cancel, text_answer, tool_answer};
use notchling_agent::{
    cli::{self, Deps},
    secrets::MapEnv,
    store,
    transcript::{self, Block, Line},
};
use notchling_engine::providers::http_stream::ScriptedStream;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Rig {
    _dir: tempfile::TempDir,
    home: PathBuf,
    folder: PathBuf,
    user: PathBuf,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let rig = Rig {
            home: root.join("agent"),
            folder: root.join("repo"),
            user: root.join("user"),
            _dir: dir,
        };
        for path in [&rig.home, &rig.folder, &rig.user] {
            fs::create_dir_all(path).unwrap();
        }
        rig
    }

    fn skill(&self, base: &Path, name: &str, description: &str, extra: &str) -> PathBuf {
        let dir = base.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {description}\n{extra}---\nSteps of {name}.\nSee notes.txt.\n"),
        )
        .unwrap();
        fs::write(dir.join("notes.txt"), format!("notes of {name}")).unwrap();
        dir
    }

    fn run(&self, script: Arc<ScriptedStream>, args: &[&str]) -> (i32, String, String) {
        let mut deps = Deps {
            env: Box::new(MapEnv(
                [("HOME".to_string(), self.user.display().to_string())].into(),
            )),
            http: script,
            cancel: cancel(),
            default_home: self.home.clone(),
            retry: None,
            terminal: None,
            interactive: false,
            vault: None,
        };
        let mut all: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        all.push(self.folder.display().to_string());
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = cli::run(&all, &mut deps, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    fn prompt(&self, script: Arc<ScriptedStream>, extra: &[&str]) -> (i32, String, String) {
        let mut args = vec![
            "-p",
            "go",
            "--model",
            "test",
            "--base-url",
            "http://127.0.0.1:1/v1",
            "--allow-http",
            "--mode",
            "edits",
            "--json",
            "--timeout",
            "3",
        ];
        args.extend_from_slice(extra);
        self.run(script, &args)
    }
}

fn skills_command(rig: &Rig, extra: &[&str]) -> (i32, String, String) {
    let mut args = vec!["skills", "--trust"];
    args.extend_from_slice(extra);
    rig.run(Arc::new(ScriptedStream::default()), &args)
}

fn system_of(script: &ScriptedStream) -> String {
    let body: Value = serde_json::from_slice(&script.requests().remove(0).body.unwrap()).unwrap();
    body["messages"][0]["content"].as_str().unwrap().to_string()
}

fn tool_names(script: &ScriptedStream) -> Vec<String> {
    let body: Value = serde_json::from_slice(&script.requests().remove(0).body.unwrap()).unwrap();
    body["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .map(|t| t["function"]["name"].as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn results(rig: &Rig) -> Vec<(String, bool, String)> {
    let info = store::list(&rig.home, None).pop().unwrap();
    transcript::read(&info.path)
        .unwrap()
        .into_iter()
        .filter_map(|record| match record.line {
            Line::ToolResult {
                call,
                error,
                content,
                ..
            } => Some((
                call,
                error,
                content
                    .iter()
                    .filter_map(|b| match b {
                        Block::Text { text } => Some(text.clone()),
                        _ => None,
                    })
                    .collect::<String>(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn the_skills_command_lists_sources_and_what_is_left_out() {
    let rig = Rig::new();
    rig.skill(&rig.home.join("skills"), "own", "Own skill", "");
    rig.skill(
        &rig.folder.join(".claude/skills"),
        "from-folder",
        "Folder skill",
        "",
    );
    rig.skill(
        &rig.user.join(".claude/skills"),
        "shared",
        "Shared skill",
        "",
    );
    rig.skill(&rig.user.join(".claude/skills"), "own", "Shared twin", "");
    rig.skill(
        &rig.home.join("skills"),
        "needs-mcp",
        "Needs a tool",
        "allowed-tools: mcp__x__y\n",
    );
    let (code, out, err) = skills_command(&rig, &["--json"]);
    assert_eq!(code, cli::OK, "{err}");
    let rows: Value = serde_json::from_str(&out).unwrap();
    let row = |name: &str, source: &str| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name && r["source"] == source)
            .cloned()
            .unwrap_or_else(|| panic!("{name} {source}: {rows}"))
    };
    assert_eq!(row("own", "home")["loaded"], true);
    assert_eq!(row("from-folder", "claude")["loaded"], true);
    assert_eq!(row("shared", "shared")["loaded"], true);
    assert_eq!(row("own", "shared")["loaded"], false);
    assert!(row("needs-mcp", "home")["reason"]
        .as_str()
        .unwrap()
        .contains("mcp__x__y"));

    let (code, out, _) = skills_command(&rig, &["--no-shared-skills", "--json"]);
    assert_eq!(code, cli::OK);
    let rows: Value = serde_json::from_str(&out).unwrap();
    assert!(!rows
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["source"] == "shared"));

    fs::write(
        rig.home.join("settings.json"),
        r#"{"shareClaudeSkills":false}"#,
    )
    .unwrap();
    let (_, out, _) = skills_command(&rig, &["--json"]);
    assert!(!out.contains("\"shared\""), "{out}");

    let (code, out, _) = skills_command(&rig, &[]);
    assert_eq!(code, cli::OK);
    assert!(out.contains("own") && out.contains("from-folder"), "{out}");
}

#[test]
fn an_empty_skills_listing_says_so() {
    let rig = Rig::new();
    let (code, out, _) = skills_command(&rig, &[]);
    assert_eq!(code, cli::OK);
    assert!(out.starts_with("No skills"), "{out}");
    let (_, out, _) = skills_command(&rig, &["--json"]);
    assert_eq!(out.trim(), "[]");
}

#[test]
fn the_prompt_lists_skills_and_the_skill_tool_loads_one_and_its_files_read_without_asking() {
    let rig = Rig::new();
    let dir = rig.skill(&rig.home.join("skills"), "demo", "Demo skill for tests", "");
    let notes = dir.join("notes.txt");
    let fake = Arc::new(ScriptedStream::default());
    for (id, tool, input) in [
        (
            "load",
            "Skill",
            json!({"name": "demo", "args": "with care"}),
        ),
        ("read", "Read", json!({"file_path": notes})),
        (
            "write",
            "Write",
            json!({"file_path": dir.join("new.txt"), "content": "x"}),
        ),
    ] {
        fake.push(Ok(tool_answer(id, tool, &input.to_string())));
    }
    fake.push(Ok(text_answer("Done")));
    let (code, out, err) = rig.prompt(fake.clone(), &["--tools", "full"]);
    assert!(code == cli::OK || code == cli::DENIED, "{code} {out} {err}");
    let system = system_of(&fake);
    assert!(system.contains("- demo: Demo skill for tests"), "{system}");
    assert!(tool_names(&fake).contains(&"Skill".to_string()));
    let found = results(&rig);
    let get = |call: &str| found.iter().find(|r| r.0 == call).unwrap().clone();
    let (_, error, text) = get("load");
    assert!(!error, "{text}");
    assert!(text.starts_with("Skill demo\nFolder: "), "{text}");
    assert!(text.contains(&dir.display().to_string()));
    assert!(text.contains("Steps of demo."));
    assert!(!text.contains("description:"));
    assert!(text.ends_with("Arguments: with care"));
    let (_, error, text) = get("read");
    assert!(!error, "{text}");
    assert!(text.contains("notes of demo"));
    let (_, error, _) = get("write");
    assert!(error);
    assert!(!dir.join("new.txt").exists());
}

#[test]
fn an_unknown_skill_name_lists_the_known_ones() {
    let rig = Rig::new();
    rig.skill(&rig.home.join("skills"), "demo", "Demo", "");
    let fake = Arc::new(ScriptedStream::default());
    fake.push(Ok(tool_answer(
        "bad",
        "Skill",
        &json!({"name": "nope", "args": null}).to_string(),
    )));
    fake.push(Ok(text_answer("Done")));
    let (code, _, err) = rig.prompt(fake, &["--tools", "full"]);
    assert_eq!(code, cli::OK, "{err}");
    let (_, error, text) = results(&rig).remove(0);
    assert!(error);
    assert!(
        text.contains("no skill named nope") && text.contains("demo"),
        "{text}"
    );
}

#[test]
fn the_small_profile_gets_the_skill_tool_only_when_skills_exist() {
    let rig = Rig::new();
    let fake = Arc::new(ScriptedStream::default());
    fake.push(Ok(text_answer("Done")));
    let (code, _, err) = rig.prompt(fake.clone(), &["--tools", "small"]);
    assert_eq!(code, cli::OK, "{err}");
    assert!(!tool_names(&fake).contains(&"Skill".to_string()));
    assert!(!system_of(&fake).contains("Skills:"));

    rig.skill(&rig.home.join("skills"), "demo", "Demo", "");
    let fake = Arc::new(ScriptedStream::default());
    fake.push(Ok(text_answer("Done")));
    let (code, _, err) = rig.prompt(fake.clone(), &["--tools", "small"]);
    assert_eq!(code, cli::OK, "{err}");
    assert!(tool_names(&fake).contains(&"Skill".to_string()));
    assert!(system_of(&fake).contains("- demo: Demo"));
}

#[test]
fn tools_off_adds_no_skill_index_and_sharing_can_be_refused() {
    let rig = Rig::new();
    rig.skill(
        &rig.user.join(".claude/skills"),
        "shared",
        "Shared skill",
        "",
    );
    let fake = Arc::new(ScriptedStream::default());
    fake.push(Ok(text_answer("Done")));
    let (code, _, err) = rig.prompt(fake.clone(), &["--tools", "off"]);
    assert_eq!(code, cli::OK, "{err}");
    assert!(!system_of(&fake).contains("Skills:"));

    let fake = Arc::new(ScriptedStream::default());
    fake.push(Ok(text_answer("Done")));
    let (code, _, err) = rig.prompt(fake.clone(), &["--tools", "full"]);
    assert_eq!(code, cli::OK, "{err}");
    assert!(system_of(&fake).contains("- shared: Shared skill"));

    let fake = Arc::new(ScriptedStream::default());
    fake.push(Ok(text_answer("Done")));
    let (code, _, err) = rig.prompt(fake.clone(), &["--tools", "full", "--no-shared-skills"]);
    assert_eq!(code, cli::OK, "{err}");
    assert!(!system_of(&fake).contains("shared"));
}

#[test]
fn secret_like_files_and_links_out_of_a_skill_folder_still_need_approval() {
    let rig = Rig::new();
    let dir = rig.skill(&rig.home.join("skills"), "demo", "Demo", "");
    fs::write(dir.join(".env"), "TOKEN=nope").unwrap();
    let outside = rig.user.join("outside.txt");
    fs::write(&outside, "outside").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("link.txt")).unwrap();
    let fake = Arc::new(ScriptedStream::default());
    for (id, path) in [("env", dir.join(".env")), ("link", dir.join("link.txt"))] {
        fake.push(Ok(tool_answer(
            id,
            "Read",
            &json!({"file_path": path}).to_string(),
        )));
    }
    fake.push(Ok(text_answer("Done")));
    let (code, _, err) = rig.prompt(fake, &["--tools", "full"]);
    assert_eq!(code, cli::OK, "{err}");
    let found = results(&rig);
    for call in ["env", "link"] {
        let (_, error, text) = found.iter().find(|r| r.0 == call).unwrap();
        assert!(*error, "{call}: {text}");
        assert!(
            !text.contains("nope") && !text.contains("outside"),
            "{text}"
        );
    }
}
