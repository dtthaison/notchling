use super::agent::{Agent, AgentGroup};
use super::lanes::Roots;
use super::monitor::{Monitor, Probes};
use super::testutil::TempDir;

const NOW: i64 = 1_793_700_000_000;

fn alive(_: u32) -> bool {
    true
}

fn no_host(_: u32) -> Option<String> {
    None
}

fn poll(roots: &Roots) -> Vec<Agent> {
    let probes = Probes {
        is_alive: &alive,
        host_app: &no_host,
    };
    Monitor::default().poll(roots, &probes, NOW)
}

struct World {
    tmp: TempDir,
    roots: Roots,
}

fn world() -> World {
    let tmp = TempDir::new("monitor-continued");
    let lanes = serde_json::json!([{
        "name": "b",
        "path": tmp.path("lanes/b").to_string_lossy(),
        "accountID": "acc",
        "email": "b@example.com",
    }]);
    tmp.write("data/lanes.json", &lanes.to_string());
    let roots = Roots::new(&tmp.path("home"), &tmp.path("data"));
    World { tmp, roots }
}

fn iso(day: u32) -> String {
    format!("2026-11-{day:02}T08:00:00.000Z")
}

fn job(w: &World, dir: &str, short: &str, session: &str, name: &str, state: &str, extra: &str) {
    let link = w.tmp.path(&format!("{dir}/projects/-w/{session}.jsonl"));
    let mut state = serde_json::json!({
        "state": state,
        "sessionId": session,
        "name": name,
        "cwd": "/w",
        "linkScanPath": link.to_string_lossy(),
        "updatedAt": iso(3),
    });
    let more: serde_json::Value =
        serde_json::from_str(&format!("{{{}}}", extra.trim_start_matches(','))).expect("extra");
    if let (Some(base), Some(more)) = (state.as_object_mut(), more.as_object()) {
        base.extend(more.clone());
    }
    w.tmp.write(
        &format!("{dir}/jobs/{short}/state.json"),
        &state.to_string(),
    );
}

fn transcript(w: &World, dir: &str, session: &str, lines: &[String]) {
    w.tmp.write(
        &format!("{dir}/projects/-w/{session}.jsonl"),
        &(lines.join("\n") + "\n"),
    );
}

fn said(text: &str) -> String {
    format!(r#"{{"type":"user","cwd":"/w","message":{{"role":"user","content":"{text}"}}}}"#)
}

fn continued(from: &str, to: &str) -> String {
    format!(r#"{{"type":"continued-in","sessionId":"{from}","continuedInSessionId":"{to}"}}"#)
}

fn row<'a>(rows: &'a [Agent], id: &str) -> &'a Agent {
    rows.iter().find(|a| a.id == id).expect("row")
}

#[test]
fn a_job_moved_to_a_lane_marks_the_old_main_row_as_continued_in_the_new_one() {
    let w = world();
    job(
        &w,
        "home/.claude",
        "aa11bb22",
        "old-conv",
        "notchling",
        "stopped",
        "",
    );
    job(
        &w,
        "lanes/b",
        "cc33dd44",
        "new-conv",
        "notchling lane",
        "working",
        r#","movedFromSessionId":"old-conv""#,
    );
    let rows = poll(&w.roots);
    let old = row(&rows, "old-conv");
    assert_eq!(old.group, AgentGroup::Completed);
    assert_eq!(old.detail.as_deref(), Some("Continued in notchling lane"));
    assert_eq!(row(&rows, "new-conv").detail, None);
}

#[test]
fn a_continued_in_record_links_rows_in_two_config_dirs_that_share_no_folder() {
    let w = world();
    job(
        &w,
        "home/.claude",
        "aa11bb22",
        "old-conv",
        "notchling",
        "stopped",
        "",
    );
    job(
        &w,
        "lanes/b",
        "cc33dd44",
        "new-conv",
        "lane copy",
        "working",
        "",
    );
    transcript(
        &w,
        "home/.claude",
        "old-conv",
        &[said("fix the notch"), continued("old-conv", "new-conv")],
    );
    transcript(&w, "lanes/b", "new-conv", &[said("fix the notch")]);
    let rows = poll(&w.roots);
    assert_eq!(
        row(&rows, "old-conv").detail.as_deref(),
        Some("Continued in lane copy")
    );
    assert_eq!(row(&rows, "new-conv").detail, None);
}

#[test]
fn a_row_with_no_continuation_keeps_its_own_detail() {
    let w = world();
    job(
        &w,
        "home/.claude",
        "aa11bb22",
        "old-conv",
        "notchling",
        "stopped",
        r#","detail":"limit reached""#,
    );
    transcript(&w, "home/.claude", "old-conv", &[said("fix the notch")]);
    let rows = poll(&w.roots);
    assert_eq!(
        row(&rows, "old-conv").detail.as_deref(),
        Some("limit reached")
    );
}

#[test]
fn two_rows_continued_in_each_other_do_not_point_at_each_other() {
    let w = world();
    job(
        &w,
        "home/.claude",
        "aa11bb22",
        "conv-a",
        "first",
        "stopped",
        "",
    );
    job(&w, "lanes/b", "cc33dd44", "conv-b", "second", "stopped", "");
    transcript(
        &w,
        "home/.claude",
        "conv-a",
        &[said("hi"), continued("conv-a", "conv-b")],
    );
    transcript(
        &w,
        "lanes/b",
        "conv-b",
        &[said("hi"), continued("conv-b", "conv-a")],
    );
    let rows = poll(&w.roots);
    let linked = rows
        .iter()
        .filter(|a| {
            a.detail
                .as_deref()
                .is_some_and(|d| d.starts_with("Continued in"))
        })
        .count();
    assert_eq!(linked, 1);
}

