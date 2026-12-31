use std::path::Path;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui::{px, size, TestAppContext};
use notchling_engine::sessions::AgentGroup;
use notchling_local_api::ClientError;
use serde_json::{json, Value};

use super::super::ChatView;
use crate::acting::Acting;
use crate::actions::{Actions, Transport};
use crate::chat::data::DataRoot;
use crate::chat::loader::Loader;
use crate::chat::outgoing::Outgoing;
use crate::chat::prompts::Preview;
use crate::chat::send_gate::Job;
use crate::mac::shell::AppActions;
use crate::session_source::SessionSource;

fn allow_acting(cx: &mut TestAppContext) {
    let actions = Arc::new(Actions::fixed(Acting::On));
    cx.update(|cx| cx.set_global(AppActions(actions)));
}

const SUGGESTION: &str = "send me the steps to create the app";

fn open(cx: &mut TestAppContext) -> gpui::Entity<ChatView> {
    let (chat, _window) = cx.add_window_view(move |window, cx| {
        let root = DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
        let mut loader = Loader::new(root.clone());
        let loaded = loader.load(None, super::super::now_ms());
        let mut view = ChatView::new(root, window, cx);
        view.apply(None, loader, loaded, cx);
        view.loading = false;
        notchling_kit::ui::set_parts(cx, true);
        view
    });
    chat
}

fn with_suggestion(view: &mut ChatView) -> String {
    with_suggestion_text(view, SUGGESTION)
}

fn with_suggestion_text(view: &mut ChatView, text: &str) -> String {
    let id = view.selected.clone().expect("a selected session");
    for session in view.sessions.iter_mut().filter(|s| s.agent.id == id) {
        session.agent.suggested_reply = Some(text.to_owned());
        session.agent.group = AgentGroup::Completed;
        session.agent.blocker = None;
    }
    view.prompt.shown = None;
    let mut conversation = (*view.conversation).clone();
    conversation.queued.clear();
    view.conversation = std::sync::Arc::new(conversation);
    id
}

fn shown(view: &ChatView) -> Option<String> {
    view.shown_suggestion(true).map(str::to_owned)
}

#[gpui::test]
fn the_suggestion_shows_for_an_idle_session_with_an_empty_box(cx: &mut TestAppContext) {
    let chat = open(cx);
    chat.update(cx, |view, _| {
        with_suggestion(view);
        assert_eq!(shown(view).as_deref(), Some(SUGGESTION));
        assert_eq!(view.shown_suggestion(false), None);
    });
}

#[gpui::test]
fn the_suggestion_hides_while_a_message_is_sending_or_waiting(cx: &mut TestAppContext) {
    let chat = open(cx);
    chat.update(cx, |view, _| {
        let id = with_suggestion(view);
        assert!(shown(view).is_some());

        let ticket = view.tools.gate.start(&id, Job::Reply);
        assert_eq!(shown(view), None, "sending");
        view.tools.gate.end(ticket);
        assert!(shown(view).is_some());

        let starting =
            crate::chat::view::first_turn::Starting::new("first", &serde_json::Value::Null);
        view.tools.starting.insert(id.clone(), starting);
        assert_eq!(shown(view), None, "starting");
        view.tools.starting.remove(&id);
        assert!(shown(view).is_some());

        let outgoing = Outgoing::new("hello", &view.conversation, super::super::now_ms());
        view.tools
            .outgoing
            .entry(id.clone())
            .or_default()
            .push(outgoing);
        assert_eq!(shown(view), None, "outgoing");
        view.tools.outgoing.remove(&id);
        assert!(shown(view).is_some());

        let mut conversation = (*view.conversation).clone();
        conversation.queued = vec!["next".into()];
        view.conversation = std::sync::Arc::new(conversation);
        assert_eq!(shown(view), None, "queued");
    });
}

#[gpui::test]
fn tab_puts_the_suggestion_in_the_box_and_typing_hides_it(cx: &mut TestAppContext) {
    let chat = open(cx);
    chat.update(cx, |view, cx| {
        let id = with_suggestion(view);
        assert!(view.take_suggestion_when(true, cx));
        assert_eq!(view.tools.draft(&id), SUGGESTION);
        assert_eq!(view.tools.editor.read(cx).text(), SUGGESTION);
        assert_eq!(shown(view), None);
        assert!(!view.take_suggestion_when(true, cx));
        assert_eq!(view.tools.draft(&id), SUGGESTION);
    });
}

