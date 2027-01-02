use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use gpui::{
    px, size, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
    VisualTestContext,
};
use notchling_local_api::{ops, ApiError, ClientError, ErrorCode};
use serde_json::{json, Value};

use super::ChecksView;
use crate::actions::{Actions, Transport};

const APP: &str = "work/app";
const OTHER: &str = "work/other";

#[derive(Default)]
struct Daemon {
    plan: Value,
    answers: VecDeque<Result<Value, ApiError>>,
    calls: Vec<(String, Value)>,
    slow_reads: usize,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Daemon>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Daemon> {
        self.0.lock().unwrap()
    }

    fn sent(&self, op: &str) -> Vec<Value> {
        let daemon = self.lock();
        let calls = daemon.calls.iter().filter(|(called, _)| called == op);
        calls.map(|(_, args)| args.clone()).collect()
    }

    fn undone(&self) -> Vec<Value> {
        self.sent(ops::CHECKS_SETUP_UNDO_APPLY)
    }

    fn reads(&self) -> usize {
        self.sent(ops::CHECKS_SETUP_UNDO_PLAN).len()
    }

    fn will(&self, next: Value, answer: Result<Value, ApiError>) {
        let mut daemon = self.lock();
        daemon.answers.push_back(answer);
        daemon.calls.clear();
        daemon.plan["next"] = next;
    }
}

impl Transport for Shared {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        let mut daemon = self.lock();
        daemon.calls.push((op.to_owned(), args.clone()));
        if op == ops::CHECKS_SETUP_UNDO_PLAN && daemon.slow_reads > 0 {
            daemon.slow_reads -= 1;
            return Err(ClientError::Timeout);
        }
        match op {
            ops::CHECKS_SCORECARD => {
                let text = include_str!("fixtures/scorecard.json");
                let card: Value = serde_json::from_str(text).unwrap();
                let of = |project: &str| {
                    let mut card = card.clone();
                    card["project"] = json!(project);
                    card
                };
                Ok(json!({"scorecards": [of(APP), of(OTHER)]}))
            }
            ops::CHECKS_SETUP_UNDO_PLAN if args["path"] == APP => Ok(daemon.plan.clone()),
            ops::CHECKS_SETUP_UNDO_PLAN => Ok(nothing()),
            ops::CHECKS_SETUP_UNDO_APPLY => {
                daemon.plan = daemon.plan["next"].take();
                let answer = daemon.answers.pop_front().expect("an answer");
                answer.map_err(ClientError::Api)
            }
            ops::DAEMON_STATUS => Ok(json!({"acting": false})),
            _ => Ok(json!({})),
        }
    }
}

fn plan(hash: &str) -> Value {
    json!({"project": APP, "canUndo": true, "setup": "s1", "plan": hash,
        "goesBack": [{"text": "Goes back: the file"}], "stays": []})
}

fn nothing() -> Value {
    json!({"canUndo": false, "reason": "nothing", "message": "nothing"})
}

struct Live<'a> {
    daemon: Shared,
    view: Entity<ChecksView>,
    cx: &'a mut VisualTestContext,
}

fn live(cx: &mut TestAppContext, first: Value) -> Live<'_> {
    live_slow(cx, first, 0)
}

fn live_slow(cx: &mut TestAppContext, first: Value, slow_reads: usize) -> Live<'_> {
    let daemon = Shared::default();
    daemon.lock().plan = first;
    daemon.lock().slow_reads = slow_reads;
    let actions = Arc::new(Actions::over(Box::new(daemon.clone())));
    let (view, cx) = cx.add_window_view(|_, cx| ChecksView::live(actions, cx));
    cx.simulate_resize(size(px(620.0), px(3000.0)));
    let mut live = Live { daemon, view, cx };
    live.settle();
    live
}

impl Live<'_> {
    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| window.draw(cx).clear());
    }

    fn offers(&mut self) -> bool {
        self.view.read_with(self.cx, |view, _| view.undo.can_open())
    }

    fn asks(&mut self) -> bool {
        self.view
            .read_with(self.cx, |view, _| view.undo.shows_plan())
    }

    fn click(&mut self, name: &'static str) {
        let bounds = self.cx.debug_bounds(name).expect(name);
        self.cx.simulate_click(bounds.center(), Modifiers::none());
        self.settle();
    }

    fn click_twice_second(&mut self, name: &'static str) {
        let position = self.cx.debug_bounds(name).expect(name).center();
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        self.cx.simulate_event(MouseDownEvent {
            position,
            button,
            modifiers,
            click_count: 2,
            first_mouse: false,
        });
        self.cx.simulate_event(MouseUpEvent {
            position,
            button,
            modifiers,
            click_count: 2,
        });
        self.settle();
    }

    fn choose(&mut self, project: &str) {
        self.view.update(self.cx, |view, cx| {
            view.model.choose(project);
            view.load_sets(cx);
        });
        self.settle();
    }

    fn failed(&mut self) -> usize {
        self.view
            .read_with(self.cx, |view, _| view.undo.said().failed.len())
    }
}

