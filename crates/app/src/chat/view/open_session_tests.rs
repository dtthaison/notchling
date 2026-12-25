use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_local_api::Event;

use super::*;
use crate::chat::data::Tool;
use crate::chat::markers;
use crate::chat::sidebar::tests::session;

fn claude_row(id: &str, target: AgentTarget, group: AgentGroup) -> Agent {
    let mut agent = session(id, group, None, Tool::Claude).agent;
    agent.cwd = "/w/app".into();
    agent.target = target;
    agent
}

fn job_row(id: &str, job: &str) -> Agent {
    claude_row(id, AgentTarget::Job(job.into()), AgentGroup::Completed)
}

fn seed(chat: &Entity<ChatView>, window: &mut VisualTestContext, rows: Vec<Agent>) {
    act(chat, window, |view, cx| {
        view.source.seed_agents(rows);
        view.reload_now(cx);
    });
}

fn select(chat: &Entity<ChatView>, window: &mut VisualTestContext, id: &str) {
    act(chat, window, |view, cx| view.select(id, cx));
}

fn reload(chat: &Entity<ChatView>, window: &mut VisualTestContext) {
    act(chat, window, |view, cx| view.reload_now(cx));
}

fn type_reply(chat: &Entity<ChatView>, window: &mut VisualTestContext) {
    act(chat, window, |view, cx| view.bench_type("half a reply", cx));
}

