use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    div, point, prelude::*, px, Context, ExternalPaths, FileDropEvent, Modifiers, MouseButton,
    Pixels, Point, TestAppContext, VisualTestContext, Window,
};

use super::{click_away, drags_pass};

#[derive(Clone, Default)]
struct Counts {
    drops: Rc<Cell<usize>>,
    presses: Rc<Cell<usize>>,
    closes: Rc<Cell<usize>>,
}

struct Covered(Counts);

impl Render for Covered {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (drops, presses, closes) = (
            self.0.drops.clone(),
            self.0.presses.clone(),
            self.0.closes.clone(),
        );
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .absolute()
                    .size_full()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        presses.set(presses.get() + 1)
                    })
                    .on_drop::<ExternalPaths>(move |_, _, _| drops.set(drops.get() + 1)),
            )
            .child(click_away(drags_pass(cx)).on_click(move |_, _, _| closes.set(closes.get() + 1)))
    }
}

fn at() -> Point<Pixels> {
    point(px(40.0), px(40.0))
}

fn open(cx: &mut TestAppContext) -> (Counts, &mut VisualTestContext) {
    let counts = Counts::default();
    let shown = counts.clone();
    let (_, cx) = cx.add_window_view(|_, _| Covered(shown));
    (counts, cx)
}

fn drag_in(cx: &mut VisualTestContext) {
    cx.simulate_event(FileDropEvent::Entered {
        position: at(),
        paths: ExternalPaths::default(),
    });
    cx.simulate_event(FileDropEvent::Pending { position: at() });
}

#[gpui::test]
fn a_file_dropped_over_the_open_inbox_reaches_the_conversation_under_it(cx: &mut TestAppContext) {
    let (counts, cx) = open(cx);
    drag_in(cx);
    cx.simulate_event(FileDropEvent::Submit { position: at() });
    assert_eq!(counts.drops.get(), 1);
    assert_eq!(counts.closes.get(), 0);
}

#[gpui::test]
fn a_click_outside_the_inbox_still_closes_it_and_reaches_nothing_under_it(cx: &mut TestAppContext) {
    let (counts, cx) = open(cx);
    cx.simulate_click(at(), Modifiers::none());
    assert_eq!(counts.closes.get(), 1);
    assert_eq!(counts.presses.get(), 0);
}

#[gpui::test]
fn after_a_drop_the_click_away_blocks_again(cx: &mut TestAppContext) {
    let (counts, cx) = open(cx);
    drag_in(cx);
    cx.simulate_event(FileDropEvent::Submit { position: at() });
    cx.simulate_click(at(), Modifiers::none());
    assert_eq!(counts.closes.get(), 1);
    assert_eq!(counts.presses.get(), 0);
}

#[gpui::test]
fn after_a_drag_leaves_the_window_the_click_away_blocks_again(cx: &mut TestAppContext) {
    let (counts, cx) = open(cx);
    drag_in(cx);
    cx.simulate_event(FileDropEvent::Exited);
    cx.simulate_click(at(), Modifiers::none());
    assert_eq!(counts.drops.get(), 0);
    assert_eq!(counts.closes.get(), 1);
    assert_eq!(counts.presses.get(), 0);
}
