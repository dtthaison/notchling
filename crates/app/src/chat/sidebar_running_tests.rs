use super::*;
use crate::chat::data::Tool as Row;
use crate::chat::sidebar::sections;
use crate::chat::sidebar::tests::session;
use notchling_engine::delegate::options::{Options, Tool};
use notchling_engine::delegate::record::End;
use notchling_kit::Status;
use std::time::Duration;

const NOW_MS: i64 = 1_000_000_000_000;

fn job(parent: &str, started: f64, pid: u32) -> Delegation {
    let options = Options {
        tool: Tool::Codex,
        prompt: "Review the diff".into(),
        model: None,
        effort: None,
        folder: "/work".into(),
        out: None,
        write: false,
        commands: Vec::new(),
        map: false,
        session: None,
        timeout: Duration::from_secs(30),
    };
    Delegation::new(parent, "/work", &options, started, pid)
}

fn ended(mut d: Delegation) -> Delegation {
    d.ended = Some(d.started + 5.0);
    d.outcome = Some(End::Ok);
    d
}

fn alive(_: u32) -> bool {
    true
}

fn dead(_: u32) -> bool {
    false
}

fn unchanged(_: &Delegation) -> Option<f64> {
    None
}

fn now() -> f64 {
    NOW_MS as f64 / 1000.0
}

fn idle_with_transcript(id: &str, stem: &str) -> Session {
    let mut s = session(id, AgentGroup::Completed, None, Row::Claude);
    let path = format!("/w/.claude/projects/p/{stem}.jsonl");
    s.agent.transcript_path = Some(path.clone());
    s.transcript = Some(path.into());
    s
}

fn titles(sessions: &[Session]) -> Vec<&'static str> {
    sections(sessions, NOW_MS).iter().map(|s| s.title).collect()
}

#[test]
fn a_finished_session_with_a_running_delegate_job_stays_under_working() {
    let sessions = vec![idle_with_transcript("job-a", "t-a")];
    let parents = job_parents(&[job("t-a", now() - 60.0, 7)], now(), &alive, &unchanged);
    let busy = busy(&sessions, &parents, None, false);
    let shown = lifted(&sessions, &busy);
    assert_eq!(titles(&shown), [t::chat::working()]);
    let row = &sections(&shown, NOW_MS)[0].rows[0];
    assert_eq!(row.status, Status::Working);
    assert_eq!(row.status_line, t::chat::background_running());
}

#[test]
fn a_job_that_ended_or_whose_process_is_gone_leaves_the_session_done() {
    let sessions = vec![idle_with_transcript("job-a", "t-a")];
    let records = [ended(job("t-a", now() - 60.0, 7))];
    let gone = [job("t-a", now() - 60.0, 8)];
    for parents in [
        job_parents(&records, now(), &alive, &unchanged),
        job_parents(&gone, now(), &dead, &unchanged),
    ] {
        let busy = busy(&sessions, &parents, None, false);
        assert_eq!(titles(&lifted(&sessions, &busy)), [t::chat::done()]);
    }
}

#[test]
fn another_sessions_job_does_not_lift_this_one() {
    let sessions = vec![
        idle_with_transcript("job-a", "t-a"),
        idle_with_transcript("job-b", "t-b"),
    ];
    let parents = job_parents(&[job("t-b", now() - 60.0, 7)], now(), &alive, &unchanged);
    let busy = busy(&sessions, &parents, None, false);
    let shown = lifted(&sessions, &busy);
    let sections = sections(&shown, NOW_MS);
    assert_eq!(sections[0].title, t::chat::working());
    assert_eq!(sections[0].rows[0].id, "job-b");
    assert_eq!(sections[1].title, t::chat::done());
    assert_eq!(sections[1].rows[0].id, "job-a");
}

#[test]
fn a_codex_session_matches_its_thread_id() {
    let sessions = vec![session(
        "codex:th-1",
        AgentGroup::Completed,
        None,
        Row::Codex,
    )];
    let parents = job_parents(&[job("th-1", now() - 60.0, 7)], now(), &alive, &unchanged);
    let busy = busy(&sessions, &parents, None, false);
    assert_eq!(titles(&lifted(&sessions, &busy)), [t::chat::working()]);
}

#[test]
fn the_selected_session_with_running_shells_or_subagents_stays_under_working() {
    let sessions = vec![
        idle_with_transcript("job-a", "t-a"),
        idle_with_transcript("job-b", "t-b"),
    ];
    let busy = busy(&sessions, &HashSet::new(), Some("job-a"), true);
    let shown = lifted(&sessions, &busy);
    let sections = sections(&shown, NOW_MS);
    assert_eq!(sections[0].rows[0].id, "job-a");
    assert_eq!(sections[0].title, t::chat::working());
    assert_eq!(sections[1].rows[0].id, "job-b");
}

#[test]
fn nothing_running_borrows_the_sessions_as_they_are() {
    let sessions = vec![idle_with_transcript("job-a", "t-a")];
    let busy = busy(&sessions, &HashSet::new(), Some("job-a"), false);
    assert!(matches!(lifted(&sessions, &busy), Cow::Borrowed(_)));
}

#[test]
fn a_session_that_needs_input_keeps_its_group() {
    let sessions = vec![session("job-a", AgentGroup::NeedsInput, None, Row::Claude)];
    let busy = busy(&sessions, &HashSet::new(), Some("job-a"), true);
    assert_eq!(titles(&lifted(&sessions, &busy)), [t::chat::needs_input()]);
}

#[test]
fn a_job_quiet_past_the_cutoff_leaves_the_session_done() {
    let sessions = vec![idle_with_transcript("job-a", "t-a")];
    let started = now() - QUIET_CUTOFF_SECS - 60.0;
    let records = [job("t-a", started, 7)];
    let quiet = job_parents(&records, now(), &alive, &unchanged);
    assert!(quiet.is_empty());
    let busy = busy(&sessions, &quiet, None, false);
    assert_eq!(titles(&lifted(&sessions, &busy)), [t::chat::done()]);
    let fresh = |_: &Delegation| Some(now() - 60.0);
    let writing = job_parents(&records, now(), &alive, &fresh);
    assert!(writing.contains("t-a"));
}

#[test]
fn a_session_whose_process_ended_is_never_lifted() {
    for label in [
        "Exited",
        "Stopped",
        "Failed",
        "killed",
        "Crashed",
        "Cancelled",
    ] {
        let mut s = idle_with_transcript("job-a", "t-a");
        s.agent.label = label.into();
        let sessions = vec![s];
        let busy = busy(&sessions, &HashSet::new(), Some("job-a"), true);
        assert!(
            !titles(&lifted(&sessions, &busy)).contains(&t::chat::working()),
            "{label}"
        );
    }
}