fn reply_box(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> String {
    window.update(|_, cx| chat.read(cx).tools.editor.read(cx).text().to_owned())
}

fn transcript(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> String {
    window.update(|_, cx| format!("{:?}", chat.read(cx).conversation.items))
}

fn newer_agent_sessions(s: &Scratch) {
    for n in 0..crate::chat::notchling_list::ROWS {
        s.write(
            &format!("notchling/agent/sessions/2026/11/08/newer-{n}.jsonl"),
            &format!("{{\"v\":1,\"ts\":1,\"t\":\"meta\",\"id\":\"newer-{n}\",\"cwd\":\"/w/app\",\"model\":\"m\"}}\n{{\"v\":1,\"ts\":2,\"t\":\"user\",\"id\":\"u1\",\"text\":\"Newer\"}}\n"),
        );
    }
}

fn assert_open(
    chat: &Entity<ChatView>,
    window: &mut VisualTestContext,
    id: &str,
    text_in_transcript: &str,
) {
    assert_eq!(selected(chat, window).as_deref(), Some(id));
    let have = held(chat, window);
    assert_eq!(have.iter().filter(|row| *row == id).count(), 1, "{have:?}");
    assert_eq!(reply_box(chat, window), "half a reply");
    let shown = transcript(chat, window);
    assert!(shown.contains(text_in_transcript), "{shown}");
}

#[gpui::test]
fn the_open_agent_run_stays_when_newer_ones_push_it_off_the_list(cx: &mut TestAppContext) {
    let s = Scratch::new("open-agent-pushed-off");
    agent_session(&s, "ag-open");
    let (chat, mut window) = open(cx, s.path());
    select(&chat, &mut window, "notchling:ag-open");
    type_reply(&chat, &mut window);
    newer_agent_sessions(&s);
    for _ in 0..2 {
        reload(&chat, &mut window);
        assert_open(&chat, &mut window, "notchling:ag-open", "Hello");
    }
    select(&chat, &mut window, "notchling:newer-0");
    reload(&chat, &mut window);
    let have = held(&chat, &mut window);
    assert!(!have.iter().any(|id| id == "notchling:ag-open"), "{have:?}");
}

#[gpui::test]
fn the_open_claude_run_stays_when_it_drops_off_the_list(cx: &mut TestAppContext) {
    let s = Scratch::new("open-claude-dropped");
    claude_live(&s, "run-one");
    agent_session(&s, "ag-other");
    let (chat, mut window) = open(cx, s.path());
    seed(&chat, &mut window, vec![job_row("run-one", "job-one")]);
    select(&chat, &mut window, "run-one");
    type_reply(&chat, &mut window);
    seed(&chat, &mut window, Vec::new());
    for _ in 0..2 {
        reload(&chat, &mut window);
        assert_open(&chat, &mut window, "run-one", "Resumed");
    }
}

#[gpui::test]
fn a_row_the_daemon_only_drops_stays_open(cx: &mut TestAppContext) {
    let s = Scratch::new("open-codex-dropped");
    codex_rollout(&s, "cx-open");
    agent_session(&s, "ag-other");
    let (chat, mut window) = open(cx, s.path());
    select(&chat, &mut window, "codex:cx-open");
    type_reply(&chat, &mut window);
    act(&chat, &mut window, |view, cx| {
        view.source.seed_event(Event {
            event: "session.changed".into(),
            data: json!({"id": "codex:cx-open", "row": null}),
        });
        view.reload_now(cx);
    });
    reload(&chat, &mut window);
    assert_open(&chat, &mut window, "codex:cx-open", "Codex cx-open");
}

#[gpui::test]
fn a_session_deleted_through_the_daemon_is_not_held_open(cx: &mut TestAppContext) {
    let s = Scratch::new("open-codex-deleted");
    codex_rollout(&s, "cx-gone");
    agent_session(&s, "ag-other");
    let (chat, mut window) = open(cx, s.path());
    select(&chat, &mut window, "codex:cx-gone");
    act(&chat, &mut window, |view, cx| {
        view.source.seed_event(Event {
            event: "session.changed".into(),
            data: json!({"id": "codex:cx-gone", "row": null, "deleted": true}),
        });
        view.reload_now(cx);
    });
    reload(&chat, &mut window);
    assert_eq!(
        selected(&chat, &mut window).as_deref(),
        Some("notchling:ag-other")
    );
    assert!(!held(&chat, &mut window)
        .iter()
        .any(|id| id == "codex:cx-gone"));
}

#[gpui::test]
fn an_open_run_whose_transcript_was_removed_is_not_held_open(cx: &mut TestAppContext) {
    let s = Scratch::new("open-agent-trashed");
    agent_session(&s, "ag-gone");
    agent_session(&s, "ag-other");
    let (chat, mut window) = open(cx, s.path());
    select(&chat, &mut window, "notchling:ag-gone");
    let file = "notchling/agent/sessions/2026/11/07/ag-gone.jsonl";
    std::fs::remove_file(s.path().join(file)).expect("the session file");
    reload(&chat, &mut window);
    assert_eq!(
        selected(&chat, &mut window).as_deref(),
        Some("notchling:ag-other")
    );
    assert_eq!(held(&chat, &mut window), ["notchling:ag-other"]);
}

#[gpui::test]
fn a_session_the_user_removed_does_not_come_back(cx: &mut TestAppContext) {
    let s = Scratch::new("open-removed");
    let (chat, mut window) = open(cx, s.path());
    let gone = job_row("gone-run", "job-gone");
    let other = claude_row(
        "other-run",
        AgentTarget::Job("job-other".into()),
        AgentGroup::Working,
    );
    seed(&chat, &mut window, vec![gone, other.clone()]);
    select(&chat, &mut window, "gone-run");
    act(&chat, &mut window, |view, cx| {
        view.remove_row("gone-run".into(), cx);
        view.source.seed_agents(vec![other]);
    });
    reload(&chat, &mut window);
    assert_eq!(selected(&chat, &mut window).as_deref(), Some("other-run"));
    let have = held(&chat, &mut window);
    assert!(!have.iter().any(|id| id == "gone-run"), "{have:?}");
}

#[gpui::test]
fn the_open_job_follows_its_new_session_id_with_the_typed_text(cx: &mut TestAppContext) {
    let s = Scratch::new("open-job-new-id");
    agent_session(&s, "ag-other");
    let (chat, mut window) = open(cx, s.path());
    seed(&chat, &mut window, vec![job_row("job-1", "job-1")]);
    select(&chat, &mut window, "job-1");
    type_reply(&chat, &mut window);
    seed(&chat, &mut window, vec![job_row("new-session", "job-1")]);
    assert_eq!(selected(&chat, &mut window).as_deref(), Some("new-session"));
    assert_eq!(reply_box(&chat, &mut window), "half a reply");
    let have = held(&chat, &mut window);
    assert!(!have.iter().any(|id| id == "job-1"), "{have:?}");
}

#[gpui::test]
fn a_resumed_run_that_arrives_late_does_not_take_the_selection(cx: &mut TestAppContext) {
    let s = Scratch::new("open-late-resume");
    agent_session(&s, "ag-one");
    let (chat, mut window) = open(cx, s.path());
    act(&chat, &mut window, |view, cx| {
        view.show_resumed_job("job-late", cx)
    });
    select(&chat, &mut window, "notchling:ag-one");
    type_reply(&chat, &mut window);
    seed(&chat, &mut window, vec![job_row("resumed-run", "job-late")]);
    assert_eq!(
        selected(&chat, &mut window).as_deref(),
        Some("notchling:ag-one")
    );
    assert_eq!(reply_box(&chat, &mut window), "half a reply");
}

#[gpui::test]
fn an_asked_session_that_arrives_late_does_not_take_the_selection(cx: &mut TestAppContext) {
    let s = Scratch::new("open-late-ask");
    agent_session(&s, "ag-one");
    let (chat, mut window) = open(cx, s.path());
    act(&chat, &mut window, |view, cx| {
        view.show_ask("late-run", "ask-1", cx)
    });
    select(&chat, &mut window, "notchling:ag-one");
    let late = AgentTarget::Resume {
        session_id: "late-run".into(),
        cwd: "/w/app".into(),
    };
    seed(
        &chat,
        &mut window,
        vec![claude_row("late-run", late, AgentGroup::Completed)],
    );
    assert_eq!(
        selected(&chat, &mut window).as_deref(),
        Some("notchling:ag-one")
    );
}

#[gpui::test]
fn an_untouched_agent_run_with_a_pruned_record_stays_hidden(cx: &mut TestAppContext) {
    let s = Scratch::new("open-pruned-agent");
    agent_session(&s, "ag-pruned");
    agent_session(&s, "ag-other");
    pruned(&s, &["notchling:ag-pruned"]);
    let (chat, mut window) = open(cx, s.path());
    reload(&chat, &mut window);
    let have = held(&chat, &mut window);
    assert_eq!(have, ["notchling:ag-other"]);
}

#[gpui::test]
fn an_untouched_exited_claude_run_with_a_pruned_record_stays_hidden(cx: &mut TestAppContext) {
    let s = Scratch::new("open-pruned-claude");
    agent_session(&s, "ag-other");
    pruned(&s, &["gone-run"]);
    let (chat, mut window) = open(cx, s.path());
    let mut exited = job_row("gone-run", "job-gone");
    exited.label = markers::EXITED.into();
    seed(&chat, &mut window, vec![exited]);
    let have = held(&chat, &mut window);
    assert_eq!(have, ["notchling:ag-other"]);
}