#[test]
fn a_row_never_continues_in_a_row_of_its_own_conversation() {
    let w = world();
    job(
        &w,
        "home/.claude",
        "aa11bb22",
        "conv",
        "first",
        "stopped",
        "",
    );
    job(
        &w,
        "lanes/b",
        "cc33dd44",
        "fresh",
        "second",
        "working",
        r#","resumeSessionId":"conv""#,
    );
    transcript(
        &w,
        "home/.claude",
        "conv",
        &[said("hi"), continued("conv", "fresh")],
    );
    let rows = poll(&w.roots);
    assert_eq!(row(&rows, "conv").detail, None);
}

#[test]
fn the_last_continued_in_wins_over_an_earlier_stopped_move() {
    let w = world();
    job(
        &w,
        "home/.claude",
        "aa11bb22",
        "old-conv",
        "first",
        "stopped",
        "",
    );
    job(
        &w,
        "lanes/b",
        "cc33dd44",
        "mid-conv",
        "middle",
        "stopped",
        r#","movedFromSessionId":"old-conv""#,
    );
    job(
        &w,
        "lanes/b",
        "ee55ff66",
        "last-conv",
        "latest",
        "working",
        "",
    );
    transcript(
        &w,
        "home/.claude",
        "old-conv",
        &[said("hi"), continued("old-conv", "last-conv")],
    );
    let rows = poll(&w.roots);
    assert_eq!(
        row(&rows, "old-conv").detail.as_deref(),
        Some("Continued in latest")
    );
}

#[test]
fn a_moved_job_prefers_a_live_target_over_a_stopped_one() {
    let w = world();
    job(
        &w,
        "home/.claude",
        "aa11bb22",
        "old-conv",
        "first",
        "stopped",
        "",
    );
    job(
        &w,
        "lanes/b",
        "cc33dd44",
        "mid-conv",
        "middle",
        "stopped",
        r#","movedFromSessionId":"old-conv""#,
    );
    job(
        &w,
        "lanes/b",
        "ee55ff66",
        "last-conv",
        "latest",
        "working",
        r#","movedFromSessionId":"old-conv""#,
    );
    let rows = poll(&w.roots);
    assert_eq!(
        row(&rows, "old-conv").detail.as_deref(),
        Some("Continued in latest")
    );
}

#[test]
fn a_job_named_after_a_bash_command_takes_the_first_real_prompt() {
    let w = world();
    job(
        &w,
        "lanes/b",
        "cc33dd44",
        "new-conv",
        "! gh pr review 435 --approve",
        "working",
        "",
    );
    transcript(
        &w,
        "lanes/b",
        "new-conv",
        &[
            r#"{"type":"custom-title","customTitle":"! gh pr review 435 --approve","sessionId":"new-conv"}"#.to_string(),
            r#"{"type":"user","cwd":"/w","message":{"role":"user","content":"<bash-input>gh pr review 435</bash-input>"}}"#.to_string(),
            said("fix the notch"),
        ],
    );
    let rows = poll(&w.roots);
    assert_eq!(row(&rows, "new-conv").name, "fix the notch");
}

#[test]
fn a_job_named_after_a_bash_command_with_no_transcript_falls_back_to_its_short_id() {
    let w = world();
    job(
        &w,
        "lanes/b",
        "cc33dd44",
        "new-conv",
        "! git status",
        "working",
        "",
    );
    let rows = poll(&w.roots);
    assert_eq!(row(&rows, "new-conv").name, "cc33dd44");
}

#[test]
fn a_live_move_wins_over_an_older_continued_in_record() {
    let w = world();
    job(
        &w,
        "home/.claude",
        "aa11bb22",
        "conv-a",
        "first",
        "stopped",
        "",
    );
    job(&w, "lanes/b", "cc33dd44", "conv-b", "second", "stopped", "");
    job(
        &w,
        "lanes/b",
        "ee55ff66",
        "conv-c",
        "third",
        "working",
        r#","movedFromSessionId":"conv-a""#,
    );
    transcript(
        &w,
        "home/.claude",
        "conv-a",
        &[said("hi"), continued("conv-a", "conv-b")],
    );
    let rows = poll(&w.roots);
    assert_eq!(
        row(&rows, "conv-a").detail.as_deref(),
        Some("Continued in third")
    );
}

#[test]
fn a_bounce_back_does_not_drop_the_link_of_the_row_that_moved_on() {
    let w = world();
    job(
        &w,
        "home/.claude",
        "aa11bb22",
        "conv-a",
        "first",
        "stopped",
        "",
    );
    job(&w, "lanes/b", "cc33dd44", "conv-b", "second", "stopped", "");
    job(
        &w,
        "lanes/b",
        "ee55ff66",
        "conv-c",
        "third",
        "working",
        r#","movedFromSessionId":"conv-a""#,
    );
    transcript(
        &w,
        "home/.claude",
        "conv-a",
        &[said("hi"), continued("conv-a", "conv-b")],
    );
    transcript(
        &w,
        "lanes/b",
        "conv-b",
        &[said("hi"), continued("conv-b", "conv-a")],
    );
    let rows = poll(&w.roots);
    assert_eq!(
        row(&rows, "conv-a").detail.as_deref(),
        Some("Continued in third")
    );
    assert_eq!(
        row(&rows, "conv-b").detail.as_deref(),
        Some("Continued in first")
    );
}
