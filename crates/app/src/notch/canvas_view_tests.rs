use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{px, size, Bounds, Entity, Pixels, TestAppContext, VisualTestContext};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::layout::{
    canvas_now, geometry, Canvas, Geometry, NotchState, Rect, ScreenInfo, Size, SETTLE_MS,
};
use super::panel::{fit, grow_when_opening, never_scale_old_picture, CanvasWindow};
use super::renders::{scene_from, Shown};
use super::source::{now_ms, DataRoot};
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

struct FakeWindow {
    at: Cell<Rect>,
    asked: RefCell<Vec<(Rect, Pixels)>>,
    cx: VisualTestContext,
}

impl CanvasWindow for FakeWindow {
    fn placed(&self) -> Rect {
        self.at.get()
    }

    fn place(&self, want: Rect) {
        let mut cx = self.cx.clone();
        self.asked.borrow_mut().push((want, drawn_height(&mut cx)));
        self.at.set(want);
        cx.simulate_resize(size(px(want.w as f32), px(want.h as f32)));
    }
}

fn drawn_height(cx: &mut VisualTestContext) -> Pixels {
    let shape = cx.debug_bounds("notch-shape").expect("the notch is drawn");
    shape.size.height
}

struct Closed<'a> {
    view: Entity<NotchView>,
    window: Rc<FakeWindow>,
    cx: &'a mut VisualTestContext,
    full: Rect,
    small: Rect,
    height: Pixels,
}

impl Closed<'_> {
    fn fit(&mut self, now: i64) {
        fit(&self.view.downgrade(), now, &mut self.cx.to_async()).expect("the view is alive");
    }

    fn change(&mut self, to: impl FnOnce(&mut NotchView)) {
        self.view.update(self.cx, |view, cx| {
            to(view);
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    fn asked(&self) -> Vec<(Rect, Pixels)> {
        self.window.asked.take()
    }
}

fn closed(cx: &mut TestAppContext) -> Closed<'_> {
    let g = screen(662.0, 188.0);
    let (full, small) = (canvas_now(&g, None), canvas_now(&g, Some(SETTLE_MS)));
    let (view, cx) = view(cx, Shown::List, g.notch, true);
    let window = Rc::new(FakeWindow {
        at: Cell::new(small),
        asked: RefCell::default(),
        cx: cx.clone(),
    });
    view.update(cx, |view, _| {
        view.model.state_to(NotchState::Collapsed);
        view.geometry = Some(g);
        view.canvas = Canvas::settled();
        view.canvas_window = Some(window.clone());
    });
    let height = shape(cx, Size::new(small.w, small.h)).size.height;
    let mut closed = Closed {
        view,
        window,
        cx,
        full,
        small,
        height,
    };
    closed.fit(now_ms());
    assert_eq!(closed.asked(), [], "it already has the small frame");
    closed
}

#[gpui::test]
fn opening_asks_for_the_full_frame_before_the_first_open_picture(cx: &mut TestAppContext) {
    let mut notch = closed(cx);
    notch.change(|view| view.model.state_to(NotchState::List));
    assert_eq!(notch.asked(), [(notch.full, notch.height)]);
    assert!(drawn_height(notch.cx) > px(100.0), "then it is drawn open");
    notch.fit(now_ms());
    assert_eq!(notch.asked(), [], "it asks once");
}

#[gpui::test]
fn a_pointer_on_the_closed_notch_gets_the_full_frame_before_it_opens(cx: &mut TestAppContext) {
    let mut notch = closed(cx);
    let now = now_ms();
    notch
        .view
        .update(notch.cx, |view, _| view.model.hover(true, now));
    notch.fit(now);
    assert_eq!(notch.asked(), [(notch.full, notch.height)]);
    assert_eq!(drawn_height(notch.cx), notch.height, "it is still closed");
}

#[gpui::test]
fn closing_asks_for_the_small_frame_once(cx: &mut TestAppContext) {
    let mut notch = closed(cx);
    notch.change(|view| view.model.state_to(NotchState::List));
    notch.asked();
    notch.change(|view| view.model.state_to(NotchState::Collapsed));
    let start = now_ms();
    let mut asks = Vec::new();
    for after in (0..4 * SETTLE_MS).step_by(50) {
        notch.fit(start + after);
        asks.extend(notch.asked().into_iter().map(|ask| (after, ask)));
    }
    assert_eq!(asks, [(SETTLE_MS, (notch.small, notch.height))]);
    assert_eq!(drawn_height(notch.cx), notch.height);
}

define_class!(
    // SAFETY: NSView may be subclassed; this one has no state and no Drop.
    #[unsafe(super(NSView))]
    #[name = "NotchlingMetalBackedTestView"]
    struct MetalBacked;

    impl MetalBacked {
        #[unsafe(method_id(makeBackingLayer))]
        fn make_backing_layer(&self) -> Retained<AnyObject> {
            let class = AnyClass::get(c"CAMetalLayer").expect("QuartzCore is linked");
            // SAFETY: `new` on a layer class returns an owned, initialised layer.
            unsafe { msg_send![class, new] }
        }
    }
);

fn gravity(view: &NSView) -> String {
    // SAFETY: plain getters on the view and its own layer.
    unsafe {
        let layer: Retained<AnyObject> = msg_send![view, layer];
        let gravity: Retained<NSString> = msg_send![&*layer, contentsGravity];
        gravity.to_string()
    }
}

#[test]
fn an_old_picture_is_pinned_to_the_top_of_a_metal_layer() {
    let frame = |w, h| NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h));
    // SAFETY: the view never joins a window and stays on this thread.
    let view: Retained<MetalBacked> = unsafe {
        let mtm = MainThreadMarker::new_unchecked();
        msg_send![MetalBacked::alloc(mtm), initWithFrame: frame(386.0, 96.0)]
    };
    view.setWantsLayer(true);
    assert_eq!(gravity(&view), "resize", "AppKit scales it by default");
    never_scale_old_picture(&view);
    for (w, h) in [(386.0, 96.0), (560.0, 420.0), (386.0, 96.0)] {
        view.setFrame(frame(w, h));
        assert_eq!(gravity(&view), "top");
    }
}
