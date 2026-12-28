#![cfg(unix)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_engine::control::slash::SlashCommand;
use notchling_local_api::{ApiError, ClientError, ErrorCode};
use notchling_locale as t;
use serde_json::{json, Value};

use super::super::ChatView;
use crate::actions::{Actions, Transport};
use crate::chat::composer::Add;
use crate::chat::data::{DataRoot, Session, Tool};
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

enum Reply {
    Ok(Value),
    Err(ErrorCode, &'static str, Option<Value>),
}

impl Reply {
    fn into_result(self) -> Result<Value, ClientError> {
        match self {
            Reply::Ok(value) => Ok(value),
            Reply::Err(code, message, data) => {
                let mut err = ApiError::new(code, message);
                if let Some(data) = data {
                    err.data = Some(data);
                }
                Err(ClientError::Api(err))
            }
        }
    }

    fn copy(&self) -> Result<Value, ClientError> {
        match self {
            Reply::Ok(value) => Ok(value.clone()),
            Reply::Err(code, message, data) => {
                Reply::Err(*code, message, data.clone()).into_result()
            }
        }
    }
}

type Replies = Arc<Mutex<Vec<(String, Reply)>>>;

struct Scripted {
    calls: Calls,
    replies: Replies,
    commands_error: Option<fn() -> ClientError>,
}

impl Transport for Scripted {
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
        if op == "session.commands" {
            if let Some(make) = self.commands_error {
                return Err(make());
            }
            let id = args["id"].as_str().unwrap_or_default();
            if let Some((_, reply)) = self
                .replies
                .lock()
                .unwrap()
                .iter()
                .find(|(for_id, _)| for_id == id)
            {
                return reply.copy();
            }
            return Ok(json!({"id": id, "tool": "unknown", "commands": []}));
        }
        Ok(json!({}))
    }
}

fn open(
    cx: &mut TestAppContext,
    replies: Vec<(String, Reply)>,
    commands_error: Option<fn() -> ClientError>,
) -> (Entity<ChatView>, VisualTestContext, Calls) {
    let calls: Calls = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Scripted {
        calls: calls.clone(),
        replies: Arc::new(Mutex::new(replies)),
        commands_error,
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let source = Arc::new(SessionSource::attached());
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    calls.lock().unwrap().clear();
    (chat, window, calls)
}

fn settle(window: &mut VisualTestContext) {
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
}

fn add_and_select(chat: &Entity<ChatView>, window: &mut VisualTestContext, id: &str, tool: Tool) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut agent = view.selected_session().unwrap().agent.clone();
            agent.id = id.to_owned();
            agent.node = None;
            agent.config_dir = None;
            view.sessions.push(Session {
                agent,
                tool,
                transcript: None,
            });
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

fn codex_reply(id: &str) -> Value {
    json!({
        "id": id,
        "tool": "codex",
        "commands": [
            {"name": "review", "description": "review my current changes", "argumentHint": null, "source": "built_in", "available": true, "route": "terminal"},
            {"name": "model", "description": "choose model", "argumentHint": null, "source": "built_in", "available": true, "route": "app", "action": "model_picker"},
            {"name": "new", "description": "start a new chat", "argumentHint": null, "source": "built_in", "available": true, "route": "app", "action": "new_session"},
            {"name": "delete", "description": "delete this session", "argumentHint": null, "source": "built_in", "available": true, "route": "app", "action": "delete_session"},
            {"name": "quit", "description": "exit Codex", "argumentHint": null, "source": "built_in", "available": true, "route": "app", "action": "nothing"}
        ]
    })
}

fn agy_reply(id: &str) -> Value {
    json!({
        "id": id,
        "tool": "antigravity",
        "commands": [
            {"name": "goal", "description": "Run until done.", "argumentHint": null, "source": "session", "available": true, "route": "message"},
            {"name": "plan", "description": "Plan the change.", "argumentHint": "[task]", "source": "session", "available": true, "route": "message"}
        ]
    })
}

fn notchling_reply(id: &str, compact_available: bool) -> Value {
    json!({
        "id": id,
        "tool": "notchling",
        "commands": [
            {"name": "compact", "description": "Summarize earlier messages", "argumentHint": "[focus]", "source": "built_in", "available": compact_available, "route": "compact"},
            {"name": "model", "description": "Show or change the model", "argumentHint": "[name]", "source": "built_in", "available": true, "route": "option", "option": "model"},
            {"name": "mode", "description": "Show or change the mode", "argumentHint": "[name]", "source": "built_in", "available": true, "route": "option", "option": "mode"},
            {"name": "effort", "description": "Show or change the effort", "argumentHint": "[level]", "source": "built_in", "available": true, "route": "option", "option": "effort"},
            {"name": "todos", "description": "The plan the model is following", "argumentHint": null, "source": "built_in", "available": true, "route": "terminal"}
        ]
    })
}

#[gpui::test]
fn codex_lists_commands_from_the_daemon_and_filters_them(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(
        cx,
        vec![("codex:s1".into(), Reply::Ok(codex_reply("codex:s1")))],
        None,
    );
    add_and_select(&chat, &mut window, "codex:s1", Tool::Codex);
    type_slash(&chat, &mut window, "/");
    let names = row_names(&chat, &mut window);
    assert!(names.contains(&"review".to_owned()), "{names:?}");
    assert!(names.contains(&"model".to_owned()), "{names:?}");
    type_slash(&chat, &mut window, "/re");
    assert_eq!(row_names(&chat, &mut window), ["review"]);
}

#[gpui::test]
fn antigravity_lists_commands_from_the_daemon_and_sends_message_route_via_command_op(
    cx: &mut TestAppContext,
) {
    let (chat, mut window, calls) = open(
        cx,
        vec![("agy:s1".into(), Reply::Ok(agy_reply("agy:s1")))],
        None,
    );
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    type_slash(&chat, &mut window, "/");
    assert_eq!(row_names(&chat, &mut window), ["goal", "plan"]);
    let goal = SlashCommand {
        name: "goal".into(),
        description: "Run until done.".into(),
        argument_hint: None,
    };
    window.update(|_, cx| chat.update(cx, |view, cx| view.pick_slash(&goal, cx)));
    settle(&mut window);
    window.update(|_, cx| {
        assert_eq!(chat.read(cx).tools.editor.read(cx).text(), "/goal ");
        chat.update(cx, |view, cx| view.send_text(cx));
    });
    settle(&mut window);
    let ran: Vec<Value> = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| op == "session.send")
        .map(|(_, args)| args.clone())
        .collect();
    assert_eq!(ran, [json!({"id": "agy:s1", "text": "/goal"})]);
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|(op, _)| op != "session.command"));
}

