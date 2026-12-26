#![cfg(target_os = "macos")]

use gpui::OffscreenDisplayLink;

const NO_SUCH_DISPLAY: u32 = u32::MAX - 1;

fn on_screen() -> Option<(OffscreenDisplayLink, u32)> {
    if !OffscreenDisplayLink::has_screen() {
        eprintln!("skipped: no display to follow on this machine");
        return None;
    }
    let main = OffscreenDisplayLink::main_display();
    let mut link = OffscreenDisplayLink::default();
    link.show(Some(main));
    assert_eq!((link.made(), link.running_on()), (1, Some(main)));
    Some((link, main))
}

#[test]
fn a_window_keeps_its_display_link_over_many_resizes() {
    let Some((mut link, main)) = on_screen() else {
        return;
    };
    for _ in 0..500 {
        link.redraw(Some(main), |link| assert_eq!(link.running_on(), None));
        assert_eq!(link.running_on(), Some(main));
    }
    assert_eq!(link.made(), 1);
}

#[test]
fn a_hidden_window_gets_no_link_from_a_resize() {
    let mut link = OffscreenDisplayLink::default();
    for _ in 0..3 {
        link.redraw(None, |_| {});
    }
    assert_eq!((link.made(), link.running_on()), (0, None));

    let Some((mut link, main)) = on_screen() else {
        return;
    };
    link.hide();
    link.redraw(None, |_| {});
    assert_eq!((link.made(), link.running_on()), (1, None));
    link.show(Some(main));
    assert_eq!((link.made(), link.running_on()), (2, Some(main)));
    link.redraw(None, |_| {});
    assert_eq!(link.running_on(), None, "it was covered during the resize");
    link.redraw(Some(main), |_| {});
    assert_eq!((link.made(), link.running_on()), (3, Some(main)));
}

#[test]
fn a_change_of_visibility_or_screen_during_a_resize_wins() {
    let Some((mut link, main)) = on_screen() else {
        return;
    };
    link.redraw(Some(main), |link| link.show(Some(main)));
    assert_eq!((link.made(), link.running_on()), (2, Some(main)));
    link.redraw(None, |link| link.hide());
    assert_eq!((link.made(), link.running_on()), (2, None));
    link.show(Some(main));
    link.redraw(Some(NO_SUCH_DISPLAY), |_| {});
    assert_ne!(
        link.running_on(),
        Some(main),
        "the old screen is not followed"
    );
}
