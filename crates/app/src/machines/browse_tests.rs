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
    for width in [960., 959., 800., 799., 720., 600., 599., 500.] {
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

fn cycle(which: Shown, controls: &[&str], cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MachinesView::fixed(model(which), cx));
    cx.simulate_resize(size(px(960.), px(780.)));
    draw(cx);
    draw(cx);
    for (key, expected) in [
        ("tab", controls.to_vec()),
        (
            "shift-tab",
            controls
                .iter()
                .rev()
                .skip(1)
                .copied()
                .chain([controls[controls.len() - 1]])
                .collect(),
        ),
    ] {
        for id in expected {
            cx.simulate_keystrokes(key);
            draw(cx);
            cx.update(|w, cx| {
                let v = view.read(cx);
                let focused = v
                    .editors
                    .controls
                    .borrow()
                    .focused(w)
                    .map(ToString::to_string);
                assert_eq!(focused.as_deref(), Some(id), "{key} should focus {id}");
                assert_eq!(v.editors.focused(w, cx).is_some(), id.contains("-field-"));
            });
        }
    }
}

#[gpui::test]
fn add_and_job_tab_across_visible_enabled_controls(cx: &mut TestAppContext) {
    cycle(
        Shown::Add,
        &[
            "add-close",
            "add-field-Name",
            "add-field-Host",
            "add-field-User",
        ],
        cx,
    );
    cycle(
        Shown::JobSheet,
        &[
            "job-close",
            "job-field-0-Github",
            "job-field-0-LocalPath",
            "job-field-0-CheckCommand",
            "job-field-0-MachinePath",
            "job-field-0-VerifySkill",
            "remove-repo-0",
            "add-repo",
            "kind-ios",
            "kind-backend",
            "job-field-health",
            "token-all-repos",
            "job-save",
        ],
        cx,
    );
}

#[gpui::test]
fn add_includes_check_and_add_only_when_enabled(cx: &mut TestAppContext) {
    use super::parity_fixtures::{open, Fixture};
    for (fixture, last) in [(Fixture::Draft, "add-check"), (Fixture::Checked, "add-add")] {
        let (view, cx) = open(fixture, cx);
        click(cx, "add-field-User");
        let mut order = vec!["add-check"];
        if last == "add-add" {
            order.push(last);
        }
        order.push("add-close");
        for id in order {
            cx.simulate_keystrokes("tab");
            draw(cx);
            cx.update(|w, cx| {
                assert_eq!(
                    view.read(cx)
                        .editors
                        .controls
                        .borrow()
                        .focused(w)
                        .unwrap()
                        .to_string(),
                    id
                )
            });
        }
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        cx.update(|w, cx| {
            assert_eq!(
                view.read(cx)
                    .editors
                    .controls
                    .borrow()
                    .focused(w)
                    .unwrap()
                    .to_string(),
                last
            )
        });
    }
}

#[test]
fn machine_messages_keep_the_dynamic_values() {
    use notchling_locale::machine as t;
    assert_eq!(
        t::browser_admin_password("worker", "m1.test"),
        "Admin password for worker@m1.test"
    );
    assert_eq!(t::browser_new_value("example"), "example has a new value.");
    assert_eq!(
        t::browser_kinds_health("ios", "example"),
        "Kinds: ios · Health: example"
    );
    assert_eq!(t::browser_token_expires("Friday"), "Token expires Friday");
    assert_eq!(t::browser_checking(), "Checking…");
    assert_eq!(t::browser_run(), "Run");
}

#[gpui::test]
fn filters_wrap_focus_and_escape_preserves_one_column_details(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MachinesView::fixed(model(Shown::Machines), cx));
    cx.simulate_resize(size(px(599.), px(780.)));
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    click(cx, "browse-filters");
    for (key, expected) in [
        ("shift-tab", None),
        ("tab", Some("all-machines")),
        ("tab", Some("machines-Online")),
    ] {
        cx.simulate_keystrokes(key);
        draw(cx);
        cx.update(|w, cx| {
            let v = view.read(cx);
            let id = v
                .browser
                .focused_filter(w)
                .expect("focus escaped Filters")
                .to_string();
            match expected {
                Some(expected) => assert_eq!(id, expected),
                None => assert!(id.starts_with("machines-org-"), "{id}"),
            }
        });
    }
    cx.simulate_keystrokes("escape");
    draw(cx);
    click(cx, "machine-more");
    view.read_with(cx, |v, _| assert!(v.more.is_some()));
    cx.simulate_keystrokes("escape");
    draw(cx);
    click(cx, "browse-filters");
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    draw(cx);
    view.read_with(cx, |v, _| assert_eq!(v.filter, Filter::Online));
}

#[gpui::test]
fn a_rows_status_mark_selects_its_row(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        MachinesView::fixed(model(super::renders::shown("machines-960").unwrap()), cx)
    });
    cx.simulate_resize(size(px(960.), px(780.)));
    draw(cx);
    assert_ne!(
        view.read_with(cx, |v, _| v.browser.selected().map(str::to_owned)),
        Some("m1".into())
    );
    let row = cx.debug_bounds("browse-row-m1").unwrap();
    cx.simulate_click(
        gpui::point(row.right() - px(24.), row.center().y),
        Default::default(),
    );
    draw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.browser.selected().map(str::to_owned)),
        Some("m1".into())
    );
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

#[gpui::test]
fn the_more_menu_hangs_under_its_button_and_keeps_tab_inside(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MachinesView::fixed(model(Shown::Machines), cx));
    cx.simulate_resize(size(px(960.), px(780.)));
    draw(cx);
    click(cx, "machine-more");
    draw(cx);
    let button = cx.debug_bounds("machine-more").unwrap();
    let menu = cx.debug_bounds("machine-more-menu").unwrap();
    assert!(menu.top() >= button.bottom(), "{button:?} {menu:?}");
    assert!(
        menu.top() - button.bottom() < px(12.),
        "{button:?} {menu:?}"
    );
    assert!(
        (menu.right() - button.right()).abs() < px(1.),
        "{button:?} {menu:?}"
    );
    let selected = view.read_with(cx, |v, _| v.browser.selected().map(str::to_owned));
    assert_eq!(view.read_with(cx, |v, _| v.more.clone()), selected);
    for _ in 0..3 {
        cx.simulate_keystrokes("tab");
        draw(cx);
        cx.update(|w, cx| {
            let v = view.read(cx);
            assert!(v.more.is_some());
            assert!(v.more_focus.is_focused(w));
        });
    }
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    draw(cx);
    view.read_with(cx, |v, _| {
        assert!(v.more.is_none());
        assert!(matches!(
            v.confirming,
            Some(super::view::Confirming::Remove(_))
        ));
    });
    cx.simulate_keystrokes("escape");
    draw(cx);
    click(cx, "machine-more");
    click(cx, "machine-more");
    assert!(view.read_with(cx, |v, _| v.more.is_none()));
}

#[gpui::test]
fn focus_does_not_resize_the_primary_action(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MachinesView::fixed(model(Shown::Focus), cx));
    cx.simulate_resize(size(px(960.), px(780.)));
    draw(cx);
    click(cx, "browse-row-m1");
    let before = cx.debug_bounds("set-up-all-m1").unwrap();
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.shown_focus = Some(cx.focus_handle());
            cx.notify();
        })
    });
    draw(cx);
    cx.update(|w, cx| assert!(view.read(cx).shown_focus.as_ref().unwrap().is_focused(w)));
    assert_eq!(before, cx.debug_bounds("set-up-all-m1").unwrap());
}