#[gpui::test]
fn notchling_agent_lists_commands_and_handles_each_route(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(
        cx,
        vec![(
            "notchling:s1".into(),
            Reply::Ok(notchling_reply("notchling:s1", true)),
        )],
        None,
    );
    add_and_select(&chat, &mut window, "notchling:s1", Tool::Notchling);
    type_slash(&chat, &mut window, "/");
    assert_eq!(
        row_names(&chat, &mut window),
        ["compact", "model", "mode", "effort", "todos"]
    );
    let pick = |chat: &Entity<ChatView>, window: &mut VisualTestContext, name: &str| {
        let cmd = SlashCommand {
            name: name.into(),
            description: String::new(),
            argument_hint: None,
        };
        window.update(|_, cx| chat.update(cx, |view, cx| view.pick_slash(&cmd, cx)));
        settle(window);
        window.update(|_, cx| chat.read(cx).tools.command_note.clone())
    };
    assert_eq!(
        pick(&chat, &mut window, "model"),
        Some(t::chat::slash_pick_model("/model"))
    );
    assert_eq!(
        pick(&chat, &mut window, "todos"),
        Some(t::chat::slash_terminal(
            "/todos",
            t::chat::tool_notchling_agent()
        ))
    );
    assert_eq!(pick(&chat, &mut window, "compact"), None);
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|(op, _)| op != "session.command"));
}

