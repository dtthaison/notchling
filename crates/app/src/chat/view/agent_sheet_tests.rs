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
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.show_started_agent("notchling:abc", "/work/api", cx);
            assert_eq!(drafts(view).len(), 1);
            assert_eq!(view.selected.as_deref(), Some(drafts(view)[0].as_str()));
        })
    });
    for _ in 0..4 {
        reload(&chat, window);
    }
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert!(drafts(view).is_empty(), "{:?}", drafts(view));
        assert!(view.new_drafts.is_empty());
        assert!(view.pending_session.is_none());
        let selected = view.selected.as_deref().unwrap_or_default();
        assert!(!selected.starts_with(NOTCHLING_DRAFT_PREFIX), "{selected}");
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
            view.pending_session = Some(PendingSession::new(
                SessionRef {
                    tool: SessionTool::Claude,
                    session_id: real.clone(),
                },
                crate::chat::view::now_ms(),
            ));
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
