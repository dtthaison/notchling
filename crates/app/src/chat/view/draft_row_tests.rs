#![cfg(unix)]

use std::path::Path;
use std::sync::Arc;

use gpui::{App, AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_local_api::ClientError;
use notchling_locale as t;
use serde_json::{json, Value};

use super::super::ChatView;
use crate::actions::{Actions, Transport};
use crate::chat::data::{DataRoot, Session};
use crate::chat::sidebar::SidebarRow;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

const FOLDER: &str = "/work/api";

struct Fake(String);

impl Transport for Fake {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        match args.get("id").and_then(Value::as_str) {
            Some(id) => Ok(json!({"id": id})),
            None => Ok(json!({"id": self.0})),
        }
    }
}

fn open(cx: &mut TestAppContext, real: &str) -> (Entity<ChatView>, VisualTestContext) {
    let actions = Arc::new(Actions::over(Box::new(Fake(real.to_owned()))));
    actions.refresh();
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            let source = Arc::new(SessionSource::attached());
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    window.run_until_parked();
    (chat, window.clone())
}

fn rows(
    chat: &Entity<ChatView>,
    window: &mut VisualTestContext,
) -> (Vec<SidebarRow>, Option<String>) {
    window.update(|_, cx| {
        let cx: &App = cx;
        let model = super::super::sidebar::model(chat.read(cx), cx);
        let rows = model.sections.into_iter().flat_map(|s| s.rows).collect();
        (rows, model.selected)
    })
}

fn count(rows: &[SidebarRow], id: &str) -> usize {
    rows.iter().filter(|r| r.id == id).count()
}

fn refresh(
    chat: &Entity<ChatView>,
    window: &mut VisualTestContext,
    asked: Option<String>,
    rows: impl IntoIterator<Item = Session>,
) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut loader = crate::chat::loader::Loader::new(view.root.clone());
            let mut loaded = loader.load(None, crate::chat::view::now_ms());
            loaded.sessions.extend(rows);
            view.apply(asked, loader, loaded, cx);
        })
    });
}

fn started_row(
    chat: &Entity<ChatView>,
    window: &mut VisualTestContext,
    draft: &str,
    id: &str,
) -> Session {
    let mut row = window.update(|_, cx| {
        chat.read(cx)
            .sessions
            .iter()
            .find(|s| s.agent.id == draft)
            .cloned()
            .expect("the draft row")
    });
    row.agent.id = id.to_owned();
    row
}

fn select(chat: &Entity<ChatView>, window: &mut VisualTestContext, id: &str) {
    window.update(|_, cx| chat.update(cx, |view, cx| view.select(id, cx)));
    window.run_until_parked();
}

#[gpui::test]
fn a_draft_has_a_sidebar_row_until_its_session_starts(cx: &mut TestAppContext) {
    for (provider, real) in [("codex", "codex:019a-new"), ("antigravity", "agy:new-1")] {
        let (chat, mut window) = open(cx, real);
        let other = rows(&chat, &mut window).0[0].id.clone();
        let draft = window.update(|_, cx| {
            chat.update(cx, |view, cx| {
                view.open_draft(provider, FOLDER, None, cx);
                view.selected.clone().expect("the draft is selected")
            })
        });
        let (shown, selected) = rows(&chat, &mut window);
        assert_eq!(
            shown[0].id, draft,
            "{provider}: the draft row is at the top"
        );
        assert_eq!(shown[0].name, "api", "{provider}");
        assert_eq!(
            shown[0].status_line,
            t::chat::sheet_draft_not_started(),
            "{provider}"
        );
        assert_eq!(selected.as_deref(), Some(draft.as_str()), "{provider}");

        select(&chat, &mut window, &other);
        refresh(&chat, &mut window, Some(other.clone()), None);
        let (shown, selected) = rows(&chat, &mut window);
        assert_ne!(selected.as_deref(), Some(draft.as_str()), "{provider}");
        assert_eq!(
            shown[0].id, draft,
            "{provider}: the draft stays when another row is picked"
        );
        assert_eq!(count(&shown, &draft), 1, "{provider}");

        select(&chat, &mut window, &draft);
        refresh(&chat, &mut window, Some(draft.clone()), None);
        let (shown, selected) = rows(&chat, &mut window);
        assert_eq!(selected.as_deref(), Some(draft.as_str()), "{provider}");
        assert_eq!(count(&shown, &draft), 1, "{provider}");

        window.update(|_, cx| {
            chat.update(cx, |view, cx| {
                view.tools
                    .editor
                    .update(cx, |editor, cx| editor.set_text("first message", cx));
                view.send_text(cx);
            })
        });
        window.run_until_parked();
        refresh(&chat, &mut window, Some(draft.clone()), None);
        let (shown, _) = rows(&chat, &mut window);
        assert_eq!(
            count(&shown, &draft),
            1,
            "{provider}: waiting for the session"
        );
        assert_eq!(count(&shown, real), 0, "{provider}");

        let started = started_row(&chat, &mut window, &draft, real);
        refresh(&chat, &mut window, Some(draft.clone()), Some(started));
        let (shown, selected) = rows(&chat, &mut window);
        assert_eq!(
            count(&shown, &draft),
            0,
            "{provider}: the draft row is replaced"
        );
        assert_eq!(count(&shown, real), 1, "{provider}");
        assert_eq!(selected.as_deref(), Some(real), "{provider}");
    }
}

#[gpui::test]
fn closing_a_draft_row_removes_it(cx: &mut TestAppContext) {
    let (chat, mut window) = open(cx, "codex:019a-new");
    let other = rows(&chat, &mut window).0[0].id.clone();
    let draft = window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            view.open_draft("codex", FOLDER, None, cx);
            view.selected.clone().expect("the draft is selected")
        })
    });
    select(&chat, &mut window, &other);
    window.update(|_, cx| chat.update(cx, |view, cx| view.close_rows(vec![draft.clone()], cx)));
    refresh(&chat, &mut window, Some(other.clone()), None);
    let (shown, _) = rows(&chat, &mut window);
    assert_eq!(count(&shown, &draft), 0);
}
