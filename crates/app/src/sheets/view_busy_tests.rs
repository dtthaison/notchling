use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_local_api::ClientError;
use serde_json::{json, Value};

use super::new_session::Stage;
use super::renders::{acting, new_session, Shown};
use super::view::{Acts, NewSessionView, OpenAccountsAgent};
use crate::acting::Acting;
use crate::actions::{Actions, Transport};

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

struct Asked(Arc<Mutex<Vec<Value>>>);

impl Transport for Asked {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op != notchling_local_api::ops::AGENT_ENDPOINT_TEST {
            return Ok(json!({"acting": true}));
        }
        let endpoint = json!({"name": args["name"], "models": [args["model"], "deepseek-chat"]});
        self.0.lock().unwrap().push(args);
        Ok(json!({"endpoint": endpoint, "probe": {"ok": true, "reachable": true}}))
    }
}

#[gpui::test]
fn a_typed_model_is_asked_for_and_picked(cx: &mut TestAppContext) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let window = cx.add_empty_window();
    let actions = Actions::over(Box::new(Asked(asked.clone())));
    assert_eq!(actions.refresh(), Acting::On);
    let view = window.update(|_, cx| {
        let acts = Acts {
            actions: Arc::new(actions),
            sessions: None,
        };
        cx.new(|cx| NewSessionView::new(new_session(Shown::NewSessionAgent), acts, None, cx))
    });
    window.run_until_parked();
    let field = window.update(|_, cx| view.read(cx).find_model.clone());
    window.update(|_, cx| field.update(cx, |e, cx| e.insert("free-model", cx)));
    window.run_until_parked();
    window.update(|_, cx| {
        assert_eq!(view.read(cx).model.agent.field.typed, "free-model");
        view.update(cx, |view, cx| view.check_model(cx));
    });
    window.executor().allow_parking();
    window.run_until_parked();
    assert_eq!(asked.lock().unwrap()[0]["model"], "free-model");
    window.update(|_, cx| {
        let model = &view.read(cx).model;
        assert_eq!(model.agent_model(), Some("free-model"));
        assert_eq!(field.read(cx).text(), "");
    });
}
