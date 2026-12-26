use std::path::Path;
use std::sync::Arc;

use gpui::{px, size, Bounds, Entity, Pixels, TestAppContext, VisualTestContext};

use super::layout::{
    canvas_now, canvas_size, geometry, resting_size, Geometry, NotchState, Rect, ScreenInfo, Size,
    SETTLE_MS,
};
use super::panel::grow_when_opening;
use super::renders::{scene_from, Shown};
use super::source::DataRoot;
use super::view::NotchView;
use crate::actions::Actions;

fn view(
    cx: &mut TestAppContext,
    shown: Shown,
    notch: Size,
    small: bool,
) -> (Entity<NotchView>, &mut VisualTestContext) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/notch");
    let scene = scene_from(shown, DataRoot::fixture(&root));
    cx.add_window_view(move |_, cx| {
        let actions = Arc::new(Actions::fixed(scene.acting));
        let mut view = NotchView::new(scene.model, false, actions, cx);
        view.model.notch = notch;
        view.canvas.small = small;
        grow_when_opening(cx);
        view
    })
}

fn shape(cx: &mut VisualTestContext, canvas: Size) -> Bounds<Pixels> {
    cx.simulate_resize(size(px(canvas.w as f32), px(canvas.h as f32)));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    cx.debug_bounds("notch-shape").expect("the notch is drawn")
}

fn screen(left: f64, width: f64) -> Geometry {
    geometry(&ScreenInfo {
        frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
        visible_max_y: 944.0,
        safe_top: 32.0,
        aux_left_width: Some(left),
        aux_right_width: Some(1512.0 - left - width),
    })
}

#[gpui::test]
fn the_closed_notch_is_at_the_same_place_in_both_canvases(cx: &mut TestAppContext) {
    for shown in [Shown::Collapsed, Shown::Pet, Shown::BlockingClosed] {
        for g in [screen(662.0, 188.0), screen(663.5, 185.0)] {
            let on_screen = |cx: &mut TestAppContext, small: bool| {
                let canvas = canvas_now(&g, small.then_some(SETTLE_MS));
                let (_, cx) = view(cx, shown, g.notch, small);
                let b = shape(cx, Size::new(canvas.w, canvas.h));
                let left = canvas.x + f64::from(f32::from(b.left()));
                let top = canvas.max_y() - f64::from(f32::from(b.top()));
                (left, top, b.size)
            };
            assert_eq!(on_screen(cx, true), on_screen(cx, false), "{shown:?} {g:?}");
        }
    }
}

#[gpui::test]
fn an_opening_notch_draws_closed_until_it_has_the_full_canvas(cx: &mut TestAppContext) {
    let notch = Size::new(188.0, 32.0);
    let (view, cx) = view(cx, Shown::List, notch, true);
    let closed = shape(cx, resting_size(notch));
    assert_eq!(closed.size.height, px(32.0));
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    view.update(cx, |view, _| {
        assert_eq!(view.model.state, NotchState::List);
        view.canvas.small = false;
    });
    let open = shape(cx, canvas_size(notch));
    assert!(open.size.height > px(100.0), "{open:?}");
}
