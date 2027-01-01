use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use gpui::{
    div, prelude::*, px, size, Context, Entity, Modifiers, Render, TestAppContext,
    VisualTestContext, Window,
};
use notchling_local_api::{ops, ApiError, ClientError};
use notchling_locale as t;
use serde_json::{json, Value};

use super::{overlay, ChecksView, LessonSheet};
use crate::actions::{Actions, Transport};

const APP: &str = "work/app";
const OTHER: &str = "work/other";
const ROW: &str = "a";

#[derive(Default)]
struct Daemon {
    lessons: BTreeMap<String, Value>,
    upgrade: Value,
    unread: Option<&'static str>,
    answers: VecDeque<Result<Value, ApiError>>,
    calls: Vec<(String, Value)>,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Daemon>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Daemon> {
        self.0.lock().unwrap()
    }

    fn has(&self, project: &str, row: Value) {
        self.lock().lessons.insert(project.to_owned(), row);
    }

    fn will(&self, answer: Result<Value, ApiError>) {
        self.lock().answers.push_back(answer);
    }

    fn sent(&self, op: &str) -> Vec<Value> {
        let daemon = self.lock();
        let calls = daemon.calls.iter().filter(|(called, _)| called == op);
        calls.map(|(_, args)| args.clone()).collect()
    }

    fn lists(&self) -> usize {
        self.sent(ops::CHECKS_LESSONS_LIST).len()
    }
}

impl Transport for Shared {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        let mut daemon = self.lock();
        daemon.calls.push((op.to_owned(), args.clone()));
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
            ops::CHECKS_LESSONS_LIST => {
                if let Some(why) = daemon.unread {
                    return Err(ClientError::Api(ApiError::internal(why)));
                }
                let project = args["path"].as_str().unwrap();
                let row = daemon.lessons.get(project).cloned();
                Ok(json!({"project": project, "lessons": row.into_iter().collect::<Vec<_>>()}))
            }
            ops::CHECKS_UPGRADES_LIST => Ok(json!({ "runs": [daemon.upgrade] })),
            ops::CHECKS_LESSONS_SET | ops::CHECKS_UPGRADES_ANSWER | ops::CHECKS_SETUP_REQUEST => {
                let answer = daemon.answers.pop_front().expect("an answer");
                answer.map_err(ClientError::Api)
            }
            ops::DAEMON_STATUS => Ok(json!({"acting": true})),
            _ => Ok(json!({})),
        }
    }
}

struct Page(Entity<ChecksView>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .child(self.0.clone())
            .children(overlay(&self.0, cx).map(|sheet| sheet.top_0().left_0()))
    }
}

struct Live<'a> {
    daemon: Shared,
    view: Entity<ChecksView>,
    cx: &'a mut VisualTestContext,
}

fn row(state: &str, at: i64) -> Value {
    json!({"id": ROW, "title": "A", "why": "w", "state": state,
        "expected": {"state": state, "rev": 1, "offMs": at}})
}

fn stale() -> ApiError {
    ApiError::bad_request(t::settings::checks_lessons_changed()).with_reason("stale")
}

fn live(cx: &mut TestAppContext, first: Value) -> Live<'_> {
    let daemon = Shared::default();
    daemon.has(APP, first);
    let actions = Arc::new(Actions::over(Box::new(daemon.clone())));
    let view = cx.update(|cx| cx.new(|cx| ChecksView::live(actions, cx)));
    let page = view.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Page(page));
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

    fn shows(&mut self, name: &'static str) -> bool {
        self.cx.debug_bounds(name).is_some()
    }

    fn click(&mut self, name: &'static str) {
        let bounds = self.cx.debug_bounds(name).expect(name);
        self.cx.simulate_click(bounds.center(), Modifiers::none());
        self.settle();
    }

    fn sheet(&mut self) -> Option<Entity<LessonSheet>> {
        self.view.read_with(self.cx, |view, _| view.lesson_sheet())
    }

    fn say(&mut self, reason: &str) {
        let sheet = self.sheet().expect("a sheet");
        sheet.update(self.cx, |sheet, cx| {
            sheet
                .reason
                .update(cx, |text, cx| text.set_text(reason, cx));
        });
        self.settle();
        self.click("checks-lesson-say");
    }

    fn sheet_error(&mut self) -> Option<String> {
        let sheet = self.sheet()?;
        sheet.read_with(self.cx, |sheet, _| sheet.error.clone())
    }

    fn keeps(&mut self) -> Option<&'static str> {
        let sheet = self.sheet().expect("a sheet");
        sheet.read_with(self.cx, |sheet, _| sheet.keeps_work)
    }

    fn declinable(&mut self) -> Vec<bool> {
        self.view.read_with(self.cx, |view, _| {
            let rows = view.model.upgrades.iter();
            rows.map(|row| row.declinable).collect()
        })
    }

    fn refresh(&mut self) {
        self.view
            .clone()
            .update(self.cx, |view, cx| view.refresh(cx));
        self.settle();
    }

    fn note(&mut self) -> Option<String> {
        self.view.read_with(self.cx, |view, _| {
            let note = view.lessons.model.note_for(ROW);
            note.map(|note| note.text.clone())
        })
    }

    fn choose(&mut self, project: &str) {
        self.view.update(self.cx, |view, cx| {
            view.model.choose(project);
            view.load_sets(cx);
        });
        self.settle();
    }
}

