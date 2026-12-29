#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_engine::contract::channels::APP;
use notchling_local_api::{ApiError, ClientError, ErrorCode};
use serde_json::{json, Value};

use super::super::ChatView;
use crate::actions::{Actions, Transport};
use crate::chat::data::{DataRoot, Session, Tool};
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;
type Handler = Arc<dyn Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync>;

struct Hooked {
    calls: Calls,
    handle: Handler,
}

impl Transport for Hooked {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        if op == "session.chrome" {
            return Ok(json!({}));
        }
        self.calls
            .lock()
            .unwrap()
            .push((op.to_owned(), args.clone()));
        (self.handle)(op, &args)
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("notchling-slash-{tag}-{nanos}"));
    fs::create_dir_all(dir.join("claude")).unwrap();
    fs::create_dir_all(dir.join("notchling")).unwrap();
    fs::create_dir_all(dir.join("codex")).unwrap();
    fs::create_dir_all(dir.join("antigravity-cli")).unwrap();
    dir
}

fn write_skill(root: &Path, name: &str, description: &str) {
    let dir = root.join("claude").join("skills").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n---\nbody\n"),
    )
    .unwrap();
}

fn open_with(
    cx: &mut TestAppContext,
    root: DataRoot,
    handle: impl Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync + 'static,
) -> (Entity<ChatView>, VisualTestContext, Calls) {
    let calls: Calls = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Hooked {
        calls: calls.clone(),
        handle: Arc::new(handle),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let source = Arc::new(SessionSource::attached());
    let window = cx.add_empty_window();
    let chat =
        window.update(|window, cx| cx.new(|cx| ChatView::with_source(root, source, window, cx)));
    let mut window = window.clone();
    settle(&mut window);
    calls.lock().unwrap().clear();
    (chat, window, calls)
}

fn fixture_root() -> DataRoot {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
    DataRoot::fixture(&fixture)
}

fn settle(window: &mut VisualTestContext) {
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
}

fn add_and_select(chat: &Entity<ChatView>, window: &mut VisualTestContext, id: &str, tool: Tool) {
    use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let agent = Agent {
                id: id.to_owned(),
                name: "test".into(),
                project: "proj".into(),
                cwd: "/tmp/no-project".to_owned(),
                group: AgentGroup::Working,
                label: "Working".into(),
                detail: None,
                since_ms: 1,
                target: AgentTarget::Job("j1".into()),
                suggested_reply: None,
                transcript_path: None,
                host: "Background".into(),
                headless: false,
                config_dir: None,
                command: None,
                resume_session_id: None,
                at_prompt: false,
                node: None,
                worktree_path: None,
                blocker: None,
            };
            let session = Session {
                agent,
                tool,
                transcript: None,
            };
            if id.starts_with("claude-new:") {
                view.new_drafts.push(session.clone());
            }
            view.sessions.push(session);
            view.select(id, cx);
        })
    });
    settle(window);
}

fn type_slash(chat: &Entity<ChatView>, window: &mut VisualTestContext, text: &str) {
    let id = window.update(|_, cx| chat.read(cx).selected.clone().unwrap());
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.put_draft(&id, text.to_owned(), cx);
            view.slash_typed(text, cx);
        })
    });
    settle(window);
}

fn row_names(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> Vec<String> {
    window.update(|_, cx| {
        chat.read(cx)
            .slash_rows(cx)
            .into_iter()
            .map(|c| c.name)
            .collect()
    })
}

fn ops_matching(calls: &Calls, target: &str) -> Vec<Value> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| op == target)
        .map(|(_, args)| args.clone())
        .collect()
}

fn agy_commands(id: &str, names: &[&str]) -> Value {
    let commands: Vec<Value> = names
        .iter()
        .map(|name| {
            json!({
                "name": name,
                "description": "Command",
                "argumentHint": null,
                "source": "session",
                "available": true,
                "route": "message"
            })
        })
        .collect();
    json!({"id": id, "tool": "antigravity", "commands": commands})
}

