use std::path::Path;
use std::sync::Arc;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_engine::delegate::options::{Options, Tool as DelegateTool};
use notchling_engine::delegate::record::{self, Delegation};
use notchling_engine::sessions::names::NameStore;
use notchling_local_api::ClientError;
use serde_json::{json, Value};

use super::*;
use crate::actions::{Actions, Transport};
use crate::chat::data::DataRoot;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;
use crate::testutil::Scratch;

#[path = "open_session_tests.rs"]
mod open_session;

const PAST: &str = "11111111-2222-3333-4444-555555555555";

struct Fake;

impl Transport for Fake {
    fn call(&self, _op: &str, _args: Value) -> Result<Value, ClientError> {
        Ok(json!({"acting": true}))
    }
}

fn claude_past(s: &Scratch) {
    s.write(
        &format!("claude/projects/-w-app/{PAST}.jsonl"),
        "{\"type\":\"user\",\"cwd\":\"/w/app\",\"message\":{\"role\":\"user\",\"content\":\"An old question\"}}\n",
    );
}

fn codex_rollout(s: &Scratch, id: &str) {
    s.write(
        &format!("codex/sessions/2026/11/07/rollout-2026-11-07T08-00-00-{id}.jsonl"),
        &format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/w/app\"}}}}\n{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"Codex {id}\"}}]}}}}\n"),
    );
}

fn agent_session(s: &Scratch, id: &str) {
    s.write(
        &format!("notchling/agent/sessions/2026/11/07/{id}.jsonl"),
        &format!("{{\"v\":1,\"ts\":1,\"t\":\"meta\",\"id\":\"{id}\",\"cwd\":\"/w/app\",\"model\":\"m\"}}\n{{\"v\":1,\"ts\":2,\"t\":\"user\",\"id\":\"u1\",\"text\":\"Hello\"}}\n"),
    );
}

fn delegated(root: &Path, tool: &str, session: &str) {
    let options = Options {
        tool: DelegateTool::Codex,
        prompt: "Review the diff".into(),
        model: None,
        effort: None,
        folder: "/w/app".into(),
        out: None,
        write: false,
        commands: Vec::new(),
        map: false,
        session: None,
        timeout: std::time::Duration::from_secs(30),
    };
    let mut job = Delegation::new("parent", "/w/app", &options, 1_000.0, 1);
    job.tool = tool.into();
    job.session = Some(session.into());
    record::write(&root.join("notchling/delegations"), &job).expect("a record");
}

fn open(cx: &mut TestAppContext, root: &Path) -> (Entity<ChatView>, VisualTestContext) {
    let actions = Arc::new(Actions::over(Box::new(Fake)));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let root = DataRoot::fixture(root);
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let source = Arc::new(SessionSource::attached());
            ChatView::with_source(root, source, window, cx)
        })
    });
    window.run_until_parked();
    (chat, window.clone())
}

fn act(
    chat: &Entity<ChatView>,
    window: &mut VisualTestContext,
    change: impl FnOnce(&mut ChatView, &mut Context<ChatView>),
) {
    window.update(|_, cx| chat.update(cx, change));
    window.run_until_parked();
}

