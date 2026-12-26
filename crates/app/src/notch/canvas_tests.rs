use super::*;
use crate::notch::perch;
use crate::notch::pet::RADIUS;

const SCREEN: Rect = Rect::new(0.0, 0.0, 1512.0, 982.0);

fn at(notch: Size, center_x: f64) -> Geometry {
    Geometry {
        screen: SCREEN,
        notch,
        center_x,
    }
}

fn settled(g: &Geometry) -> Rect {
    canvas_now(g, Some(SETTLE_MS))
}

fn holds(canvas: Rect, inner: Rect) -> bool {
    inner.x >= canvas.x
        && inner.max_x() <= canvas.max_x()
        && inner.y >= canvas.y
        && inner.max_y() <= canvas.max_y()
}

#[test]
fn a_settled_closed_notch_holds_twenty_megabytes_less() {
    let g = at(DEFAULT_NOTCH, 756.0);
    let (full, small) = (canvas_frame(&g), settled(&g));
    assert_eq!((small.w, small.h), (386.0, 96.0));
    let (drawables, path_texture, retina, pixel) = (3.0, 1.0, 4.0, 4.0);
    let bytes = |r: Rect| r.w * r.h * retina * pixel * (drawables + path_texture);
    assert!(bytes(full) - bytes(small) > 19e6);
}

#[test]
fn an_open_or_opening_notch_has_the_full_canvas() {
    let g = at(DEFAULT_NOTCH, 756.0);
    assert_eq!(canvas_now(&g, None), canvas_frame(&g));
}

#[test]
fn a_closing_notch_keeps_the_full_canvas_until_it_has_settled() {
    let g = at(DEFAULT_NOTCH, 756.0);
    for closed in [-5, 0, 50, SETTLE_MS - 1] {
        assert_eq!(canvas_now(&g, Some(closed)), canvas_frame(&g), "{closed}");
    }
    assert_ne!(settled(&g), canvas_frame(&g));
    assert_eq!(canvas_now(&g, Some(i64::MAX)), settled(&g));
}

#[test]
fn the_pet_and_a_waiting_card_fit_the_small_canvas() {
    for notch in [DEFAULT_NOTCH, Size::new(0.0, 24.0), Size::new(600.0, 32.0)] {
        let g = at(notch, 756.0);
        let small = settled(&g);
        for shape in [collapsed_size(notch), blocked_size(notch)] {
            let r = shape_rect(&g, shape, true);
            let reach = Rect::new(
                r.x - PET_REACH,
                g.screen.max_y() - shape.h - PET_REACH,
                r.w + 2.0 * PET_REACH,
                shape.h + PET_REACH,
            );
            assert!(holds(small, r), "{notch:?}: {r:?} in {small:?}");
            if canvas_size(notch).w >= reach.w {
                assert!(holds(small, reach), "{notch:?}: {reach:?} in {small:?}");
            }
        }
        let seat = perch::seat(None, notch.w, perch::edge(756.0, 756.0, notch.h));
        let pet = Rect::new(
            g.center_x + seat.x - RADIUS,
            g.screen.max_y() - seat.y,
            2.0 * RADIUS,
            2.0 * RADIUS,
        );
        assert!(holds(small, pet), "{notch:?}: {pet:?} in {small:?}");
    }
}

#[test]
fn the_small_canvas_is_the_full_one_cut_by_whole_points() {
    let notches = [
        DEFAULT_NOTCH,
        Size::new(188.0, 32.0),
        Size::new(186.5, 37.5),
        Size::new(0.0, 24.0),
        Size::new(0.0, 30.5),
        Size::new(600.0, 32.0),
    ];
    for notch in notches {
        for center in [756.0, 755.5, 1812.25] {
            let g = at(notch, center);
            let (full, small) = (canvas_frame(&g), settled(&g));
            assert!(small.h < full.h / 4.0, "{notch:?}: {small:?} in {full:?}");
            assert!(small.w <= full.w);
            assert_eq!(small.max_y(), g.screen.max_y());
            assert_eq!(small.mid_x(), g.center_x);
            assert_eq!((small.x - full.x).fract(), 0.0, "{notch:?} at {center}");
            assert_eq!((small.y - full.y).fract(), 0.0, "{notch:?} at {center}");
        }
    }
}

