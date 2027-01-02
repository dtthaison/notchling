use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use notchling_engine::transcript::snapshot::ChatLine;

use crate::actions::Actions;
use crate::notch::layout::NotchState;
use crate::notch::renders::{scene_from, Shown};
use crate::notch::requests::{HookRequest, RequestKind};
use crate::notch::source::{now_ms, whole, DataRoot};
use crate::notch::view::NotchView;

fn root() -> DataRoot {
    DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/notch"))
}

fn list(cx: &mut TestAppContext) -> (Entity<NotchView>, &mut VisualTestContext) {
    let scene = scene_from(Shown::List, root());
    cx.add_window_view(move |_, cx| {
        let actions = Arc::new(Actions::fixed(scene.acting));
        let mut view = NotchView::new(scene.model, false, actions, cx);
        view.root = Some(root());
        view
    })
}

fn brief_row(view: &NotchView, but: &str) -> (String, Vec<ChatLine>) {
    let agents = view.model.agents.iter().filter(|agent| agent.id != but);
    agents
        .filter(|agent| view.model.snapshot(&agent.id).is_some_and(|s| s.brief))
        .filter_map(|agent| Some((agent.id.clone(), whole(&root(), agent, 0)?.lines.clone())))
        .max_by_key(|(_, lines)| lines.len())
        .expect("a row with a transcript")
}

fn lines(view: &NotchView, id: &str) -> Vec<ChatLine> {
    let snapshot = view.model.snapshot(id).expect("a snapshot");
    snapshot.lines.clone()
}

#[gpui::test]
fn a_row_opens_with_its_whole_conversation_and_never_without(cx: &mut TestAppContext) {
    let (view, cx) = list(cx);
    let (id, said) = view.read_with(cx, |view, _| brief_row(view, ""));
    view.read_with(cx, |view, _| {
        assert!(said.len() > lines(view, &id).len(), "{said:?}");
    });
    view.update(cx, |view, cx| {
        view.open_row(&id, cx);
        assert_eq!(view.model.state, NotchState::List, "not before it is read");
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.model.state, NotchState::Detail(id.clone()));
        assert_eq!(lines(view, &id), said);
    });
}

#[gpui::test]
fn the_row_clicked_last_is_the_one_that_opens_whichever_is_read_first(cx: &mut TestAppContext) {
    for first_is_read_last in [true, false] {
        let (view, cx) = list(cx);
        let first = view.read_with(cx, |view, _| brief_row(view, "").0);
        let second = view.read_with(cx, |view, _| brief_row(view, &first).0);
        let opened = NotchState::Detail(second.clone());
        view.update(cx, |view, cx| {
            view.open_row(&first, cx);
            view.open_row(&second, cx);
            let mut read = [&first, &second];
            if first_is_read_last {
                read.reverse();
            }
            for id in read {
                let agent = view.model.agent(id).expect("the row").clone();
                let said = whole(&root(), &agent, 0);
                view.show_whole(agent, said, cx);
                let shown =
                    [&NotchState::List, &opened][usize::from(first_is_read_last || *id == second)];
                assert_eq!(&view.model.state, shown);
            }
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert_eq!(view.model.state, opened));
    }
}

fn peek_with_a_card(view: &mut NotchView, id: &str) {
    let request = HookRequest {
        id: "r1".into(),
        session_id: id.into(),
        created: 0.0,
        kind: RequestKind::Permission,
        tool_name: "Bash".into(),
        summary: "ls".into(),
        description: String::new(),
        can_always_allow: false,
        agy: None,
    };
    view.model.requests.insert(id.to_owned(), request);
    assert!(view.model.card(id).is_some());
    view.model.go(NotchState::Collapsed);
    view.model.peek(id, now_ms());
}

#[gpui::test]
fn a_notch_left_while_the_row_is_read_closes_soon_after(cx: &mut TestAppContext) {
    for from_a_peek in [false, true] {
        let (view, cx) = list(cx);
        let (id, _) = view.read_with(cx, |view, _| brief_row(view, ""));
        view.update(cx, |view, cx| {
            if from_a_peek {
                peek_with_a_card(view, &id);
            }
            view.model.hover(true, now_ms());
            view.open_row(&id, cx);
            view.model.hover(false, now_ms());
        });
        cx.run_until_parked();
        view.update(cx, |view, _| {
            assert_eq!(view.model.state, NotchState::Detail(id.clone()));
            assert!(view.model.tick(now_ms() + 600));
            assert_eq!(view.model.state, NotchState::Collapsed);
        });
    }
}

#[gpui::test]
fn a_row_stays_open_when_the_pointer_is_back_or_never_was_there(cx: &mut TestAppContext) {
    for moves in [vec![true, false, true], vec![]] {
        let (view, cx) = list(cx);
        let (id, _) = view.read_with(cx, |view, _| brief_row(view, ""));
        view.update(cx, |view, cx| {
            view.model.go(NotchState::Collapsed);
            view.model.peek(&id, now_ms());
            view.open_row(&id, cx);
            for inside in moves {
                view.model.hover(inside, now_ms());
            }
        });
        cx.run_until_parked();
        view.update(cx, |view, _| {
            assert!(!view.model.tick(now_ms() + 100_000));
            assert_eq!(view.model.state, NotchState::Detail(id.clone()));
        });
    }
}

#[gpui::test]
fn a_row_that_goes_away_while_it_is_read_opens_all_the_same(cx: &mut TestAppContext) {
    let (view, cx) = list(cx);
    let (id, said) = view.read_with(cx, |view, _| brief_row(view, ""));
    view.update(cx, |view, cx| {
        view.open_row(&id, cx);
        let mut agents = view.model.agents.clone();
        agents.retain(|agent| agent.id != id);
        view.model.update(agents, HashMap::new(), HashMap::new());
        assert!(view.model.agent(&id).is_none());
    });
    cx.run_until_parked();
    view.update(cx, |view, _| {
        for _ in 0..3 {
            assert_eq!(view.model.state, NotchState::Detail(id.clone()));
            let agent = view.model.agent(&id).expect("the row's name and buttons");
            assert_eq!(agent.id, id);
            assert_eq!(lines(view, &id), said);
            let agents = view.model.agents.clone();
            view.model.update(agents, HashMap::new(), HashMap::new());
        }
    });
}

#[gpui::test]
fn a_notch_that_closed_or_asks_something_meanwhile_stays_as_it_is(cx: &mut TestAppContext) {
    for state in [NotchState::Collapsed, NotchState::Blocking] {
        let (view, cx) = list(cx);
        let (id, _) = view.read_with(cx, |view, _| brief_row(view, ""));
        view.update(cx, |view, cx| {
            view.open_row(&id, cx);
            view.model.go(state.clone());
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert_eq!(view.model.state, state));
    }
}