#[gpui::test]
fn picking_a_terminal_or_app_command_in_codex_explains_it_before_sending(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(
        cx,
        vec![("codex:s1".into(), Reply::Ok(codex_reply("codex:s1")))],
        None,
    );
    add_and_select(&chat, &mut window, "codex:s1", Tool::Codex);
    type_slash(&chat, &mut window, "/");
    let pick = |name: &str, window: &mut VisualTestContext| {
        let cmd = SlashCommand {
            name: name.into(),
            description: String::new(),
            argument_hint: None,
        };
        window.update(|_, cx| chat.update(cx, |view, cx| view.pick_slash(&cmd, cx)));
        settle(window);
        window.update(|_, cx| chat.read(cx).tools.command_note.clone())
    };
    assert_eq!(
        pick("review", &mut window),
        Some(t::chat::slash_terminal("/review", t::chat::tool_codex()))
    );
    assert_eq!(
        pick("model", &mut window),
        Some(t::chat::slash_model_picker("/model"))
    );
    assert_eq!(
        pick("new", &mut window),
        Some(t::chat::slash_new_session("/new"))
    );
    assert_eq!(
        pick("delete", &mut window),
        Some(t::chat::slash_delete("/delete"))
    );
    assert_eq!(
        pick("quit", &mut window),
        Some(t::chat::slash_nothing("/quit"))
    );
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|(op, _)| op != "session.command"));
}

#[gpui::test]
fn plus_slash_opens_the_list_for_codex(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(
        cx,
        vec![("codex:s1".into(), Reply::Ok(codex_reply("codex:s1")))],
        None,
    );
    add_and_select(&chat, &mut window, "codex:s1", Tool::Codex);
    window.update(|window, cx| chat.update(cx, |view, cx| view.pick_add(Add::Slash, window, cx)));
    settle(&mut window);
    window.update(|_, cx| assert_eq!(chat.read(cx).tools.editor.read(cx).text(), "/"));
    assert!(!row_names(&chat, &mut window).is_empty());
}

#[gpui::test]
fn an_unknown_command_is_held_for_antigravity_once_loaded(cx: &mut TestAppContext) {
    let (chat, mut window, calls) = open(
        cx,
        vec![("agy:s1".into(), Reply::Ok(agy_reply("agy:s1")))],
        None,
    );
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    type_slash(&chat, &mut window, "/approve c123");
    window.update(|_, cx| chat.update(cx, |view, cx| view.send_text(cx)));
    settle(&mut window);
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(
            view.tools.unknown_slash,
            Some(("agy:s1".to_owned(), "approve".to_owned(), false))
        );
    });
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|(op, _)| op != "session.send"));
}

#[gpui::test]
fn an_old_daemon_without_session_commands_shows_no_list_and_no_error(cx: &mut TestAppContext) {
    fn old_daemon() -> ClientError {
        ClientError::Api(ApiError::new(ErrorCode::UnknownOp, "unknown op"))
    }
    let (chat, mut window, _) = open(cx, Vec::new(), Some(old_daemon));
    add_and_select(&chat, &mut window, "codex:s1", Tool::Codex);
    type_slash(&chat, &mut window, "/");
    assert!(row_names(&chat, &mut window).is_empty());
    window.update(|_, cx| assert_eq!(chat.read(cx).tools.error, None));
}

#[gpui::test]
fn unavailable_compact_explains_itself_when_picked(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(
        cx,
        vec![(
            "notchling:s1".into(),
            Reply::Ok(notchling_reply("notchling:s1", false)),
        )],
        None,
    );
    add_and_select(&chat, &mut window, "notchling:s1", Tool::Notchling);
    type_slash(&chat, &mut window, "/");
    let compact = SlashCommand {
        name: "compact".into(),
        description: String::new(),
        argument_hint: None,
    };
    window.update(|_, cx| chat.update(cx, |view, cx| view.pick_slash(&compact, cx)));
    settle(&mut window);
    window.update(|_, cx| {
        assert_eq!(
            chat.read(cx).tools.command_note.as_deref(),
            Some(t::chat::slash_compact_unavailable())
        );
    });
}

#[gpui::test]
fn antigravity_not_loaded_shows_the_open_session_note_then_loads_when_updated(
    cx: &mut TestAppContext,
) {
    let replies = Arc::new(Mutex::new(vec![(
        "agy:s1".to_owned(),
        Reply::Err(
            ErrorCode::BadRequest,
            t::chat::slash_not_loaded(),
            Some(json!({"reason": "not_loaded"})),
        ),
    )]));
    let calls: Calls = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Scripted {
        calls,
        replies: replies.clone(),
        commands_error: None,
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let source = Arc::new(SessionSource::attached());
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    add_and_select(&chat, &mut window, "agy:s1", Tool::Antigravity);
    type_slash(&chat, &mut window, "/");
    window.update(|_, cx| {
        assert!(chat.read(cx).slash_not_loaded(cx));
        assert!(chat.read(cx).slash_rows(cx).is_empty());
        assert!(chat.read(cx).slash_popup_open(cx));
    });
    *replies.lock().unwrap() = vec![("agy:s1".to_owned(), Reply::Ok(agy_reply("agy:s1")))];
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.tools.live.agy_changes.insert("agy:s1".to_owned(), 1);
            view.refresh_slash_commands("agy:s1", cx);
        })
    });
    settle(&mut window);
    window.update(|_, cx| assert!(!chat.read(cx).slash_not_loaded(cx)));
    assert_eq!(row_names(&chat, &mut window), ["goal", "plan"]);
}

