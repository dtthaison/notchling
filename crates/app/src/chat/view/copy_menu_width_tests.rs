use gpui::{div, prelude::*, px, size, Context, TestAppContext, Window};
use notchling_kit::metric::{MENU_MIN_WIDTH, MENU_PADDING};
use notchling_kit::ui::{menu_panel, MenuItem};
use notchling_kit::Appearance;

struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let a = Appearance::Dark;
        div().size_full().child(
            div().absolute().top(px(10.0)).left(px(10.0)).child(
                menu_panel(a).debug_selector(|| "menu-card".into()).child(
                    MenuItem::new("menu-copy", "Copy".to_owned())
                        .build(a)
                        .debug_selector(|| "menu-copy-row".into()),
                ),
            ),
        )
    }
}

#[gpui::test]
fn a_short_menu_row_spans_the_whole_menu(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Host);
    cx.simulate_resize(size(px(400.0), px(300.0)));
    cx.update(|window, cx| window.draw(cx).clear());
    let card = cx.debug_bounds("menu-card").expect("card");
    let row = cx.debug_bounds("menu-copy-row").expect("row");
    assert!(card.size.width >= px(MENU_MIN_WIDTH), "card {card:?}");
    assert!(
        row.size.width >= card.size.width - px(2.0 * MENU_PADDING + 2.0),
        "row {row:?}, card {card:?}"
    );
}