fn with_pull<'a>(cx: &'a mut TestAppContext) -> Live<'a> {
    let mut ready = row("offered", 0);
    ready["job"] = json!("filled");
    ready["pull"] = json!(7);
    let mut live = live(cx, ready);
    live.daemon.lock().upgrade = run("filled");
    live.view
        .clone()
        .update(live.cx, |view, cx| view.load_upgrades(APP.to_owned(), cx));
    live.settle();
    live
}

fn run(state: &str) -> Value {
    let builder = json!({ "pull": 7 });
    json!({ "job": ROW, "item": "format", "state": state, "builder": builder })
}

#[gpui::test]
fn not_now_frees_the_lesson_of_a_closed_pull_request(cx: &mut TestAppContext) {
    let mut live = with_pull(cx);
    assert_eq!(live.declinable(), [true]);
    let lists = live.daemon.lists();
    let mut aside = row("offered", 0);
    aside["keptBranch"] = json!("upgrade/a");
    live.daemon.will(Ok(json!({})));
    live.daemon.has(APP, aside);
    live.daemon.lock().upgrade = run("declined");
    live.click("checks-upgrade-not-now-a");
    let sent = live.daemon.sent(ops::CHECKS_UPGRADES_ANSWER);
    assert_eq!(
        sent,
        [json!({ "path": APP, "job": ROW, "answer": "not_now" })]
    );
    assert_eq!(live.declinable(), [false], "the upgrades are read again");
    assert_eq!(live.daemon.lists(), lists + 1, "the lesson is read again");
    let notes = live.view.read_with(live.cx, |view, _| {
        view.lessons.model.row(ROW).map(|row| row.notes.clone())
    });
    let kept = t::settings::checks_lessons_kept("upgrade/a");
    assert_eq!(notes, Some(vec![kept]));
}

#[gpui::test]
fn a_refused_not_now_says_why(cx: &mut TestAppContext) {
    let mut live = with_pull(cx);
    live.daemon.will(Err(ApiError::internal("no answer")));
    live.click("checks-upgrade-not-now-a");
    let said = live
        .view
        .read_with(live.cx, |view, _| view.model.upgrade_error.clone());
    assert_eq!(said.as_deref(), Some("no answer"));
    assert_eq!(live.declinable(), [true], "it can be tried again");
}

#[gpui::test]
fn an_answer_for_the_project_left_behind_leaves_the_upgrades_of_this_one(cx: &mut TestAppContext) {
    let mut live = with_pull(cx);
    let actions = live.view.read_with(live.cx, |view, _| view.actions.clone());
    actions.unwrap().refresh();
    let presses: [fn(&mut ChecksView, &mut Context<ChecksView>); 2] = [
        |view, cx| view.put_off_upgrade(ROW.to_owned(), cx),
        |view, cx| view.start_upgrade(ROW.to_owned(), false, cx),
    ];
    for (press, answer) in presses.into_iter().zip(["not_now", "start"]) {
        for reply in [Ok(json!({})), Err(ApiError::internal("no answer"))] {
            live.choose(APP);
            live.daemon.will(reply);
            live.daemon.lock().calls.clear();
            live.view.clone().update(live.cx, |view, cx| {
                press(view, cx);
                view.model.choose(OTHER);
                view.load_sets(cx);
            });
            live.settle();
            let sent = live.daemon.sent(ops::CHECKS_UPGRADES_ANSWER);
            assert_eq!(
                (&sent[0]["path"], &sent[0]["answer"]),
                (&json!(APP), &json!(answer))
            );
            let read = live.daemon.sent(ops::CHECKS_UPGRADES_LIST);
            assert_eq!(read, [json!({ "path": OTHER })], "{answer}");
            live.view.read_with(live.cx, |view, _| {
                assert_eq!(view.model.upgrades_for.as_deref(), Some(OTHER), "{answer}");
                assert_eq!(view.model.upgrade_error, None, "{answer}");
                assert!(!view.model.upgrade_busy, "{answer}");
            });
        }
    }
}

