use gpui::{
    div, prelude::*, px, size, AnyView, Context, Modifiers, Pixels, Render, TestAppContext,
    VisualTestContext, Window,
};

use super::renders::VIEWS;
use super::view::build_render;

struct Host(AnyView);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

fn drawn<'a>(cx: &'a mut TestAppContext, view: &str) -> &'a mut VisualTestContext {
    let name = view.to_owned();
    let spec = VIEWS.iter().find(|spec| spec.name == view);
    let (width, height) = spec.expect("a render").size;
    let (_, cx) = cx.add_window_view(move |_, cx| {
        Host(build_render(&name, cx).unwrap_or_else(|| panic!("{name} is not a render")))
    });
    cx.simulate_resize(size(px(width), px(height)));
    draw(cx);
    cx
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
}

fn shown(cx: &mut VisualTestContext, name: &'static str) -> bool {
    cx.debug_bounds(name).is_some()
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let bounds = cx.debug_bounds(name).expect(name);
    cx.simulate_click(bounds.center(), Modifiers::none());
    draw(cx);
}

fn height(cx: &mut VisualTestContext) -> Pixels {
    let card = cx.debug_bounds("checks-lessons");
    card.expect("the lessons card").size.height
}

const FMT: &str = "checks-lesson-rust.rustfmt";
const DENY: &str = "checks-lesson-rust.cargo-deny";
const PIN: &str = "checks-lesson-rust.toolchain-pin";
const LIMIT: &str = "checks-lesson-tests.time-limit";
const LINT: &str = "checks-lesson-rust.clippy-deny";

#[gpui::test]
fn each_state_group_draws_its_rows(cx: &mut TestAppContext) {
    for (view, rows) in [
        ("checks-lessons-off", &[FMT, DENY][..]),
        ("checks-lessons-offered", &[PIN][..]),
        ("checks-lessons-unknown", &[LIMIT][..]),
        ("checks-lessons-on", &[LINT][..]),
    ] {
        let cx = drawn(cx, view);
        assert!(shown(cx, "checks-lessons"), "{view}");
        for row in [FMT, DENY, PIN, LIMIT, LINT] {
            assert_eq!(shown(cx, row), rows.contains(&row), "{view} {row}");
        }
        assert!(!shown(cx, "checks-lesson-sheet"), "{view}");
    }
}

#[gpui::test]
fn the_lessons_that_are_on_open_and_close_behind_their_line(cx: &mut TestAppContext) {
    let cx = drawn(cx, "checks-lessons-on");
    let open = height(cx);
    click(cx, "checks-lessons-on");
    let closed = height(cx);
    assert!(closed < open, "{closed:?} {open:?}");
    click(cx, "checks-lessons-on");
    assert_eq!(height(cx), open);
}

#[gpui::test]
fn the_sheet_lies_over_settings_and_closes_with_the_x(cx: &mut TestAppContext) {
    let cx = drawn(cx, "checks-lesson-sheet");
    assert!(shown(cx, "checks-lesson-sheet"));
    let before = height(cx);
    click(cx, "checks-lessons-on");
    assert_eq!(height(cx), before, "the sheet takes the click");
    click(cx, "checks-lesson-say");
    click(cx, "checks-lessons-on");
    assert_eq!(height(cx), before, "an empty reason closes nothing");
    click(cx, "checks-lesson-close");
    click(cx, "checks-lessons-on");
    assert!(height(cx) > before, "the page is free again");
}

#[gpui::test]
fn the_page_without_lessons_has_no_empty_card(cx: &mut TestAppContext) {
    let cx = drawn(cx, "checks");
    assert!(!shown(cx, "checks-lessons"));
}

#[gpui::test]
fn the_word_of_a_state_never_runs_under_the_buttons(cx: &mut TestAppContext) {
    let cx = drawn(cx, "checks-lessons-offered");
    for (word, buttons) in [
        (
            "checks-lesson-word-rust.toolchain-pin",
            "checks-lesson-buttons-rust.toolchain-pin",
        ),
        (
            "checks-lesson-word-files.size-limit",
            "checks-lesson-buttons-files.size-limit",
        ),
    ] {
        let word = cx.debug_bounds(word).expect(word);
        let buttons = cx.debug_bounds(buttons).expect(buttons);
        assert!(word.right() <= buttons.left(), "{word:?} {buttons:?}");
    }
}
