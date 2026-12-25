use std::path::Path;
use std::sync::Arc;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};

use super::super::ChatView;
use crate::accounts::renders::{snapshot, Shown};
use crate::accounts::store::Accounts;
use crate::chat::data::{DataRoot, Tool};
use crate::chat::sidebar::PendingSession;
use crate::search::wire::SessionRef;
use crate::sheets::view::{Dismiss, NewSessionView};
use crate::tools::requests::NOTCHLING_DRAFT_PREFIX;
use notchling_engine::search::SessionTool;

fn open(cx: &mut TestAppContext) -> (Entity<ChatView>, &mut VisualTestContext) {
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            let mut view = ChatView::new(DataRoot::fixture(&fixture), window, cx);
            view.accounts = Arc::new(Accounts::fixed(snapshot(Shown::Agent)));
            view
        })
    });
    window.run_until_parked();
    (chat, window)
}

fn drafts(view: &ChatView) -> Vec<String> {
    view.sessions
        .iter()
        .map(|s| s.agent.id.clone())
        .filter(|id| id.starts_with(NOTCHLING_DRAFT_PREFIX))
        .collect()
}

fn point_at(view: &mut ChatView, i: usize, session: &str) {
    view.pending_agents[i].pending = PendingSession::new(
        SessionRef {
            tool: SessionTool::Claude,
            session_id: session.to_owned(),
        },
        crate::chat::view::now_ms(),
    );
}

fn expire(view: &mut ChatView, i: usize) {
    let target = view.pending_agents[i].pending.target.clone();
    view.pending_agents[i].pending = PendingSession::for_target(target, 0);
}

fn fixture_session(view: &ChatView) -> String {
    view.sessions
        .iter()
        .find(|s| s.tool == Tool::Claude)
        .and_then(|s| s.agent.session_id())
        .expect("a fixture session")
}

fn stale_load(view: &mut ChatView, asked: Option<String>, cx: &mut gpui::Context<ChatView>) {
    let mut loader = crate::chat::loader::Loader::new(view.root.clone());
    let loaded = loader.load(None, crate::chat::view::now_ms());
    view.apply(asked, loader, loaded, cx);
}

fn reload(chat: &Entity<ChatView>, window: &mut VisualTestContext) {
    window.update(|_, cx| chat.update(cx, |view, cx| view.reload_now(cx)));
    window.run_until_parked();
}

fn endpoint_shown(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> Option<String> {
    window.update(|_, cx| {
        let view = chat.read(cx);
        let sheet = view.sheet.as_ref()?;
        let entity = sheet.view.clone().downcast::<NewSessionView>().ok()?;
        let model = &entity.read(cx).model;
        Some(model.accounts[model.account?].title.clone())
    })
}

#[gpui::test]
fn the_draft_row_clears_when_the_real_row_never_arrives(cx: &mut TestAppContext) {
    let (chat, window) = open(cx);
    let other = window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let other = view.selected.clone().expect("a selection");
            view.show_started_agent("notchling:abc", "/work/api", cx);
            assert_eq!(drafts(view).len(), 1);
            assert_eq!(view.selected.as_deref(), Some(drafts(view)[0].as_str()));
            other
        })
    });
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.select(&other, cx);
            expire(view, 0);
        })
    });
    for _ in 0..2 {
        reload(&chat, window);
    }
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert!(drafts(view).is_empty(), "{:?}", drafts(view));
        assert!(view.new_drafts.is_empty());
        assert!(view.pending_agents.is_empty());
        assert_eq!(view.selected.as_deref(), Some(other.as_str()));
        assert!(view.selected_session().is_some());
    });
}

#[gpui::test]
fn the_real_row_replaces_the_draft_without_a_second_row(cx: &mut TestAppContext) {
    let (chat, window) = open(cx);
    let real = window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let real = view
                .sessions
                .iter()
                .find(|s| s.tool == Tool::Claude)
                .and_then(|s| s.agent.session_id())
                .expect("a fixture session");
            view.show_started_agent("notchling:abc", "/work/api", cx);
            point_at(view, 0, &real);
            real
        })
    });
    reload(&chat, window);
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert!(drafts(view).is_empty(), "{:?}", drafts(view));
        assert!(view.new_drafts.is_empty());
        let selected = view.selected_session().expect("a selection");
        assert_eq!(selected.agent.session_id().as_deref(), Some(real.as_str()));
    });
}

#[gpui::test]
fn the_last_endpoint_asked_for_wins_when_the_answers_come_in_the_wrong_order(
    cx: &mut TestAppContext,
) {
    let (chat, window) = open(cx);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let first = view.begin_new_session();
            let second = view.begin_new_session();
            view.finish_new_session(second, Some("workstation".to_owned()), cx);
            view.finish_new_session(first, Some("deepseek".to_owned()), cx);
        })
    });
    assert_eq!(
        endpoint_shown(&chat, window).as_deref(),
        Some("workstation")
    );
}

#[gpui::test]
fn a_late_answer_does_not_reopen_a_sheet_that_was_closed(cx: &mut TestAppContext) {
    let (chat, window) = open(cx);
    let late = window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let shown = view.begin_new_session();
            view.finish_new_session(shown, Some("deepseek".to_owned()), cx);
            view.begin_new_session()
        })
    });
    let entity = window.update(|_, cx| {
        chat.read(cx)
            .sheet
            .as_ref()
            .and_then(|s| s.view.clone().downcast::<NewSessionView>().ok())
            .expect("the sheet")
    });
    window.update(|_, cx| entity.update(cx, |_, cx| cx.emit(Dismiss)));
    window.run_until_parked();
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            assert!(view.sheet.is_none());
            view.finish_new_session(late, Some("deepseek".to_owned()), cx);
            assert!(view.sheet.is_none());
        })
    });
}

