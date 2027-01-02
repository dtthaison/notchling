use std::path::Path;
use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use notchling_engine::transcript::snapshot::ChatLine;

use crate::actions::Actions;
use crate::notch::layout::NotchState;
use crate::notch::renders::{scene_from, Shown};
use crate::notch::source::{whole, DataRoot};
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
fn the_row_clicked_last_is_the_one_that_opens(cx: &mut TestAppContext) {
    let (view, cx) = list(cx);
    let first = view.read_with(cx, |view, _| brief_row(view, "").0);
    let second = view.read_with(cx, |view, _| brief_row(view, &first).0);
    view.update(cx, |view, cx| {
        view.open_row(&first, cx);
        view.open_row(&second, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.model.state, NotchState::Detail(second.clone()));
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