#[gpui::test]
fn a_late_answer_for_another_session_is_dropped(cx: &mut TestAppContext) {
    let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    struct Gated {
        rx: Arc<Mutex<std::sync::mpsc::Receiver<()>>>,
    }
    impl Transport for Gated {
        fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
            if op == "daemon.status" {
                return Ok(json!({"acting": true}));
            }
            if op == "session.commands" {
                let id = args["id"].as_str().unwrap_or_default();
                if id == "codex:first" {
                    let _ = self.rx.lock().unwrap().recv_timeout(Duration::from_secs(2));
                    return Ok(json!({
                        "id": id,
                        "tool": "codex",
                        "commands": [
                            {"name": "stale-cmd", "description": "late", "argumentHint": null, "source": "built_in", "available": true, "route": "terminal"}
                        ]
                    }));
                }
                return Ok(json!({
                    "id": id,
                    "tool": "codex",
                    "commands": [
                        {"name": "fresh-cmd", "description": "now", "argumentHint": null, "source": "built_in", "available": true, "route": "terminal"}
                    ]
                }));
            }
            Ok(json!({}))
        }
    }
    let actions = Arc::new(Actions::over(Box::new(Gated { rx: gate_rx })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let source = Arc::new(SessionSource::attached());
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let base = view.selected_session().unwrap().agent.clone();
            for id in ["codex:first", "codex:second"] {
                let mut agent = base.clone();
                agent.id = id.to_owned();
                agent.node = None;
                agent.config_dir = None;
                view.sessions.push(Session {
                    agent,
                    tool: Tool::Codex,
                    transcript: None,
                });
            }
            view.select("codex:first", cx);
            view.put_draft("codex:first", "/".to_owned(), cx);
            view.slash_typed("/", cx);
            view.select("codex:second", cx);
            view.put_draft("codex:second", "/".to_owned(), cx);
            view.slash_typed("/", cx);
        })
    });
    let _ = gate_tx.send(());
    settle(&mut window);
    let names = row_names(&chat, &mut window);
    assert!(names.contains(&"fresh-cmd".to_owned()), "{names:?}");
    assert!(!names.contains(&"stale-cmd".to_owned()), "{names:?}");
    window.update(|_, cx| {
        assert_eq!(
            chat.read(cx).slash_cache.state_for("codex:first"),
            &crate::chat::slash_menu::CommandState::Empty
        );
    });
}