fn held(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> Vec<String> {
    window.update(|_, cx| {
        let view = chat.read(cx);
        view.sessions.iter().map(|s| s.agent.id.clone()).collect()
    })
}

#[gpui::test]
fn delegated_runs_of_codex_and_notchling_agent_are_not_listed(cx: &mut TestAppContext) {
    let s = Scratch::new("completed-delegated");
    claude_past(&s);
    codex_rollout(&s, "cx-mine");
    codex_rollout(&s, "cx-job");
    agent_session(&s, "ag-mine");
    agent_session(&s, "ag-job");
    delegated(s.path(), "codex", "cx-job");
    delegated(s.path(), "agent", "ag-job");
    let (chat, mut window) = open(cx, s.path());
    act(&chat, &mut window, |view, cx| view.toggle_completed(cx));
    let (mut shown, skip) = window.update(|_, cx| {
        let view = chat.read(cx);
        let past = view.past.items.iter().map(|item| item.id.clone());
        (past.collect::<Vec<_>>(), view.past_skip())
    });
    shown.extend(held(&chat, &mut window));
    for id in [PAST, "codex:cx-mine", "notchling:ag-mine"] {
        assert!(shown.iter().any(|have| have == id), "{id}: {shown:?}");
    }
    for id in ["codex:cx-job", "notchling:ag-job"] {
        assert!(!shown.iter().any(|have| have == id), "{id}: {shown:?}");
        assert!(skip.contains(id), "{id}");
    }
}

fn pruned(s: &Scratch, ids: &[&str]) {
    s.write("notchling/delegations/pruned-rows.txt", &ids.join("\n"));
}

fn claude_live(s: &Scratch, id: &str) {
    let pid = std::process::id();
    s.write(
        &format!("claude/projects/-w-app/{id}.jsonl"),
        "{\"type\":\"user\",\"cwd\":\"/w/app\",\"message\":{\"role\":\"user\",\"content\":\"Resumed\"}}\n",
    );
    s.write(
        &format!("claude/sessions/{pid}.json"),
        &format!(
            r#"{{"sessionId":"{id}","pid":{pid},"cwd":"/w/app","status":"idle","name":"resumed run","startedAt":1794160000000}}"#
        ),
    );
}

fn selected(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> Option<String> {
    window.update(|_, cx| chat.read(cx).selected.clone())
}

#[gpui::test]
fn an_agent_run_the_user_opened_stays_when_it_ends_as_a_delegated_one(cx: &mut TestAppContext) {
    let s = Scratch::new("completed-opened-job");
    agent_session(&s, "ag-other");
    agent_session(&s, "ag-run");
    let (chat, mut window) = open(cx, s.path());
    for id in ["notchling:ag-other", "notchling:ag-run"] {
        act(&chat, &mut window, |view, cx| view.select(id, cx));
    }
    delegated(s.path(), "agent", "ag-run");
    act(&chat, &mut window, |view, cx| view.reload_now(cx));
    assert_eq!(
        selected(&chat, &mut window).as_deref(),
        Some("notchling:ag-run")
    );
    act(&chat, &mut window, |view, cx| {
        view.select("notchling:ag-other", cx)
    });
    act(&chat, &mut window, |view, cx| view.reload_now(cx));
    let have = held(&chat, &mut window);
    assert!(have.iter().any(|id| id == "notchling:ag-run"), "{have:?}");
}

#[gpui::test]
fn the_run_chat_is_showing_stays_when_it_ends_as_a_delegated_one(cx: &mut TestAppContext) {
    let s = Scratch::new("completed-shown-job");
    agent_session(&s, "ag-one");
    agent_session(&s, "ag-two");
    let (chat, mut window) = open(cx, s.path());
    let shown = selected(&chat, &mut window).expect("a row is selected");
    let other = if shown == "notchling:ag-one" {
        "notchling:ag-two"
    } else {
        "notchling:ag-one"
    };
    delegated(s.path(), "agent", shown.trim_start_matches("notchling:"));
    act(&chat, &mut window, |view, cx| view.reload_now(cx));
    assert_eq!(selected(&chat, &mut window), Some(shown.clone()));
    act(&chat, &mut window, |view, cx| view.select(other, cx));
    act(&chat, &mut window, |view, cx| view.reload_now(cx));
    let have = held(&chat, &mut window);
    assert!(!have.contains(&shown), "never opened by the user: {have:?}");
}

#[gpui::test]
fn a_delegated_run_taken_over_here_is_not_skipped_by_completed(cx: &mut TestAppContext) {
    let s = Scratch::new("completed-taken-over");
    pruned(&s, &["codex:took-over", "codex:untouched"]);
    let (chat, mut window) = open(cx, s.path());
    act(&chat, &mut window, |view, _| {
        view.used.insert("codex:took-over".into(), 0.0);
        view.mark_used("codex:mine");
    });
    let skip = window.update(|_, cx| chat.read(cx).past_skip());
    assert!(!skip.contains("codex:took-over"), "{skip:?}");
    assert!(skip.contains("codex:untouched"), "{skip:?}");
}

#[gpui::test]
fn a_delegated_claude_run_opened_here_is_listed_in_completed(cx: &mut TestAppContext) {
    let s = Scratch::new("completed-claude-job");
    claude_past(&s);
    pruned(&s, &[PAST]);
    let (chat, mut window) = open(cx, s.path());
    let listed = |chat: &Entity<ChatView>, window: &mut VisualTestContext| {
        window.update(|_, cx| {
            let items = chat.read(cx).past.items.iter();
            items.map(|item| item.id.clone()).collect::<Vec<_>>()
        })
    };
    act(&chat, &mut window, |view, cx| view.toggle_completed(cx));
    assert!(listed(&chat, &mut window).is_empty(), "not opened yet");
    act(&chat, &mut window, |view, cx| {
        view.select(PAST, cx);
        view.toggle_completed(cx);
        view.toggle_completed(cx);
    });
    assert_eq!(listed(&chat, &mut window), [PAST]);
}

#[gpui::test]
fn a_resumed_claude_run_with_a_pruned_record_is_listed_while_live(cx: &mut TestAppContext) {
    let s = Scratch::new("completed-resumed");
    claude_live(&s, "resumed-run");
    pruned(&s, &["resumed-run"]);
    let (chat, mut window) = open(cx, s.path());
    let have = held(&chat, &mut window);
    assert!(have.iter().any(|id| id == "resumed-run"), "{have:?}");
}

#[gpui::test]
fn completed_rows_stay_among_the_sessions_after_a_close_and_a_reload(cx: &mut TestAppContext) {
    let s = Scratch::new("completed-reload");
    claude_past(&s);
    let (chat, mut window) = open(cx, s.path());
    act(&chat, &mut window, |view, cx| view.toggle_completed(cx));
    assert!(held(&chat, &mut window).iter().any(|id| id == PAST));

    act(&chat, &mut window, |view, cx| {
        view.close_rows(vec![PAST.to_owned()], cx)
    });
    assert!(
        held(&chat, &mut window).iter().any(|id| id == PAST),
        "closed"
    );
    act(&chat, &mut window, |view, cx| view.reload_now(cx));
    assert!(
        held(&chat, &mut window).iter().any(|id| id == PAST),
        "reload"
    );

    act(&chat, &mut window, |view, cx| view.select(PAST, cx));
    act(&chat, &mut window, |view, cx| view.reload_now(cx));
    let selected = window.update(|_, cx| chat.read(cx).selected.clone());
    assert_eq!(selected.as_deref(), Some(PAST));
}

#[gpui::test]
fn a_renamed_session_has_its_saved_name_in_the_completed_list(cx: &mut TestAppContext) {
    let s = Scratch::new("completed-renamed");
    claude_past(&s);
    NameStore::new(crate::chat::rename::file(&s.path().join("notchling")))
        .rename(PAST, "Payment bug")
        .expect("saved");
    let (chat, mut window) = open(cx, s.path());
    act(&chat, &mut window, |view, cx| view.toggle_completed(cx));
    let titles = window.update(|_, cx| {
        let view = chat.read(cx);
        let items = view.past.items.iter();
        items.map(|item| item.title.clone()).collect::<Vec<_>>()
    });
    assert_eq!(titles, ["Payment bug"]);
}
