use super::list::*;
use crate::sessions::testutil::TempDir;
use crate::sessions::{AgentGroup, AgentTarget};
use crate::tools::codex::list::days_from_civil;
use std::ffi::OsStr;
use std::path::Path;

const A: &str = "5a1b0001-0000-4000-8000-000000000001";
const B: &str = "5a1b0002-0000-4000-8000-000000000002";
const A_TEXT: &str = include_str!(
    "../../../tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);
const B_TEXT: &str = include_str!(
    "../../../tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0002-0000-4000-8000-000000000002.jsonl"
);

fn noon(year: i64, month: u32, day: u32) -> i64 {
    days_from_civil(year, month, day) * 86_400_000 + 43_200_000
}

fn dead(_: u32) -> bool {
    false
}

fn alive(pid: u32) -> bool {
    pid == 4_194_399
}

fn world() -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new("agent-list");
    let home = dir.root().join("notchling").join("agent");
    for (id, text) in [(A, A_TEXT), (B, B_TEXT)] {
        dir.write(
            &format!("notchling/agent/sessions/2026/12/05/{id}.jsonl"),
            text,
        );
    }
    (dir, home)
}

#[test]
fn the_home_is_the_agent_folder_of_the_data_folder_unless_the_env_names_one() {
    let data = Path::new("/data/Notchling");
    assert_eq!(home(data, None), Path::new("/data/Notchling/agent"));
    assert_eq!(
        home(data, Some(OsStr::new(""))),
        Path::new("/data/Notchling/agent")
    );
    assert_eq!(
        home(data, Some(OsStr::new("/elsewhere/agent"))),
        Path::new("/elsewhere/agent")
    );
    assert_eq!(
        home(Path::new("/root/notchling"), None),
        Path::new("/root/notchling/agent")
    );
    assert_eq!(ENV, "NOTCHLING_AGENT_HOME");
}