#[test]
fn a_mac_without_a_notch_and_another_screen_move_both_canvases() {
    let mac = at(DEFAULT_NOTCH, 756.0);
    let plain = Geometry {
        screen: Rect::new(1512.0, -200.0, 1920.0, 1080.0),
        notch: Size::new(0.0, 24.0),
        center_x: 2472.0,
    };
    for closed in [None, Some(0), Some(SETTLE_MS)] {
        let (before, after) = (canvas_now(&mac, closed), canvas_now(&plain, closed));
        assert_eq!((before.mid_x(), before.max_y()), (756.0, 982.0));
        assert_eq!((after.mid_x(), after.max_y()), (2472.0, 880.0));
    }
    assert_eq!(settled(&plain).h, 24.0 + PET_REACH + CANVAS_SLACK);
}

#[test]
fn the_frame_is_set_only_when_it_changes() {
    let g = at(DEFAULT_NOTCH, 755.5);
    let (full, small) = (canvas_frame(&g), settled(&g));
    assert!(needs_placing(small, None, full));
    assert!(!needs_placing(small, None, small));
    let rounded = Rect::new(small.x.round(), small.y, small.w, small.h);
    let placed = Some((small, rounded));
    assert!(!needs_placing(small, placed, rounded), "macOS rounded it");
    assert!(needs_placing(small, placed, full), "macOS moved it");
    assert!(needs_placing(full, placed, rounded), "it opens");
}

#[test]
fn it_shrinks_once_after_settling_and_grows_at_once() {
    let g = at(DEFAULT_NOTCH, 756.0);
    let (full, small) = (canvas_frame(&g), settled(&g));
    let mut canvas = Canvas::default();
    assert_eq!(canvas.step(&g, false, Rect::default(), 10_000), Some(full));
    canvas.put(full, full);
    assert!(!canvas.shrunk);
    for now in [10_050, 10_500, 11_049] {
        assert_eq!(canvas.step(&g, true, full, now), None, "{now}");
        assert!(!canvas.small);
    }
    assert_eq!(canvas.step(&g, true, full, 11_050), Some(small));
    canvas.put(small, small);
    assert!(canvas.small && canvas.shrunk);
    for now in [11_100, 60_000, 9_000_000] {
        assert_eq!(canvas.step(&g, true, small, now), None, "{now}");
    }
    assert_eq!(canvas.step(&g, false, small, 9_000_050), Some(full));
    assert!(!canvas.small);
    canvas.put(full, full);
    assert!(!canvas.shrunk);
}

#[test]
fn reopening_before_it_settles_starts_the_wait_again() {
    let g = at(DEFAULT_NOTCH, 756.0);
    let full = canvas_frame(&g);
    let mut canvas = Canvas::default();
    canvas.put(full, full);
    assert_eq!(canvas.step(&g, true, full, 0), None);
    assert_eq!(canvas.step(&g, false, full, 900), None);
    assert_eq!(canvas.step(&g, true, full, 1_000), None);
    assert_eq!(canvas.step(&g, true, full, 1_900), None);
    assert!(canvas.step(&g, true, full, 2_000).is_some());
}

#[test]
fn a_clock_set_back_only_starts_the_wait_again() {
    let g = at(DEFAULT_NOTCH, 756.0);
    let full = canvas_frame(&g);
    let mut canvas = Canvas::default();
    canvas.put(full, full);
    assert_eq!(canvas.step(&g, true, full, 5_000_000), None);
    assert_eq!(canvas.step(&g, true, full, 1_000), None);
    assert!(canvas.step(&g, true, full, 1_000 + SETTLE_MS).is_some());
}

#[test]
fn it_starts_small_and_follows_a_screen_change() {
    let mac = at(DEFAULT_NOTCH, 756.0);
    let small = settled(&mac);
    let mut canvas = Canvas::settled();
    assert_eq!(
        canvas.step(&mac, true, Rect::default(), 1_700_000_000_000),
        Some(small)
    );
    canvas.put(small, small);
    let plain = at(Size::new(0.0, 24.0), 960.0);
    let moved = canvas.step(&plain, true, small, 1_700_000_000_050);
    assert_eq!(moved, Some(settled(&plain)));
    assert!(canvas.small);
}