#[gpui::test]
fn draft_chat_asks_by_tool_and_folder_and_reasks_when_promoted(cx: &mut TestAppContext) {
    let calls: Calls = Arc::default();
    struct DraftScript {
        calls: Calls,
    }
    impl Transport for DraftScript {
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
            if op == "session.commands" {
                if let Some(id) = args.get("id").and_then(Value::as_str) {
                    if crate::tools::requests::is_draft(id) {
                        return Err(ClientError::Api(
                            ApiError::new(ErrorCode::BadRequest, "No such session.")
                                .with_reason("no_session"),
                        ));
                    }
                    return Ok(codex_reply(id));
                }
                return match args["tool"].as_str() {
                    Some("codex") => Ok(codex_reply("")),
                    Some("notchling") => Ok(notchling_reply("", false)),
                    Some("antigravity") => Err(ClientError::Api(
                        ApiError::new(ErrorCode::BadRequest, t::chat::slash_not_loaded())
                            .with_reason("not_loaded"),
                    )),
                    _ => Err(ClientError::Api(ApiError::new(
                        ErrorCode::BadRequest,
                        "bad tool",
                    ))),
                };
            }
            Ok(json!({}))
        }
    }
    let actions = Arc::new(Actions::over(Box::new(DraftScript {
        calls: calls.clone(),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let source = Arc::new(SessionSource::attached());
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    calls.lock().unwrap().clear();

    let add_draft =
        |chat: &Entity<ChatView>, window: &mut VisualTestContext, id: &str, tool: Tool| {
            window.update(|_, cx| {
                chat.update(cx, |view, cx| {
                    let mut agent = view.selected_session().unwrap().agent.clone();
                    agent.id = id.to_owned();
                    agent.node = None;
                    agent.config_dir = None;
                    let session = Session {
                        agent,
                        tool,
                        transcript: None,
                    };
                    view.new_drafts.push(session.clone());
                    view.sessions.push(session);
                    view.select(id, cx);
                })
            });
        };

    add_draft(&chat, &mut window, "codex-new:1", Tool::Codex);
    type_slash(&chat, &mut window, "/");
    let expected_folder =
        window.update(|_, cx| chat.read(cx).selected_session().unwrap().agent.cwd.clone());
    assert!(row_names(&chat, &mut window).contains(&"review".to_owned()));
    {
        let recorded = calls.lock().unwrap();
        let cmd_calls: Vec<&Value> = recorded
            .iter()
            .filter(|(op, _)| op == "session.commands")
            .map(|(_, args)| args)
            .collect();
        assert_eq!(
            cmd_calls,
            [&json!({"tool": "codex", "folder": expected_folder})]
        );
    }

    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut agent = view.selected_session().unwrap().agent.clone();
            agent.id = "notchling-new:1".to_owned();
            agent.node = None;
            agent.config_dir = None;
            let session = Session {
                agent,
                tool: Tool::Notchling,
                transcript: None,
            };
            view.new_drafts.push(session.clone());
            view.sessions.push(session);
            view.selected = Some("notchling-new:1".to_owned());
            view.put_draft("notchling-new:1", "/".to_owned(), cx);
            view.slash_typed("/", cx);
        })
    });
    window.run_until_parked();
    assert!(row_names(&chat, &mut window).contains(&"mode".to_owned()));

    add_draft(&chat, &mut window, "agy-new:1", Tool::Antigravity);
    type_slash(&chat, &mut window, "/");
    window.update(|_, cx| {
        assert!(chat.read(cx).slash_not_loaded(cx));
        assert!(chat.read(cx).slash_popup_open(cx));
    });

    calls.lock().unwrap().clear();
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut agent = view.selected_session().unwrap().agent.clone();
            agent.id = "codex:real".to_owned();
            agent.node = None;
            agent.config_dir = None;
            view.sessions.push(Session {
                agent,
                tool: Tool::Codex,
                transcript: None,
            });
            view.select("codex-new:1", cx);
            view.put_draft("codex-new:1", "/".to_owned(), cx);
            view.rekey_draft("codex-new:1", "codex:real", cx);
            assert_eq!(
                view.slash_cache.state_for("codex-new:1"),
                &crate::chat::slash_menu::CommandState::Empty
            );
            view.follow("codex:real", cx);
        })
    });
    settle(&mut window);
    let promoted: Vec<Value> = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| op == "session.commands")
        .map(|(_, args)| args.clone())
        .collect();
    assert_eq!(promoted, [json!({"id": "codex:real"})]);
}

#[gpui::test]
fn enter_while_first_list_is_loading_waits_for_list_and_picks_first_row(cx: &mut TestAppContext) {
    let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    let calls: Calls = Arc::default();
    struct SlowCommands {
        rx: Arc<Mutex<std::sync::mpsc::Receiver<()>>>,
        calls: Calls,
    }
    impl Transport for SlowCommands {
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
            if op == "session.commands" {
                let _ = self.rx.lock().unwrap().recv_timeout(Duration::from_secs(2));
                return Ok(json!({
                    "id": args["id"],
                    "tool": "notchling",
                    "commands": [
                        {"name": "compact", "description": "Compact", "argumentHint": null, "source": "built_in", "available": true, "route": "compact"},
                        {"name": "mode", "description": "Mode", "argumentHint": null, "source": "built_in", "available": true, "route": "option", "option": "mode"}
                    ]
                }));
            }
            Ok(json!({}))
        }
    }
    let actions = Arc::new(Actions::over(Box::new(SlowCommands {
        rx: gate_rx,
        calls: calls.clone(),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let source = Arc::new(SessionSource::attached());
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    add_and_select(&chat, &mut window, "notchling:slow", Tool::Notchling);
    window.update(|window, cx| {
        chat.update(cx, |view, cx| {
            view.tools.focus.focus(window);
            view.put_draft("notchling:slow", "/comp".to_owned(), cx);
            view.slash_typed("/comp", cx);
            let event = gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
                is_held: false,
            };
            view.capture_slash_key(&event, window, cx);
            assert!(view.slash.pending_enter.is_some());
            assert_eq!(view.tools.editor.read(cx).text(), "/comp");
            assert!(view.tools.unknown_slash.is_none());
        })
    });
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|(op, _)| op != "session.send" && op != "session.command"));
    let _ = gate_tx.send(());
    settle(&mut window);
    window.update(|_, cx| {
        assert_eq!(chat.read(cx).tools.editor.read(cx).text(), "/compact ");
    });
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|(op, _)| op != "session.send" && op != "session.command"));
}

