#![cfg(unix)]

use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_local_api::{ApiError, ClientError, ErrorCode};
use notchling_locale as t;
use serde_json::{json, Value};

use super::tool;
use super::ChatView;
use crate::accounts::menu::Place;
use crate::accounts::model::{CLAUDE_CODE, CODEX};
use crate::accounts::store::{Accounts, Snapshot};
use crate::accounts::wire::{
    ClaudeAccount, ClaudeList, CodexLaneAccount, Provider, ProviderAccount, ProviderList,
};
use crate::actions::{Actions, Transport};
use crate::chat::data::{DataRoot, Session, Tool};
use crate::chat::sidebar::RowAccount;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;
use crate::tools::live::SessionAccount;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;
type Handler = Arc<dyn Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync>;

struct Fake {
    calls: Calls,
    handle: Handler,
}

impl Transport for Fake {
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

fn report(fetched: f64, five_hour_used: f64) -> UsageReport {
    UsageReport {
        fetched,
        groups: vec![Group {
            name: Some("Codex".into()),
            bars: vec![Bar {
                label: "5h".into(),
                kind: BarKind::Session,
                percent: five_hour_used,
                resets_at: None,
                projected: false,
            }],
        }],
    }
}

fn snapshot(supported: bool, count: usize) -> Snapshot {
    let mut accounts = vec![
        CodexLaneAccount {
            id: "raw-1".into(),
            opaque_id: Some("acct-1111111111111111".into()),
            label: "m***@e***.com".into(),
            organization: Some("personal".into()),
            active: true,
            signed_in: Some(true),
            limits: Some(report(10.0, 20.0)),
            sessions: 1,
        },
        CodexLaneAccount {
            id: "raw-2".into(),
            opaque_id: Some("acct-2222222222222222".into()),
            label: "s***@e***.com".into(),
            organization: Some("personal".into()),
            active: false,
            signed_in: Some(true),
            limits: Some(report(20.0, 55.0)),
            sessions: 0,
        },
    ];
    accounts.truncate(count);
    Snapshot {
        attached: true,
        claude: ClaudeList {
            logins: Default::default(),
            on: true,
            active: Some("c1".into()),
            accounts: vec![ClaudeAccount {
                id: "c1".into(),
                email: "claude@example.com".into(),
                ..ClaudeAccount::default()
            }],
        },
        providers: ProviderList {
            accounts_on: true,
            providers: vec![Provider {
                id: CODEX.into(),
                active_id: Some("raw-1".into()),
                accounts: vec![
                    ProviderAccount {
                        id: "raw-1".into(),
                        email: "main@example.com".into(),
                        plan: Some("Plus".into()),
                        ..ProviderAccount::default()
                    },
                    ProviderAccount {
                        id: "raw-2".into(),
                        email: "spare@example.com".into(),
                        plan: Some("Pro".into()),
                        ..ProviderAccount::default()
                    },
                ],
                ..Provider::default()
            }],
            syncing: false,
        },
        codex_lanes_supported: supported,
        codex_accounts: accounts,
        ..Snapshot::default()
    }
}

fn session(id: &str, tool: Tool, group: AgentGroup) -> Session {
    Session {
        agent: Agent {
            id: id.into(),
            name: "task".into(),
            project: "api".into(),
            cwd: "api".into(),
            group,
            label: match group {
                AgentGroup::Working => "Working".into(),
                _ => "Idle".into(),
            },
            detail: None,
            since_ms: 1,
            target: AgentTarget::Resume {
                session_id: "s1".into(),
                cwd: "api".into(),
            },
            suggested_reply: None,
            transcript_path: None,
            host: "Codex".into(),
            headless: false,
            config_dir: None,
            command: None,
            resume_session_id: None,
            at_prompt: false,
            node: None,
            worktree_path: None,
            blocker: None,
        },
        tool,
        transcript: None,
    }
}

fn open(
    cx: &mut TestAppContext,
    snap: Snapshot,
    handle: impl Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync + 'static,
) -> (Entity<ChatView>, VisualTestContext, Calls) {
    let calls: Calls = Arc::default();
    let actions = Arc::new(Actions::over(Box::new(Fake {
        calls: calls.clone(),
        handle: Arc::new(handle),
    })));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let source = Arc::new(SessionSource::attached());
    let root = DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        let entity = cx.new(|cx| ChatView::with_source(root, source, window, cx));
        entity.update(cx, |view, _| {
            view.accounts = Arc::new(Accounts::fixed(snap));
        });
        entity
    });
    let mut window = window.clone();
    settle(&mut window);
    calls.lock().unwrap().clear();
    (chat, window, calls)
}

fn row_account(view: &ChatView, id: &str) -> Option<(String, bool)> {
    let at = view.sessions.iter().position(|s| s.agent.id == id);
    view.row_accounts()
        .swap_remove(at.expect("the session's row"))
}

