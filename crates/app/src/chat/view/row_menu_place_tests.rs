use gpui::{div, point, prelude::*, px, size, Context, TestAppContext, Window};

use super::placed;

struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let items = div()
            .debug_selector(|| "placed-menu".into())
            .w(px(180.0))
            .h(px(240.0));
        div().size_full().child(
            div()
                .absolute()
                .size_full()
                .child(placed(point(px(100.0), px(560.0)), items)),
        )
    }
}

#[gpui::test]
fn a_menu_opened_near_the_bottom_stays_inside_the_window(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Host);
    cx.simulate_resize(size(px(800.0), px(600.0)));
    cx.update(|window, cx| window.draw(cx).clear());
    let menu = cx.debug_bounds("placed-menu").expect("menu");
    assert!(menu.bottom() <= px(600.0), "menu {menu:?}");
    assert!(menu.top() >= px(0.0), "menu {menu:?}");
}