#[gpui::test]
fn tab_does_nothing_while_a_message_is_sending(cx: &mut TestAppContext) {
    let chat = open(cx);
    chat.update(cx, |view, cx| {
        let id = with_suggestion(view);
        view.tools.gate.start(&id, Job::Reply);
        assert!(!view.take_suggestion_when(true, cx));
        assert_eq!(view.tools.draft(&id), "");
    });
}

#[gpui::test]
fn a_long_suggestion_never_makes_the_box_taller(cx: &mut TestAppContext) {
    allow_acting(cx);
    let measure = |cx: &mut TestAppContext, suggestion: Option<String>| {
        let (chat, window) = cx.add_window_view(move |window, cx| {
            let root =
                DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
            let mut loader = Loader::new(root.clone());
            let loaded = loader.load(None, super::super::now_ms());
            let mut view = ChatView::new(root, window, cx);
            view.apply(None, loader, loaded, cx);
            view.loading = false;
            notchling_kit::ui::set_parts(cx, true);
            view
        });
        if let Some(text) = suggestion {
            window.update(|_, cx| {
                chat.update(cx, |view, _| {
                    with_suggestion_text(view, &text);
                });
            });
        }
        window.simulate_resize(size(px(1000.0), px(700.0)));
        window.update(|window, cx| window.draw(cx).clear());
        window
            .debug_bounds("chat-reply-card")
            .expect("the reply card")
            .size
            .height
    };
    let none = measure(cx, Some(" ".into()));
    let long = measure(cx, Some("send me the steps to create the app ".repeat(12)));
    let short = measure(cx, Some("next".into()));
    assert_eq!(none, short);
    assert_eq!(none, long);
}

#[gpui::test]
fn the_suggestion_hides_while_a_question_or_permission_card_is_up(cx: &mut TestAppContext) {
    let chat = open(cx);
    chat.update(cx, |view, _| {
        with_suggestion(view);
        assert!(shown(view).is_some());
        view.prompt.apply_preview(Preview::Question);
        assert_eq!(shown(view), None);
        view.prompt.apply_preview(Preview::Permission);
        assert_eq!(shown(view), None);
    });
}

#[gpui::test]
fn a_blocked_row_that_asked_in_text_still_shows_the_suggestion(cx: &mut TestAppContext) {
    let chat = open(cx);
    chat.update(cx, |view, _| {
        let id = with_suggestion(view);
        for session in view.sessions.iter_mut().filter(|s| s.agent.id == id) {
            session.agent.group = AgentGroup::NeedsInput;
        }
        assert_eq!(shown(view).as_deref(), Some(SUGGESTION));
    });
}

#[gpui::test]
fn a_restarting_daemon_leaves_the_text_in_the_box(cx: &mut TestAppContext) {
    let actions = Arc::new(Actions::fixed(Acting::Restarting));
    cx.update(|cx| cx.set_global(AppActions(actions)));
    let chat = open(cx);
    chat.update(cx, |view, cx| {
        let id = with_suggestion(view);
        view.put_draft(&id, "keep these words".to_owned(), cx);
        view.send_text(cx);
        assert_eq!(view.tools.draft(&id), "keep these words");
        assert_eq!(view.tools.editor.read(cx).text(), "keep these words");
        assert!(!view.sending_here());
    });
}

#[derive(Default)]
struct AnswersOnce(AtomicBool);

impl Transport for AnswersOnce {
    fn call(&self, _: &str, _: Value) -> Result<Value, ClientError> {
        match self.0.swap(true, Ordering::SeqCst) {
            true => Err(ClientError::Timeout),
            false => Ok(json!({"acting": true})),
        }
    }
}

#[gpui::test]
fn a_slow_daemon_keeps_the_box_on_and_the_line_says_so(cx: &mut TestAppContext) {
    let actions = Arc::new(Actions::over(Box::new(AnswersOnce::default())));
    actions.refresh();
    let asked = actions.clone();
    cx.update(|cx| cx.set_global(AppActions(asked)));
    let chat = open(cx);
    chat.update(cx, |view, cx| {
        with_suggestion(view);
        view.source = Arc::new(SessionSource::attached());
        let session = view.selected_session().cloned().expect("a session");
        let slow = "Notchling is slow to answer…";
        for calls in 0..5 {
            let control = view.control_for(&session, cx);
            assert!(control.enabled, "after {calls} slow calls");
            let said = view.slow_note(control, cx);
            assert_eq!(said, (calls >= 3).then_some(slow));
            view.tick(cx);
            assert_eq!(view.acting_shown, (Acting::On, calls >= 3));
            actions.refresh();
        }
    });
}