fn settle(window: &mut VisualTestContext) {
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
}

fn pick(chat: &Entity<ChatView>, window: &mut VisualTestContext, s: Session) {
    let id = s.agent.id.clone();
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.sessions = vec![s];
            view.selected = Some(id);
            cx.notify();
        });
    });
    settle(window);
}

#[gpui::test]
fn click_opens_menu_when_supported_and_sheet_when_unsupported_or_single(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, snapshot(true, 2), |_, _| Ok(json!({})));
    pick(
        &chat,
        &mut window,
        session("codex:s1", Tool::Codex, AgentGroup::Completed),
    );
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let s = view.selected_session().unwrap();
            assert_eq!(
                tool::adapter(s).account(view, s).unwrap().text,
                "main@example.com"
            );
            let adapter = tool::adapter(s);
            adapter.account_click(view, cx);
            assert!(view.account_menu);
            assert_eq!(adapter.account_provider(), Some(CODEX));
        });
    });

    let (chat, mut window, _) = open(cx, snapshot(false, 2), |_, _| Ok(json!({})));
    pick(
        &chat,
        &mut window,
        session("codex:s1", Tool::Codex, AgentGroup::Completed),
    );
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let s = view.selected_session().unwrap();
            tool::adapter(s).account_click(view, cx);
            assert!(!view.account_menu);
            assert!(view.sheet.is_some());
        });
    });

    let (chat, mut window, _) = open(cx, snapshot(true, 1), |_, _| Ok(json!({})));
    pick(
        &chat,
        &mut window,
        session("codex:s1", Tool::Codex, AgentGroup::Completed),
    );
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let s = view.selected_session().unwrap();
            tool::adapter(s).account_click(view, cx);
            assert!(!view.account_menu);
            assert!(view.sheet.is_some());
        });
    });
}

#[gpui::test]
fn moving_keeps_old_text_ignores_second_click_and_updates_immediately(cx: &mut TestAppContext) {
    let (gate_tx, gate_rx) = channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    let tx_holder: Arc<Mutex<Option<Sender<()>>>> = Arc::new(Mutex::new(Some(gate_tx)));
    let (chat, mut window, calls) = open(cx, snapshot(true, 2), move |op, args| {
        assert_eq!(op, "session.move");
        let _ = gate_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
        Ok(json!({
            "id": args["id"],
            "session": "s1",
            "account": {"id": "acct-2222222222222222", "label": "s***@e***.com"},
            "followingActive": false
        }))
    });
    pick(
        &chat,
        &mut window,
        session("codex:s1", Tool::Codex, AgentGroup::Completed),
    );
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let target = view.menu().unwrap().targets[2].clone();
            view.move_to(target.clone(), cx);
            let s = view.selected_session().unwrap();
            assert_eq!(
                tool::adapter(s).account(view, s).unwrap().text,
                "main@example.com"
            );
            assert!(view.tools.moving_account.contains("codex:s1"));
            tool::adapter(s).account_click(view, cx);
            assert!(!view.account_menu);
            view.move_to(target, cx);
        });
    });
    tx_holder.lock().unwrap().take().unwrap().send(()).unwrap();
    settle(&mut window);

    assert_eq!(calls.lock().unwrap().len(), 1);
    assert_eq!(
        calls.lock().unwrap()[0].1,
        json!({"id": "codex:s1", "tool": "codex", "account": "acct-2222222222222222"})
    );
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert!(!view.tools.moving_account.contains("codex:s1"));
        let s = view.selected_session().unwrap();
        assert_eq!(
            tool::adapter(s).account(view, s).unwrap().text,
            "spare@example.com"
        );
        assert_eq!(
            tool::adapter(s).limits(view, s).unwrap().fetched,
            Some(20.0)
        );
        assert_eq!(
            row_account(view, "codex:s1"),
            Some(("spare@example.com".into(), true))
        );
    });
}

#[gpui::test]
fn refused_move_shows_daemon_message_and_keeps_old_account(cx: &mut TestAppContext) {
    let reason = "That Codex account is in another organization than this session.";
    let (chat, mut window, _) = open(cx, snapshot(true, 2), move |_, _| {
        Err(ClientError::Api(
            ApiError::new(ErrorCode::Forbidden, reason).with_reason("other_organization"),
        ))
    });
    pick(
        &chat,
        &mut window,
        session("codex:s1", Tool::Codex, AgentGroup::Completed),
    );
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let target = view.menu().unwrap().targets[2].clone();
            view.move_to(target, cx);
        });
    });
    settle(&mut window);
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.tools.error.as_deref(), Some(reason));
        let s = view.selected_session().unwrap();
        assert_eq!(
            tool::adapter(s).account(view, s).unwrap().text,
            "main@example.com"
        );
    });
}