#[gpui::test(iterations = 20)]
fn a_late_list_of_the_project_left_behind_is_dropped(cx: &mut TestAppContext) {
    let mut live = with_pull(cx);
    live.view.clone().update(live.cx, |view, cx| {
        view.load_upgrades(APP.to_owned(), cx);
        view.model.choose(OTHER);
        view.load_upgrades(OTHER.to_owned(), cx);
    });
    live.settle();
    let shown = live
        .view
        .read_with(live.cx, |view, _| view.model.upgrades_for.clone());
    assert_eq!(shown.as_deref(), Some(OTHER));
}

#[gpui::test]
fn turn_off_and_on_send_what_the_page_shows_while_sessions_is_off(cx: &mut TestAppContext) {
    let mut live = live(cx, row("offered", 0));
    live.daemon.will(Ok(json!({"id": ROW})));
    live.click("checks-lesson-off-a");
    live.say("  ");
    let needs = t::settings::checks_lessons_needs_reason();
    assert_eq!(live.sheet_error().as_deref(), Some(needs));
    assert_eq!(live.daemon.lists(), 1, "nothing was sent");
    live.daemon.has(APP, row("off", 5));
    live.say("by hand");
    let sent = live.daemon.sent(ops::CHECKS_LESSONS_SET);
    let expected = json!({"state": "offered", "rev": 1, "offMs": 0});
    assert_eq!(
        sent,
        [
            json!({"path": APP, "lesson": ROW, "on": false, "reason": "by hand",
            "expected": expected})
        ]
    );
    assert!(live.sheet().is_none());
    assert_eq!(live.daemon.lists(), 2, "read again after the answer");
    live.daemon.will(Ok(json!({"id": ROW})));
    live.click("checks-lesson-on-a");
    let sent = live.daemon.sent(ops::CHECKS_LESSONS_SET);
    assert_eq!(sent[1]["on"], true);
    assert_eq!(sent[1]["expected"]["offMs"], 5);
    assert_eq!(live.daemon.lists(), 3);
}

#[gpui::test]
fn the_sheet_says_what_happens_to_finished_work(cx: &mut TestAppContext) {
    let mut ready = row("offered", 0);
    ready["job"] = json!("filled");
    let mut live = live(cx, ready.clone());
    live.click("checks-lesson-off-a");
    assert!(live.shows("checks-lesson-sheet-ready"));
    live.click("checks-lesson-close");
    ready["pull"] = json!(7);
    live.daemon.has(APP, ready.clone());
    live.refresh();
    live.click("checks-lesson-off-a");
    assert_eq!(live.keeps(), None, "its pull request is open");
    live.click("checks-lesson-close");
    ready["pull"] = json!(null);
    ready["carried"] = json!(true);
    live.daemon.has(APP, ready);
    live.refresh();
    live.click("checks-lesson-off-a");
    let carried = t::settings::checks_lessons_sheet_carried();
    assert_eq!(live.keeps(), Some(carried));
    assert!(live.shows("checks-lesson-sheet-ready"));
}

