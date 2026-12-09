use gpui::{
    div, prelude::*, px, size, AnyView, Context, Pixels, Render, TestAppContext, VisualTestContext,
    Window,
};

use super::renders_assistant::VIEWS;
use super::view::build_render;

const NARROW: [f32; 2] = [360.0, 420.0];

struct Host(AnyView);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

fn drawn<'a>(
    cx: &'a mut TestAppContext,
    view: &str,
    width: f32,
    height: f32,
) -> &'a mut VisualTestContext {
    let name = view.to_owned();
    let (_, cx) = cx.add_window_view(move |_, cx| {
        Host(build_render(&name, cx).unwrap_or_else(|| panic!("{name} is not a render")))
    });
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
    cx
}

fn inside(cx: &mut VisualTestContext, selector: &'static str, width: f32, view: &str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} was not laid out in {view} at {width}"));
    let right: Pixels = px(width);
    assert!(
        bounds.right() <= right + px(0.5),
        "{selector} in {view} reaches {:?}, the sheet ends at {right:?}",
        bounds.right()
    );
    assert!(bounds.left() >= px(0.0));
}

#[gpui::test]
fn the_tabs_and_controls_fit_a_narrow_sheet(cx: &mut TestAppContext) {
    for width in NARROW {
        for spec in VIEWS.iter().filter(|v| v.name != "bots-assistant-none") {
            let cx = drawn(cx, spec.name, width, 760.0);
            inside(cx, "bots-assistant-tabs", width, spec.name);
            inside(cx, "bots-assistant-controls", width, spec.name);
            inside(cx, "bots-assistant-body", width, spec.name);
            if spec.name == "bots-assistant-journal" {
                inside(cx, "bots-assistant-days", width, spec.name);
            }
        }
    }
}

#[gpui::test]
fn the_page_before_set_up_fits_a_narrow_sheet(cx: &mut TestAppContext) {
    for width in NARROW {
        let cx = drawn(cx, "bots-assistant-none", width, 500.0);
        inside(cx, "bots-assistant-body", width, "bots-assistant-none");
        assert!(cx.debug_bounds("bots-assistant-tabs").is_none());
    }
}

#[gpui::test]
fn the_body_is_bounded_by_the_sheet(cx: &mut TestAppContext) {
    let height = 360.0;
    let cx = drawn(cx, "bots-assistant-memory", 620.0, height);
    let body = cx
        .debug_bounds("bots-assistant-body")
        .expect("the Assistant body was not laid out");
    assert!(body.bottom() <= px(height) + px(0.5));
    assert!(body.top() > px(0.0));
}

fn fact_height(cx: &mut TestAppContext, view: &str) -> Pixels {
    let cx = drawn(cx, view, 420.0, 1400.0);
    cx.debug_bounds("bots-assistant-fact-e2")
        .unwrap_or_else(|| panic!("the long fact was not laid out in {view}"))
        .size
        .height
}

#[gpui::test]
fn a_long_fact_is_clamped_until_show_more(cx: &mut TestAppContext) {
    let folded = fact_height(cx, "bots-assistant-memory");
    let open = fact_height(cx, "bots-assistant-memory-open");
    assert!(folded < px(90.0), "a folded fact is {folded:?} tall");
    assert!(open > folded * 2.0, "open {open:?}, folded {folded:?}");
}