#[gpui::test]
fn running_turn_disables_rows_and_remote_session_is_unchanged(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, snapshot(true, 2), |_, _| Ok(json!({})));
    pick(
        &chat,
        &mut window,
        session("codex:s1", Tool::Codex, AgentGroup::Working),
    );
    window.update(|_, cx| {
        let view = chat.read(cx);
        let menu = view.menu().unwrap();
        assert_eq!(
            menu.target_disabled(0),
            Some(t::chat::codex_move_wait_turn())
        );
        assert_eq!(
            menu.target_disabled(2),
            Some(t::chat::codex_move_wait_turn())
        );
    });

    pick(
        &chat,
        &mut window,
        session(
            "0123456789abcdef/codex:s1",
            Tool::Codex,
            AgentGroup::Completed,
        ),
    );
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert!(view.menu().is_none());
        let s = view.selected_session().unwrap();
        assert_eq!(s.tool, Tool::Codex);
    });
}

#[gpui::test]
fn claude_menu_and_provider_remain_unchanged(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, snapshot(true, 2), |_, _| Ok(json!({})));
    let mut claude = session("job-1", Tool::Claude, AgentGroup::Completed);
    claude.agent.target = AgentTarget::Job("job-1".into());
    claude.agent.transcript_path = Some("job-1.jsonl".into());
    pick(&chat, &mut window, claude);
    window.update(|_, cx| {
        let view = chat.read(cx);
        let s = view.selected_session().unwrap();
        assert_eq!(tool::adapter(s).account_provider(), Some(CLAUDE_CODE));
        let menu = view.menu().unwrap();
        assert_eq!(menu.label, "claude@example.com");
        assert!(menu.details.is_empty());
        assert!(menu.disabled.is_empty());
        assert_eq!(menu.targets[0].place, Place::Main);
    });
}

#[gpui::test]
fn live_account_overlay_sets_button_and_sidebar_before_reload(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, snapshot(true, 2), |_, _| Ok(json!({})));
    pick(
        &chat,
        &mut window,
        session("codex:s1", Tool::Codex, AgentGroup::Completed),
    );
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            view.source.set_session_account(
                "codex:s1",
                Some(SessionAccount {
                    id: "acct-2222222222222222".into(),
                    label: "s***@e***.com".into(),
                }),
                0,
            );
            view.take_live();
            let s = view.selected_session().unwrap();
            assert_eq!(
                tool::adapter(s).account(view, s).unwrap().text,
                "spare@example.com"
            );
            assert_eq!(
                row_account(view, "codex:s1"),
                Some(("spare@example.com".into(), true))
            );
        });
    });
}

#[gpui::test]
fn a_draft_menu_opens_before_first_send_and_locks_after(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, snapshot(true, 2), |_, _| Ok(json!({})));
    pick(
        &chat,
        &mut window,
        session("codex-new:7", Tool::Codex, AgentGroup::Completed),
    );
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let s = view.selected_session().unwrap();
            assert_eq!(s.agent.id, "codex-new:7");
            let adapter = tool::adapter(s);
            assert_eq!(adapter.account(view, s).unwrap().text, "main@example.com");
            assert!(view.menu().is_some());
            adapter.account_click(view, cx);
            assert!(view.account_menu);
            view.account_menu = false;
            view.first_message_sent("codex-new:7", "hi");
            assert!(view.menu().is_none());
            adapter.account_click(view, cx);
            assert!(!view.account_menu);
            assert!(view.sheet.is_some());
        });
    });
}

#[gpui::test]
fn the_sidebar_as_drawn_marks_a_session_on_another_account(cx: &mut TestAppContext) {
    let (chat, mut window, _) = open(cx, snapshot(true, 2), |_, _| Ok(json!({})));
    pick(
        &chat,
        &mut window,
        session("codex:s1", Tool::Codex, AgentGroup::Working),
    );
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let drawn = super::sidebar::model(view, cx).accounts;
            assert_eq!(
                drawn,
                vec![Some(RowAccount {
                    text: "main@example.com".into(),
                    lane: false,
                })]
            );
            view.source.set_session_account(
                "codex:s1",
                Some(SessionAccount {
                    id: "acct-2222222222222222".into(),
                    label: "s***@e***.com".into(),
                }),
                0,
            );
            view.take_live();
            let drawn = super::sidebar::model(view, cx).accounts;
            assert_eq!(
                drawn,
                vec![Some(RowAccount {
                    text: "spare@example.com".into(),
                    lane: true,
                })]
            );
        });
    });
}

#[path = "codex_account_review_tests.rs"]
mod review;

#[path = "codex_draft_account_tests.rs"]
mod draft;
