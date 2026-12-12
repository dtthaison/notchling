use gpui::{px, size, TestAppContext, VisualTestContext};

use super::browse::Filter;
use super::model::Sheet;
use super::renders::{model, Shown};
use super::view::MachinesView;

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, cx| w.draw(cx).clear());
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    draw(cx);
}

#[gpui::test]
fn responsive_navigation_retains_selection_and_search(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MachinesView::fixed(model(Shown::Machines), cx));
    for width in [960., 800., 720., 500.] {
        cx.simulate_resize(size(px(width), px(780.)));
        draw(cx);
        let list = cx.debug_bounds("browse-rows").unwrap();
        assert!(
            list.size.width >= px(359.) && list.size.height > px(200.),
            "{width}: {list:?}"
        );
        assert_eq!(list.left() >= px(200.), width >= 800., "{width}: {list:?}");
        assert_eq!(
            px(width) - list.right() >= px(239.),
            width >= 600.,
            "{width}: {list:?}"
        );
        if width < 800. {
            assert!(cx.debug_bounds("browse-filters").is_some());
        }
    }
    click(cx, "browse-filters");
    click(cx, "worker-jobs");
    assert_eq!(view.read_with(cx, |v, _| v.filter), Filter::Jobs);
    click(cx, "browse-filters");
    click(cx, "all-machines");
    cx.simulate_keystrokes("down");
    draw(cx);
    view.read_with(cx, |v, _| {
        assert_eq!(v.browser.selected(), Some("vps-sing-1"))
    });
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(
        cx.debug_bounds("browse-details").unwrap().size.width,
        px(500.)
    );
    click(cx, "browse-back");
    cx.simulate_keystrokes("cmd-f");
    draw(cx);
    cx.simulate_input("m1");
    draw(cx);
    click(cx, "browse-row-m1");
    click(cx, "browse-back");
    view.read_with(cx, |v, cx| assert_eq!(v.browser.query(cx), "m1"));
    cx.simulate_keystrokes("escape");
    draw(cx);
    view.read_with(cx, |v, cx| {
        assert!(v.browser.query(cx).is_empty());
        assert!(v.model.sheet().is_none());
    });
}

#[gpui::test]
fn sorting_keeps_the_selection_and_disabled_controls_never_dispatch(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MachinesView::fixed(model(Shown::Machines), cx));
    cx.simulate_resize(size(px(960.), px(780.)));
    draw(cx);
    click(cx, "browse-row-vps-sing-1");
    click(cx, "machines-sort");
    view.read_with(cx, |v, _| {
        assert!(v.reverse);
        assert_eq!(v.browser.selected(), Some("vps-sing-1"));
    });
    click(cx, "machines-sort");
    click(cx, "browse-row-m1");
    assert!(view.read_with(cx, |v, _| v.model.off_reason().is_some()));
    click(cx, "check-m1");
    click(cx, "set-up-all-m1");
    click(cx, "refresh");
    view.read_with(cx, |v, _| {
        assert_eq!(v.browser.selected(), Some("m1"));
        assert!(v.model.engine().running("m1").is_none());
        assert!(v.model.sheet().is_none());
        assert!(v.confirming.is_none());
    });
}

#[gpui::test]
fn overlays_close_before_search_and_never_confirm_removal(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MachinesView::fixed(model(Shown::Machines), cx));
    cx.simulate_resize(size(px(900.), px(780.)));
    draw(cx);
    cx.simulate_keystrokes("cmd-f");
    draw(cx);
    cx.simulate_input("m1");
    draw(cx);
    click(cx, "machine-more");
    click(cx, "remove-m1");
    assert!(view.read_with(cx, |v, _| v.confirming.is_some()));
    cx.simulate_keystrokes("escape");
    draw(cx);
    view.read_with(cx, |v, cx| {
        assert_eq!(v.browser.query(cx), "m1");
        assert!(v.confirming.is_none());
        assert_eq!(v.model.names().len(), 2);
    });
    click(cx, "add-machine");
    assert!(!view.read_with(cx, |v, _| matches!(v.model.sheet(), Some(Sheet::Add(_)))));
}