#[gpui::test]
fn the_plan_is_read_when_the_page_opens_or_the_project_changes(cx: &mut TestAppContext) {
    let mut live = live(cx, plan("h1"));
    assert!(live.cx.debug_bounds("checks-undo").is_some());
    for _ in 0..3 {
        live.settle();
    }
    assert_eq!(live.daemon.reads(), 1, "a draw reads the plan");
    live.choose(OTHER);
    assert!(!live.offers(), "nothing to undo there");
    assert_eq!(live.daemon.reads(), 2);
}

#[gpui::test]
fn one_press_alone_sends_nothing(cx: &mut TestAppContext) {
    let mut live = live(cx, plan("h1"));
    live.click("checks-undo");
    assert!(live.asks() && !live.offers());
    assert!(live.daemon.undone().is_empty(), "one press alone");
    live.click("checks-undo-cancel");
    assert!(live.offers() && !live.asks());
    assert!(live.daemon.undone().is_empty());

    live.daemon
        .will(nothing(), Ok(json!({"done": true, "wentBack": []})));
    live.click("checks-undo");
    live.click("checks-undo-yes");
    let sent = json!({"path": APP, "setup": "s1", "plan": "h1"});
    assert_eq!(live.daemon.undone(), [sent]);
    assert!(!live.offers() && !live.asks());
}

#[gpui::test]
fn a_plan_that_changed_comes_back_open_and_waits(cx: &mut TestAppContext) {
    let mut live = live(cx, plan("h1"));
    let changed = ApiError::bad_request("changed").with_reason("changed");
    live.daemon.will(plan("h2"), Err(changed));
    live.click("checks-undo");
    live.click("checks-undo-yes");
    assert_eq!(live.daemon.undone().len(), 1, "it went on by itself");
    assert!(live.asks(), "the new plan is hidden");
    live.daemon.will(nothing(), Ok(json!({"done": true})));
    live.click("checks-undo-yes");
    assert_eq!(live.daemon.undone()[0]["plan"], "h2");
}

#[gpui::test]
fn a_failed_part_offers_another_try_with_two_presses(cx: &mut TestAppContext) {
    let mut live = live(cx, plan("h1"));
    let failed = ApiError::new(ErrorCode::Failed, "some of it")
        .with_reason("undo_failed")
        .with_field("failed", json!([{"text": "the hook (locked)"}]));
    live.daemon.will(plan("h2"), Err(failed));
    live.click("checks-undo");
    live.click("checks-undo-yes");
    assert_eq!(live.failed(), 1);
    live.daemon.will(nothing(), Ok(json!({"done": true})));
    live.click("checks-undo");
    assert!(live.daemon.undone().is_empty(), "one press alone");
    live.click("checks-undo-yes");
    assert_eq!(live.daemon.undone()[0]["plan"], "h2");
    assert_eq!(live.failed(), 0);
}

#[gpui::test]
fn a_plan_that_could_not_be_read_offers_to_read_again(cx: &mut TestAppContext) {
    let mut live = live_slow(cx, plan("h1"), 2);
    assert!(live.cx.debug_bounds("checks-undo").is_none());
    assert_eq!(live.daemon.reads(), 1);
    live.click("checks-undo-read");
    assert_eq!(live.daemon.reads(), 2);
    assert!(!live.offers(), "it was slow again");
    live.click("checks-undo-read");
    assert_eq!(live.daemon.reads(), 3);
    assert!(live.offers() && !live.asks());
    let unread = |view: &ChecksView, _: &_| view.undo.unread().map(str::to_owned);
    assert_eq!(live.view.read_with(live.cx, unread), None);
}

#[gpui::test]
fn the_second_click_of_a_double_click_confirms_nothing(cx: &mut TestAppContext) {
    let mut live = live(cx, plan("h1"));
    let changed = ApiError::bad_request("changed").with_reason("changed");
    live.daemon.will(plan("h2"), Err(changed));
    live.click("checks-undo");
    live.click("checks-undo-yes");
    assert!(live.asks(), "the new plan is hidden");
    live.daemon.will(nothing(), Ok(json!({"done": true})));
    live.click_twice_second("checks-undo-yes");
    assert!(live.daemon.undone().is_empty(), "nobody read that plan");
    assert!(live.asks());
    live.click("checks-undo-yes");
    assert_eq!(live.daemon.undone()[0]["plan"], "h2");
}