#[test]
fn files_come_newest_day_first_and_only_from_dated_folders() {
    let dir = TempDir::new("agent-files");
    let home = dir.root().join("agent");
    for rel in [
        "agent/sessions/2026/12/05/b.jsonl",
        "agent/sessions/2026/12/04/c.jsonl",
        "agent/sessions/2026/11/01/old.jsonl",
        "agent/sessions/2026/12/05/notes.txt",
        "agent/sessions/2026/12/05/c.jsonl.tmp",
        "agent/sessions/junk/12/05/x.jsonl",
        "agent/sessions/2026/12/05/b/spill.jsonl",
        "agent/archived/2026/12/05/gone.jsonl",
    ] {
        dir.write(rel, "{}\n");
    }
    let now = noon(2026, 12, 5);
    let names = |within: Option<i64>, limit: usize| -> Vec<String> {
        files(&home, within, now, limit)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(names(None, 10), ["b.jsonl", "c.jsonl", "old.jsonl"]);
    assert_eq!(names(Some(14), 10), ["b.jsonl", "c.jsonl"]);
    assert_eq!(names(Some(0), 10), ["b.jsonl"]);
    assert_eq!(names(None, 2), ["b.jsonl", "c.jsonl"]);
    assert!(files(&dir.root().join("missing"), None, now, 10).is_empty());
}

#[test]
fn a_session_is_found_by_its_id() {
    let (_dir, home) = world();
    let found = find(&home, A).expect("found");
    assert!(found.ends_with(format!("2026/12/05/{A}.jsonl")));
    assert_eq!(find(&home, "5a1b0001"), None);
    for bad in ["", "../x", "a/b", "*", "x.jsonl"] {
        assert_eq!(find(&home, bad), None, "{bad:?}");
    }
}

#[test]
fn sessions_under_a_fixture_root_become_rows() {
    let (_dir, home) = world();
    let rows = sessions(&home, Some(14), noon(2026, 12, 5), 30, &dead);
    assert_eq!(rows.len(), 2);
    let a = rows
        .iter()
        .find(|r| r.id == format!("notchling:{A}"))
        .expect("a");
    assert_eq!(a.name, "Fix the parser test");
    assert_eq!(a.cwd, "/work/demo");
    assert_eq!(a.project, "demo");
    assert_eq!(a.group, AgentGroup::Completed);
    assert_eq!(a.label, "Idle");
    assert_eq!(a.host, "Notchling Agent");
    assert!(a
        .transcript_path
        .as_deref()
        .is_some_and(|p| p.ends_with(&format!("{A}.jsonl"))));
    assert_eq!(
        a.target,
        AgentTarget::Resume {
            session_id: A.into(),
            cwd: "/work/demo".into()
        }
    );
    assert_eq!(a.session_id().as_deref(), Some(A));
}

#[test]
fn a_session_is_stopped_needs_you_or_working_by_its_file_and_its_lease() {
    let (dir, home) = world();
    let now = noon(2026, 12, 5);
    let row = |id: &str, is_alive: &dyn Fn(u32) -> bool| {
        let path = find(&home, id).expect("path");
        session(&home, &path, now, is_alive).expect("row")
    };
    let b = row(B, &dead);
    assert_eq!(
        (b.group, b.label.as_str()),
        (AgentGroup::Completed, "Stopped")
    );
    dir.write(&format!("notchling/agent/run/{B}.lock"), "4194399 1000\n");
    let b = row(B, &alive);
    assert_eq!(
        (b.group, b.label.as_str()),
        (AgentGroup::NeedsInput, "Needs input")
    );
    assert_eq!(b.detail.as_deref(), Some("Bash needs your OK"));
    assert_eq!(b.name, "Delete the build folder");
    let b = row(B, &dead);
    assert_eq!(b.label, "Stopped");
    let answered = format!(
        "{B_TEXT}{}",
        r#"{"v":1,"t":"permission","ts":1796420024000,"call":"call_rm","tool":"Bash","state":"allow","by":"terminal"}"#
    );
    dir.write(
        &format!("notchling/agent/sessions/2026/12/05/{B}.jsonl"),
        &format!("{answered}\n"),
    );
    let b = row(B, &alive);
    assert_eq!(
        (b.group, b.label.as_str()),
        (AgentGroup::Working, "Working")
    );
}

#[test]
fn a_session_with_a_parent_is_not_a_row_of_its_own() {
    let dir = TempDir::new("agent-child");
    let child = A_TEXT.replacen(
        "\"agent\":\"2.4.0\"",
        "\"parent\":\"p1\",\"agent\":\"2.4.0\"",
        1,
    );
    let path = dir.write(&format!("agent/sessions/2026/12/05/{A}.jsonl"), &child);
    let home = dir.root().join("agent");
    assert_eq!(session(&home, &path, noon(2026, 12, 5), &dead), None);
    assert!(sessions(&home, None, noon(2026, 12, 5), 30, &dead).is_empty());
}

#[test]
fn a_file_without_a_meta_line_is_no_row() {
    let dir = TempDir::new("agent-nometa");
    let path = dir.write(
        "agent/sessions/2026/12/05/x.jsonl",
        "{\"v\":1,\"t\":\"user\"}\n",
    );
    let home = dir.root().join("agent");
    assert_eq!(session(&home, &path, noon(2026, 12, 5), &dead), None);
}

#[test]
fn an_untitled_session_is_named_by_its_first_prompt_or_its_id() {
    let dir = TempDir::new("agent-untitled");
    let meta = r#"{"v":1,"t":"meta","ts":1,"id":"abcdefgéèà-tail","cwd":"/w/app","endpoint":"e","api":"openai","model":"m","mode":"ask","network":false,"sandbox":"none","toolCalls":"auto","profile":"full","agent":"2.4.0"}"#;
    let home = dir.root().join("agent");
    let path = dir.write("agent/sessions/2026/12/05/x.jsonl", &format!("{meta}\n"));
    let row = session(&home, &path, noon(2026, 12, 5), &dead).expect("row");
    assert_eq!(row.name, "Notchling Agent abcdefgé");
    let user = r#"{"v":1,"t":"user","ts":2,"id":"u1","text":"Hello there","source":"terminal"}"#;
    let path = dir.write(
        "agent/sessions/2026/12/05/y.jsonl",
        &format!("{meta}\n{user}\n").replace("abcdefgéèà-tail", "other"),
    );
    let row = session(&home, &path, noon(2026, 12, 5), &dead).expect("row");
    assert_eq!(row.name, "Hello there");
    assert_eq!(row.id, "notchling:other");
}

#[test]
fn the_env_home_is_listed_instead_of_the_data_folder() {
    let (dir, _) = world();
    let custom = dir.root().join("custom-agent");
    dir.write(
        &format!("custom-agent/sessions/2026/12/05/{A}.jsonl"),
        A_TEXT,
    );
    let chosen = home(&dir.root().join("notchling"), Some(custom.as_os_str()));
    assert_eq!(chosen, custom);
    let rows = sessions(&chosen, None, noon(2026, 12, 5), 30, &dead);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, format!("notchling:{A}"));
}

#[test]
fn a_bots_own_run_is_no_row() {
    let dir = TempDir::new("agent-own-run");
    let home = dir.root().join("agent");
    let own = "/w/notchling-bots-verify/0123456789abcdef0123456789abcdef/empty";
    let meta = A_TEXT.lines().next().unwrap();
    let mut value: serde_json::Value = serde_json::from_str(meta).unwrap();
    let rel = format!("agent/sessions/2026/12/05/{A}.jsonl");
    let mut row = |cwd: &str| {
        value["cwd"] = cwd.into();
        let path = dir.write(&rel, &A_TEXT.replacen(meta, &value.to_string(), 1));
        session(&home, &path, noon(2026, 12, 5), &dead)
    };
    assert!(row("/work/app").is_some());
    assert_eq!(row(own), None);
}
