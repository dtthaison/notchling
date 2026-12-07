use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};

use super::new_session::Stage;
use super::renders::{acting, new_session, Shown};
use super::view::{Acts, NewSessionView, OpenAccountsAgent};
use crate::actions::Actions;

fn open(cx: &mut TestAppContext) -> (Entity<NewSessionView>, &mut VisualTestContext) {
    let window = cx.add_empty_window();
    let view = window.update(|_, cx| {
        let acts = Acts {
            actions: Arc::new(Actions::fixed(acting(Shown::NewSessionAgent))),
            sessions: None,
        };
        cx.new(|cx| NewSessionView::new(new_session(Shown::NewSessionAgent), acts, None, cx))
    });
    window.run_until_parked();
    (view, window)
}

#[gpui::test]
fn add_endpoint_and_choose_folder_do_nothing_while_starting(cx: &mut TestAppContext) {
    let (view, window) = open(cx);
    let opened = Rc::new(Cell::new(0));
    let seen = opened.clone();
    window.update(|_, cx| {
        cx.subscribe(&view, move |_, _: &OpenAccountsAgent, _| {
            seen.set(seen.get() + 1)
        })
        .detach();
        view.update(cx, |view, cx| {
            view.model.stage = Stage::Starting;
            view.add_endpoint(cx);
            assert!(!view.choose_folder(cx));
        });
    });
    window.run_until_parked();
    assert_eq!(opened.get(), 0);
    window.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.model.stage = Stage::Choosing;
            view.add_endpoint(cx);
        });
    });
    window.run_until_parked();
    assert_eq!(opened.get(), 1);
}

#[gpui::test]
fn typing_while_starting_is_put_back(cx: &mut TestAppContext) {
    let (view, window) = open(cx);
    let (path, text) = window.update(|_, cx| {
        let view = view.read(cx);
        (view.path.clone(), view.text.clone())
    });
    window.update(|_, cx| {
        path.update(cx, |e, cx| e.insert("/sent", cx));
        text.update(cx, |e, cx| e.insert("sent", cx));
    });
    window.run_until_parked();
    window.update(|_, cx| view.update(cx, |v, _| v.model.stage = Stage::Starting));
    window.update(|_, cx| {
        path.update(cx, |e, cx| e.insert("/typed", cx));
        text.update(cx, |e, cx| e.insert("typed", cx));
    });
    window.run_until_parked();
    window.update(|_, cx| {
        let view = view.read(cx);
        assert_eq!(view.model.target.path, "/sent");
        assert_eq!(view.model.target.text, "sent");
        assert_eq!(path.read(cx).text(), "/sent");
        assert_eq!(text.read(cx).text(), "sent");
    });
}