#[gpui::test]
fn a_second_agent_start_does_not_cancel_the_first_one(cx: &mut TestAppContext) {
    let (chat, window) = open(cx);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.show_started_agent("notchling:a", "/work/a", cx);
            view.show_started_agent("notchling:b", "/work/b", cx);
            assert_eq!(drafts(view).len(), 2);
            assert_eq!(view.pending_agents.len(), 2);
            let real = fixture_session(view);
            point_at(view, 0, &real);
        })
    });
    reload(&chat, window);
    window.update(|_, cx| {
        let view = chat.read(cx);
        let left = drafts(view);
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(view.pending_agents.len(), 1);
        assert_eq!(view.pending_agents[0].draft, left[0]);
        assert_eq!(view.selected.as_deref(), Some(left[0].as_str()));
    });
}

#[gpui::test]
fn an_unrelated_show_session_does_not_settle_an_agent_draft(cx: &mut TestAppContext) {
    let (chat, window) = open(cx);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.show_started_agent("notchling:a", "/work/a", cx);
            view.show_session(
                SessionRef {
                    tool: SessionTool::Claude,
                    session_id: "never-there".to_owned(),
                },
                None,
                cx,
            );
            let draft = view.selected.clone();
            for _ in 0..3 {
                stale_load(view, draft.clone(), cx);
            }
            assert!(view.pending_session.is_none());
            assert_eq!(view.pending_agents.len(), 1);
            assert_eq!(drafts(view).len(), 1);
        })
    });
}

#[gpui::test]
fn loads_that_started_before_the_draft_do_not_drop_it(cx: &mut TestAppContext) {
    let (chat, window) = open(cx);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let before = view.selected.clone();
            view.show_started_agent("notchling:a", "/work/a", cx);
            let draft = drafts(view)[0].clone();
            for _ in 0..4 {
                stale_load(view, before.clone(), cx);
            }
            assert_eq!(drafts(view), vec![draft.clone()]);
            assert_eq!(view.selected.as_deref(), Some(draft.as_str()));
        })
    });
}

#[gpui::test]
fn a_fast_second_load_does_not_drop_the_draft_before_it_expires(cx: &mut TestAppContext) {
    let (chat, window) = open(cx);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.show_started_agent("notchling:a", "/work/a", cx);
        })
    });
    for _ in 0..4 {
        reload(&chat, window);
    }
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(drafts(view).len(), 1);
        assert_eq!(view.selected.as_deref(), Some(drafts(view)[0].as_str()));
    });
}

#[gpui::test]
fn a_draft_that_expires_on_a_stale_load_leaves_no_dangling_selection(cx: &mut TestAppContext) {
    let (chat, window) = open(cx);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let before = view.selected.clone().expect("a selection");
            view.show_started_agent("notchling:a", "/work/a", cx);
            let draft = view.selected.clone();
            expire(view, 0);
            stale_load(view, Some(before.clone()), cx);
            assert_eq!(view.selected, draft);
            assert!(view.selected_session().is_some());
            view.select(&before, cx);
            stale_load(view, draft, cx);
            assert!(drafts(view).is_empty());
            assert!(view.new_drafts.is_empty());
            assert_eq!(view.selected, Some(before));
            assert!(view.selected_session().is_some());
        })
    });
}

#[gpui::test]
fn escape_on_the_accounts_sheet_cancels_a_pending_new_session(cx: &mut TestAppContext) {
    let (chat, window) = open(cx);
    let token = window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.open_accounts_sheet(None, cx);
            assert!(view.sheet.is_some());
            view.begin_new_session()
        })
    });
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            assert!(view.sheet.is_none());
            view.finish_new_session(token, Some("deepseek".to_owned()), cx);
            assert!(view.sheet.is_none());
        })
    });
}

fn open_with_agent_session<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    id: &str,
) -> (
    Entity<ChatView>,
    &'a mut VisualTestContext,
    crate::testutil::Scratch,
) {
    let scratch = crate::testutil::Scratch::new(name);
    scratch.write(
        &format!("notchling/agent/sessions/2026/12/07/{id}.jsonl"),
        &format!(
            "{{\"v\":1,\"ts\":1,\"t\":\"meta\",\"id\":\"{id}\",\"cwd\":\"/work/api\",\"endpoint\":\"qwen-gpu\",\"model\":\"m\",\"mode\":\"ask\"}}\n"
        ),
    );
    let window = cx.add_empty_window();
    let root = DataRoot::fixture(scratch.path());
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let mut view = ChatView::new(root, window, cx);
            view.accounts = Arc::new(Accounts::fixed(snapshot(Shown::Agent)));
            view
        })
    });
    window.run_until_parked();
    (chat, window, scratch)
}

#[gpui::test]
fn a_started_agent_session_replaces_its_draft_with_the_real_id(cx: &mut TestAppContext) {
    let id = "5a8288cc-7814-4b75-aedc-e5d7f1df2725";
    let (chat, window, _scratch) = open_with_agent_session(cx, "chat-agent-adopt", id);
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.show_started_agent(&format!("notchling:{id}"), "/work/api", cx);
            assert_eq!(drafts(view).len(), 1);
        })
    });
    reload(&chat, window);
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert!(drafts(view).is_empty(), "{:?}", drafts(view));
        assert_eq!(
            view.selected.as_deref(),
            Some(format!("notchling:{id}").as_str())
        );
        assert!(view.pending_agents.is_empty());
    });
}
