use gpui::{
    div, point, prelude::*, px, size, AnyView, Bounds, Context, Pixels, Render, ScrollDelta,
    ScrollWheelEvent, TestAppContext, VisualTestContext, Window,
};
use notchling_kit::TypeRole;

use super::backdrop::build_scene;
use super::cards::line;
use super::layout::{peek_size, NotchState, PeekContent, DEFAULT_NOTCH, MAX_CARD};
use super::renders::{scene_from, Scene, Shown};
use super::source::DataRoot;
use super::view::NotchView;

struct Host(AnyView);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

fn fixture(shown: Shown) -> Scene {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/notch");
    scene_from(shown, DataRoot::fixture(&root))
}

fn draw(cx: &mut TestAppContext, shown: Shown) -> &mut VisualTestContext {
    let (_, cx) = cx.add_window_view(move |_, cx| Host(build_scene(fixture(shown), cx)));
    cx.simulate_resize(size(px(560.0), px(600.0)));
    cx.update(|window, cx| window.draw(cx).clear());
    cx
}

#[gpui::test]
fn long_question_wraps_past_three_lines(cx: &mut TestAppContext) {
    let view = draw(cx, Shown::QuestionLong);
    let text = bounds(view, "notch-question-text");
    let shape = bounds(view, "notch-shape");
    assert!(
        text.right() < shape.right(),
        "question {text:?}, shape {shape:?}"
    );
    assert!(
        text.size.height > px(3.0 * line(TypeRole::Heading)),
        "question {text:?}"
    );
}

#[gpui::test]
fn the_last_choice_and_answer_are_inside_the_notch(cx: &mut TestAppContext) {
    let view = draw(cx, Shown::QuestionLong);
    let option = bounds(view, "notch-question-option-3");
    let answer = bounds(view, "notch-question-answer");
    let shape = bounds(view, "notch-shape");
    assert!(
        option.bottom() <= answer.top(),
        "choice {option:?}, answer {answer:?}"
    );
    assert!(
        answer.bottom() < shape.bottom(),
        "answer {answer:?}, shape {shape:?}"
    );
}

#[gpui::test]
fn the_capped_notch_scrolls_to_a_clickable_last_choice(cx: &mut TestAppContext) {
    let (host, view) =
        cx.add_window_view(|_, cx| Host(build_scene(fixture(Shown::QuestionLongMulti), cx)));
    view.simulate_resize(size(px(560.0), px(600.0)));
    view.update(|window, cx| window.draw(cx).clear());
    let shape = bounds(view, "notch-shape");
    let viewport = bounds(view, "notch-question-options");
    let answer = bounds(view, "notch-question-answer");
    let submit = bounds(view, "notch-question-submit");
    let cap = peek_size(
        DEFAULT_NOTCH,
        Default::default(),
        PeekContent::Card { height: MAX_CARD },
        None,
    );
    assert_eq!(shape.size.height, px(cap.h as f32));
    assert!(answer.top() >= viewport.bottom() && submit.bottom() < shape.bottom());
    let last = bounds(view, "notch-question-option-3");
    assert!(last.bottom() > viewport.bottom());

    view.simulate_event(ScrollWheelEvent {
        position: viewport.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-600.0))),
        ..Default::default()
    });
    view.update(|window, cx| window.draw(cx).clear());
    let scrolled = bounds(view, "notch-question-option-3");
    assert!(
        scrolled.bottom() <= viewport.bottom() + px(0.5),
        "{scrolled:?}, {viewport:?}"
    );
    assert_eq!(bounds(view, "notch-question-answer"), answer);
    assert_eq!(bounds(view, "notch-question-submit"), submit);
    view.simulate_click(scrolled.center(), Default::default());
    view.update(|_, cx| {
        let notch = host.read(cx).0.clone().downcast::<NotchView>().unwrap();
        assert!(notch.read(cx).draft.is_picked(0, 4));
    });
}

#[gpui::test]
fn detail_keeps_its_question_answer_controls_in_view(cx: &mut TestAppContext) {
    let (_, view) = cx.add_window_view(|_, cx| {
        let mut scene = fixture(Shown::QuestionLongMulti);
        let NotchState::Peek(id) = &scene.model.state else {
            panic!("expected an open question");
        };
        scene.model.go(NotchState::Detail(id.clone()));
        Host(build_scene(scene, cx))
    });
    view.simulate_resize(size(px(560.0), px(600.0)));
    view.update(|window, cx| window.draw(cx).clear());
    let shape = bounds(view, "notch-shape");
    let viewport = bounds(view, "notch-question-options");
    let answer = bounds(view, "notch-question-answer");
    let submit = bounds(view, "notch-question-submit");
    assert!(viewport.size.height > px(0.0));
    assert!(answer.top() >= viewport.bottom());
    assert!(
        submit.bottom() < shape.bottom(),
        "submit {submit:?}, shape {shape:?}"
    );
}
use std::path::Path;