#[gpui::test]
fn codex_short_prompt_name_shows_terminal_note(cx: &mut TestAppContext) {
    let prompt_reply = json!({
        "id": "codex:s1",
        "tool": "codex",
        "commands": [
            {"name": "prompts:foo", "description": "saved prompt", "argumentHint": null, "source": "custom", "available": true, "route": "terminal"}
        ]
    });
    let (chat, mut window, calls) =
        open(cx, vec![("codex:s1".into(), Reply::Ok(prompt_reply))], None);
    add_and_select(&chat, &mut window, "codex:s1", Tool::Codex);
    type_slash(&chat, &mut window, "/");
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.put_draft("codex:s1", "/foo".to_owned(), cx);
            view.send_text(cx);
        })
    });
    settle(&mut window);
    window.update(|_, cx| {
        let note = chat.read(cx).tools.command_note.as_deref().unwrap_or("");
        assert!(note.contains("/prompts:foo"), "{note:?}");
    });
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .all(|(op, _)| op != "session.send"));
}

#[gpui::test]
fn draft_chat_on_old_daemon_shows_no_list_and_no_error(cx: &mut TestAppContext) {
    fn old_daemon() -> ClientError {
        ClientError::Api(ApiError::new(ErrorCode::UnknownOp, "unknown op"))
    }
    let (chat, mut window, _) = open(cx, Vec::new(), Some(old_daemon));
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut agent = view.selected_session().unwrap().agent.clone();
            agent.id = "codex-new:old".to_owned();
            agent.node = None;
            agent.config_dir = None;
            let session = Session {
                agent,
                tool: Tool::Codex,
                transcript: None,
            };
            view.new_drafts.push(session.clone());
            view.sessions.push(session);
            view.select("codex-new:old", cx);
        })
    });
    settle(&mut window);
    type_slash(&chat, &mut window, "/");
    assert!(row_names(&chat, &mut window).is_empty());
    window.update(|_, cx| assert_eq!(chat.read(cx).tools.error, None));
}

#[gpui::test]
fn enter_while_first_list_is_loading_falls_back_after_limit(cx: &mut TestAppContext) {
    let calls: Calls = Arc::default();
    struct SlowCommands {
        calls: Calls,
    }
    impl Transport for SlowCommands {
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
            if op == "session.commands" {
                return Ok(json!({
                    "id": args["id"],
                    "tool": "notchling",
                    "commands": [
                        {"name": "compact", "description": "Compact", "argumentHint": null, "source": "built_in", "available": true, "route": "compact"}
                    ]
                }));
            }
            Ok(json!({}))
        }
    }
    let actions = Arc::new(Actions::over(Box::new(SlowCommands {
        calls: calls.clone(),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let source = Arc::new(SessionSource::attached());
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    add_and_select(&chat, &mut window, "notchling:hang", Tool::Notchling);
    window.update(|window, cx| {
        chat.update(cx, |view, cx| {
            view.tools.focus.focus(window);
            view.put_draft("notchling:hang", "/".to_owned(), cx);
            view.slash_typed("/", cx);
            let event = gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
                is_held: false,
            };
            view.capture_slash_key(&event, window, cx);
            let generation = view.slash.pending_enter.as_ref().unwrap().generation;
            view.finish_pending_enter(generation, cx);
            assert!(view.slash.pending_enter.is_none());
        })
    });
    settle(&mut window);
    let sent: Vec<Value> = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(op, _)| op == "session.send")
        .map(|(_, args)| args.clone())
        .collect();
    assert_eq!(sent, [json!({"id": "notchling:hang", "text": "/"})]);
}