#[gpui::test]
fn claude_new_draft_lists_local_commands_without_daemon_op(cx: &mut TestAppContext) {
    let root_dir = temp_dir("claude-new");
    write_skill(&root_dir, "local-skill", "Local helper");
    let (chat, mut window, calls) = open_with(cx, DataRoot::fixture(&root_dir), |op, _| {
        if op == "session.commands" {
            return Err(ClientError::Api(ApiError::new(
                ErrorCode::BadRequest,
                "no such session",
            )));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "claude-new:d1", Tool::Claude);
    type_slash(&chat, &mut window, "/local");
    assert_eq!(row_names(&chat, &mut window), ["local-skill"]);
    assert!(ops_matching(&calls, "session.commands").is_empty());
    let _ = fs::remove_dir_all(root_dir);
}

#[gpui::test]
fn claude_with_old_daemon_still_lists_local_commands(cx: &mut TestAppContext) {
    let root_dir = temp_dir("claude-old");
    write_skill(&root_dir, "disk-skill", "On disk");
    let (chat, mut window, _) = open_with(cx, DataRoot::fixture(&root_dir), |op, _| {
        if op == "session.commands" {
            return Err(ClientError::Api(ApiError::new(
                ErrorCode::UnknownOp,
                "unknown op",
            )));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "claude:s1", Tool::Claude);
    type_slash(&chat, &mut window, "/disk");
    assert_eq!(row_names(&chat, &mut window), ["disk-skill"]);
    window.update(|_, cx| assert_eq!(chat.read(cx).tools.error, None));
    let _ = fs::remove_dir_all(root_dir);
}

#[gpui::test]
fn claude_before_daemon_answers_still_lists_local_commands(cx: &mut TestAppContext) {
    let root_dir = temp_dir("claude-pending");
    write_skill(&root_dir, "early-skill", "Ready now");
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    let (chat, mut window, _) = open_with(cx, DataRoot::fixture(&root_dir), move |op, _| {
        if op == "session.commands" {
            let _ = gate_rx.lock().unwrap().recv_timeout(Duration::from_secs(2));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "claude:s1", Tool::Claude);
    type_slash(&chat, &mut window, "/early");
    assert_eq!(row_names(&chat, &mut window), ["early-skill"]);
    let _ = gate_tx.send(());
    let _ = fs::remove_dir_all(root_dir);
}

#[gpui::test]
fn claude_skill_created_while_running_is_listed_and_not_held_as_unknown(cx: &mut TestAppContext) {
    let root_dir = temp_dir("claude-fresh");
    let (chat, mut window, calls) = open_with(cx, DataRoot::fixture(&root_dir), |op, args| {
        if op == "session.commands" {
            return Ok(json!({
                "id": args["id"],
                "tool": "claude",
                "commands": [
                    {"name": "compact", "description": "Compact", "argumentHint": null, "source": "built_in", "available": true, "route": "message"}
                ]
            }));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "claude:s1", Tool::Claude);
    type_slash(&chat, &mut window, "/");
    write_skill(&root_dir, "fresh-skill", "Made live");
    type_slash(&chat, &mut window, "/");
    type_slash(&chat, &mut window, "/fresh");
    assert_eq!(row_names(&chat, &mut window), ["fresh-skill"]);
    type_slash(&chat, &mut window, "/fresh-skill");
    window.update(|_, cx| chat.update(cx, |view, cx| view.send_text(cx)));
    settle(&mut window);
    window.update(|_, cx| assert!(chat.read(cx).tools.unknown_slash.is_none()));
    assert_eq!(
        ops_matching(&calls, "session.send"),
        [json!({"id": "claude:s1", "text": "/fresh-skill"})]
    );
    let _ = fs::remove_dir_all(root_dir);
}

#[gpui::test]
fn a_failed_or_timed_out_commands_read_is_not_cached_as_empty(cx: &mut TestAppContext) {
    let attempt = Arc::new(Mutex::new(0u32));
    let seen = attempt.clone();
    let (chat, mut window, calls) = open_with(cx, fixture_root(), move |op, args| {
        if op == "session.commands" {
            let mut n = seen.lock().unwrap();
            *n += 1;
            if *n == 1 {
                return Err(ClientError::Timeout);
            }
            return Ok(agy_commands(
                args["id"].as_str().unwrap_or_default(),
                &["goal"],
            ));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    type_slash(&chat, &mut window, "/");
    assert!(row_names(&chat, &mut window).is_empty());
    type_slash(&chat, &mut window, "/");
    assert_eq!(row_names(&chat, &mut window), ["goal"]);
    assert_eq!(ops_matching(&calls, "session.commands").len(), 2);
}

#[gpui::test]
fn codex_slash_popup_does_not_offer_chrome_or_chrome_off(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open_with(cx, fixture_root(), |op, args| {
        if op == "session.commands" {
            return Ok(json!({
                "id": args["id"],
                "tool": "codex",
                "commands": [
                    {"name": "review", "description": "Review", "argumentHint": null, "source": "built_in", "available": true, "route": "terminal"}
                ]
            }));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "codex:s1", Tool::Codex);
    type_slash(&chat, &mut window, "/chr");
    assert!(row_names(&chat, &mut window).is_empty());
    type_slash(&chat, &mut window, "/chrome o");
    assert!(row_names(&chat, &mut window).is_empty());
}

#[gpui::test]
fn antigravity_hand_off_channel_hands_over_commands_even_when_list_is_loaded(
    cx: &mut TestAppContext,
) {
    let (chat, mut window, calls) = open_with(cx, fixture_root(), |op, args| {
        if op == "session.commands" {
            return Ok(agy_commands(
                args["id"].as_str().unwrap_or_default(),
                &["plan"],
            ));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            view.tools.agy_channel = APP.to_owned();
        })
    });
    type_slash(&chat, &mut window, "/");
    assert_eq!(row_names(&chat, &mut window), ["plan"]);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.put_draft("agy:s1", "/goal ship it".to_owned(), cx);
            view.send_text(cx);
        })
    });
    settle(&mut window);
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert!(view.tools.unknown_slash.is_none());
        assert!(view.tools.agy_note.is_some() || view.tools.error.is_some());
    });
    assert!(ops_matching(&calls, "session.send").is_empty());
    assert!(ops_matching(&calls, "session.command").is_empty());
}

#[gpui::test]
fn antigravity_command_goes_through_session_send_in_order_with_messages(cx: &mut TestAppContext) {
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    let first = Arc::new(Mutex::new(true));
    let first_flag = first.clone();
    let order: Arc<Mutex<Vec<String>>> = Arc::default();
    let recorded = order.clone();
    let (chat, mut window, calls) = open_with(cx, fixture_root(), move |op, args| {
        if op == "session.commands" {
            return Ok(agy_commands(
                args["id"].as_str().unwrap_or_default(),
                &["goal"],
            ));
        }
        if op == "session.command" || op == "session.send" {
            let text = args
                .get("command")
                .or_else(|| args.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let hold = {
                let mut f = first_flag.lock().unwrap();
                let was = *f;
                *f = false;
                was
            };
            if hold {
                let _ = gate_rx.lock().unwrap().recv_timeout(Duration::from_secs(2));
            }
            recorded.lock().unwrap().push(text);
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    type_slash(&chat, &mut window, "/");
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.put_draft("agy:s1", "/goal ship".to_owned(), cx);
            view.send_text(cx);
            view.put_draft("agy:s1", "follow up".to_owned(), cx);
            view.send_text(cx);
        })
    });
    let _ = gate_tx.send(());
    settle(&mut window);
    assert_eq!(
        order.lock().unwrap().as_slice(),
        ["/goal ship", "follow up"]
    );
    assert!(ops_matching(&calls, "session.command").is_empty());
    assert_eq!(
        ops_matching(&calls, "session.send"),
        [
            json!({"id": "agy:s1", "text": "/goal ship"}),
            json!({"id": "agy:s1", "text": "follow up"})
        ]
    );
}

#[gpui::test]
fn antigravity_command_failure_keeps_both_command_and_newly_typed_text(cx: &mut TestAppContext) {
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    let (chat, mut window, _) = open_with(cx, fixture_root(), move |op, args| {
        if op == "session.commands" {
            return Ok(agy_commands(
                args["id"].as_str().unwrap_or_default(),
                &["goal"],
            ));
        }
        if op == "session.command" || op == "session.send" {
            let _ = gate_rx.lock().unwrap().recv_timeout(Duration::from_secs(2));
            return Err(ClientError::Api(ApiError::new(
                ErrorCode::Failed,
                "send failed",
            )));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    type_slash(&chat, &mut window, "/");
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.put_draft("agy:s1", "/goal ship".to_owned(), cx);
            view.send_text(cx);
            view.put_draft("agy:s1", "new draft".to_owned(), cx);
        })
    });
    let _ = gate_tx.send(());
    settle(&mut window);
    window.update(|_, cx| {
        let box_text = chat.read(cx).tools.editor.read(cx).text().to_owned();
        assert!(box_text.contains("/goal ship"), "{box_text:?}");
        assert!(box_text.contains("new draft"), "{box_text:?}");
    });
}

#[gpui::test]
fn streaming_antigravity_does_not_fetch_commands_without_slash(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open_with(cx, fixture_root(), |op, args| {
        if op == "session.commands" {
            return Ok(agy_commands(
                args["id"].as_str().unwrap_or_default(),
                &["goal"],
            ));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    for tick in 1..=5u64 {
        window.update(|_, cx| {
            chat.update(cx, |view, cx| {
                view.tools
                    .live
                    .agy_changes
                    .insert("agy:s1".to_owned(), tick);
                view.sync_tools(cx);
            })
        });
        settle(&mut window);
    }
    assert!(
        ops_matching(&calls, "session.commands").is_empty(),
        "calls: {:?}",
        ops_matching(&calls, "session.commands")
    );
}

#[gpui::test]
fn at_most_one_commands_request_in_flight_per_session_and_late_answer_is_used(
    cx: &mut TestAppContext,
) {
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    let (chat, mut window, calls) = open_with(cx, fixture_root(), move |op, args| {
        if op == "session.commands" {
            let _ = gate_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
            return Ok(agy_commands(
                args["id"].as_str().unwrap_or_default(),
                &["goal"],
            ));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.put_draft("agy:s1", "/".to_owned(), cx);
            view.slash_typed("/", cx);
            view.tools.live.agy_changes.insert("agy:s1".to_owned(), 1);
            view.refresh_slash_commands("agy:s1", cx);
            view.tools.live.agy_changes.insert("agy:s1".to_owned(), 2);
            view.refresh_slash_commands("agy:s1", cx);
        })
    });
    let _ = gate_tx.send(());
    settle(&mut window);
    assert_eq!(ops_matching(&calls, "session.commands").len(), 1);
    assert_eq!(row_names(&chat, &mut window), ["goal"]);
}

#[gpui::test]
fn a_late_answer_after_folder_change_is_dropped(cx: &mut TestAppContext) {
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    let (chat, mut window, _) = open_with(cx, fixture_root(), move |op, args| {
        if op == "session.commands" {
            let _ = gate_rx.lock().unwrap().recv_timeout(Duration::from_secs(2));
            return Ok(agy_commands(
                args["id"].as_str().unwrap_or_default(),
                &["stale"],
            ));
        }
        Ok(json!({}))
    });
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.put_draft("agy:s1", "/".to_owned(), cx);
            view.slash_typed("/", cx);
            if let Some(s) = view.sessions.iter_mut().find(|s| s.agent.id == "agy:s1") {
                s.agent.cwd = "/tmp/other-project".to_owned();
            }
        })
    });
    let _ = gate_tx.send(());
    settle(&mut window);
    assert!(row_names(&chat, &mut window).is_empty());
}
