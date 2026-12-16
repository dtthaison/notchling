use super::*;

const WINDOW: (f32, f32) = (1400.0, 900.0);

#[test]
fn the_default_is_900_by_640_when_it_fits() {
    assert_eq!(Saved::default().size(WINDOW), (900.0, 640.0));
}

#[test]
fn the_default_is_clamped_to_the_window_less_its_margin() {
    let small = (800.0, 600.0);
    assert_eq!(
        Saved::default().size(small),
        (800.0 - 2.0 * MARGIN, 600.0 - 2.0 * MARGIN)
    );
}

#[test]
fn a_size_never_goes_below_the_minimum_while_the_window_has_room() {
    assert_eq!(size((100.0, 100.0), WINDOW), (MIN_WIDTH, MIN_HEIGHT));
    assert_eq!(
        size((5000.0, 5000.0), WINDOW),
        (WINDOW.0 - 2.0 * MARGIN, WINDOW.1 - 2.0 * MARGIN)
    );
}

#[test]
fn a_window_smaller_than_the_minimum_still_fits_the_sheet() {
    let tiny = (500.0, 400.0);
    let (w, h) = size((900.0, 640.0), tiny);
    assert_eq!((w, h), (500.0 - 2.0 * MARGIN, 400.0 - 2.0 * MARGIN));
}

#[test]
fn dragging_an_edge_grows_the_centred_sheet_on_both_sides() {
    let now = (900.0, 640.0);
    let right = Edge { x: true, y: false };
    assert_eq!(
        dragged(right, (WINDOW.0 / 2.0 + 500.0, 0.0), WINDOW, now),
        (1000.0, 640.0)
    );
    let left = right;
    assert_eq!(
        dragged(left, (WINDOW.0 / 2.0 - 400.0, 0.0), WINDOW, now),
        (800.0, 640.0)
    );
    let corner = Edge { x: true, y: true };
    assert_eq!(
        dragged(
            corner,
            (WINDOW.0 / 2.0 + 350.0, WINDOW.1 / 2.0 + 300.0),
            WINDOW,
            now
        ),
        (700.0, 600.0)
    );
    let bottom = Edge { x: false, y: true };
    assert_eq!(
        dragged(bottom, (0.0, WINDOW.1 / 2.0 + 10.0), WINDOW, now),
        (900.0, MIN_HEIGHT)
    );
}

#[test]
fn the_size_is_kept_as_a_ratio_of_the_window() {
    let mut saved = Saved::default();
    saved.resized((700.0, 450.0), WINDOW);
    assert_eq!(saved.width, Some(0.5));
    assert_eq!(saved.height, Some(0.5));
    assert_eq!(saved.size((1600.0, 1000.0)), (800.0, 500.0));
    assert_eq!(saved.size((1000.0, 700.0)), (600.0, 420.0));
}

#[test]
fn the_saved_value_round_trips_and_ignores_bad_numbers() {
    let mut saved = Saved::default();
    saved.resized((700.0, 450.0), WINDOW);
    saved.set_sidebar(300.0);
    assert_eq!(Saved::from_value(Some(&saved.to_value())), saved);
    let bad = json!({"width": 3.0, "height": -1.0, "sidebar": 9000.0});
    let read = Saved::from_value(Some(&bad));
    assert_eq!(read.width, None);
    assert_eq!(read.height, None);
    assert_eq!(read.sidebar, Some(SIDEBAR_MAX));
    assert_eq!(Saved::from_value(None), Saved::default());
    assert_eq!(Saved::from_value(Some(&json!("x"))), Saved::default());
}

#[test]
fn the_sidebar_is_clamped_and_the_default_is_not_saved() {
    let mut saved = Saved::default();
    assert_eq!(saved.sidebar_width(), SIDEBAR_DEFAULT);
    saved.set_sidebar(10.0);
    assert_eq!(saved.sidebar_width(), SIDEBAR_MIN);
    saved.set_sidebar(999.0);
    assert_eq!(saved.sidebar_width(), SIDEBAR_MAX);
    saved.set_sidebar(SIDEBAR_DEFAULT);
    assert_eq!(saved.sidebar, None);
}

#[test]
fn the_sidebar_leaves_the_page_its_minimum() {
    assert_eq!(sidebar_shown(360.0, 900.0), Some(360.0));
    assert_eq!(sidebar_shown(360.0, 600.0), Some(240.0));
    assert_eq!(sidebar_shown(100.0, 600.0), Some(SIDEBAR_MIN));
    assert_eq!(sidebar_shown(240.0, 500.0), None);
}

#[test]
fn dragging_the_divider_follows_the_pointer_inside_its_limits() {
    assert_eq!(sidebar_dragged(350.0, 100.0, 900.0), 250.0);
    assert_eq!(sidebar_dragged(120.0, 100.0, 900.0), SIDEBAR_MIN);
    assert_eq!(sidebar_dragged(900.0, 100.0, 900.0), SIDEBAR_MAX);
    assert_eq!(sidebar_dragged(900.0, 100.0, 600.0), 240.0);
}