#[gpui::test]
fn an_old_page_keeps_the_reason_and_says_what_changed(cx: &mut TestAppContext) {
    let mut live = live(cx, row("offered", 0));
    live.click("checks-lesson-off-a");
    let mut ready = row("offered", 0);
    ready["job"] = json!("filled");
    ready["expected"]["job"] = json!("filled");
    live.daemon.has(APP, ready);
    live.daemon.will(Err(stale()));
    live.say("by hand");
    let filled = t::settings::checks_upgrades_filled();
    let said = t::settings::checks_lessons_changed_now(&format!("Offered, {filled}"));
    assert_eq!(live.sheet_error(), Some(said));
    assert_eq!(live.note(), None, "said once, on the sheet");
    assert!(live.shows("checks-lesson-sheet-ready"));
    let sheet = live.sheet().unwrap();
    let typed = sheet.read_with(live.cx, |sheet, cx| sheet.reason.read(cx).text().to_owned());
    assert_eq!(typed, "by hand");
    live.daemon.will(Ok(json!({"id": ROW})));
    live.click("checks-lesson-say");
    let sent = live.daemon.sent(ops::CHECKS_LESSONS_SET);
    assert_eq!(
        sent[1]["expected"]["job"], "filled",
        "what the user saw now"
    );
}

#[gpui::test]
fn a_lesson_that_is_off_already_closes_the_sheet_and_says_so(cx: &mut TestAppContext) {
    let mut live = live(cx, row("offered", 0));
    live.click("checks-lesson-off-a");
    live.daemon.has(APP, row("off", 5));
    live.daemon.will(Err(stale()));
    live.say("by hand");
    assert!(live.sheet().is_none());
    let said = t::settings::checks_lessons_changed_now("Off");
    assert_eq!(live.note(), Some(said));
}

#[gpui::test]
fn a_list_that_cannot_be_read_again_frees_the_sheet(cx: &mut TestAppContext) {
    let mut live = live(cx, row("offered", 0));
    live.click("checks-lesson-off-a");
    live.daemon.lock().unread = Some("no git");
    live.daemon.will(Err(stale()));
    live.say("by hand");
    let said = t::settings::checks_lessons_read_failed("no git");
    assert_eq!(live.sheet_error(), Some(said));
    live.daemon.will(Ok(json!({"id": ROW})));
    live.click("checks-lesson-say");
    assert_eq!(live.daemon.sent(ops::CHECKS_LESSONS_SET).len(), 2);
}

#[gpui::test]
fn a_change_under_an_open_sheet_is_not_taken_for_seen(cx: &mut TestAppContext) {
    let mut live = live(cx, row("offered", 0));
    live.click("checks-lesson-off-a");
    live.daemon.has(APP, row("off", 5));
    live.view
        .clone()
        .update(live.cx, |view, cx| view.refresh(cx));
    live.settle();
    live.daemon.will(Err(stale()));
    live.say("by hand");
    let sent = live.daemon.sent(ops::CHECKS_LESSONS_SET);
    assert_eq!(sent[0]["expected"]["state"], "offered");
}

#[gpui::test]
fn a_refused_change_reads_the_list_again(cx: &mut TestAppContext) {
    let mut live = live(cx, row("offered", 0));
    live.click("checks-lesson-off-a");
    live.daemon.will(Err(ApiError::internal("no answer")));
    live.say("by hand");
    assert_eq!(live.sheet_error().as_deref(), Some("no answer"));
    assert_eq!(live.daemon.lists(), 2);
}

#[gpui::test]
fn an_error_for_the_project_left_behind_is_shown_there(cx: &mut TestAppContext) {
    let mut live = live(cx, row("off", 5));
    live.daemon.has(OTHER, row("off", 6));
    live.daemon.will(Err(ApiError::internal("no answer")));
    live.view.clone().update(live.cx, |view, cx| {
        view.change_lesson(ROW.to_owned(), None, cx);
        view.model.choose(OTHER);
        view.load_lessons(OTHER.to_owned(), cx);
    });
    live.settle();
    assert_eq!(live.note(), None, "not on the other project");
    live.choose(APP);
    assert_eq!(live.note().as_deref(), Some("no answer"));
}

#[gpui::test]
fn set_up_on_a_row_names_its_lesson(cx: &mut TestAppContext) {
    let mut live = live(cx, row("offered", 0));
    live.view
        .read_with(live.cx, |view, _| view.actions.clone())
        .unwrap()
        .refresh();
    live.daemon.will(Ok(json!({"state": "waiting"})));
    live.click("checks-lesson-set-up-a");
    let sent = live.daemon.sent(ops::CHECKS_SETUP_REQUEST);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (&sent[0]["lesson"], &sent[0]["ask"]),
        (&json!(ROW), &json!(true))
    );
    assert_eq!(live.daemon.lists(), 2, "read again after the answer");
}
