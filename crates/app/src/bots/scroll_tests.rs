use gpui::{
    div, prelude::*, px, size, AnyView, Context, Pixels, Render, TestAppContext, VisualTestContext,
    Window,
};

use super::view::build_render;

struct Host(AnyView);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

fn drawn<'a>(cx: &'a mut TestAppContext, view: &str, height: f32) -> &'a mut VisualTestContext {
    let name = view.to_owned();
    let (_, cx) = cx.add_window_view(move |_, cx| {
        Host(build_render(&name, cx).unwrap_or_else(|| panic!("{name} is not a render")))
    });
    cx.simulate_resize(size(px(620.0), px(height)));
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
    cx
}

#[gpui::test]
fn the_body_is_bounded_by_the_sheet_when_the_cards_are_taller(cx: &mut TestAppContext) {
    let height = 360.0;
    let cx = drawn(cx, "bots-board", height);
    let body = cx
        .debug_bounds("bots-body")
        .expect("the Bots body was not laid out");
    let window: Pixels = px(height);
    assert!(
        body.bottom() <= window + px(0.5),
        "the body reaches {:?}, the sheet ends at {:?}",
        body.bottom(),
        window
    );
    assert!(body.top() > px(0.0));
}
