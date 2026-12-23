use super::image_sweep::Sweeper;

#[test]
fn something_finished_after_the_mark_starts_one_more_sweep_and_then_it_ends() {
    let mut sweeps = Sweeper::<u8>::default();
    sweeps.changed();
    assert!(sweeps.start(1, true));
    sweeps.changed();
    assert!(!sweeps.start(2, true), "one at a time");
    assert_eq!(sweeps.due(&[]), Some(1));
    assert!(sweeps.start(3, true));
    assert_eq!(sweeps.due(&[]), Some(3));
    assert!(
        !sweeps.start(4, true),
        "nothing finished and nothing closed"
    );
}

#[test]
fn a_change_with_nothing_to_drop_asks_for_no_redraw() {
    let mut sweeps = Sweeper::<u8>::default();
    assert!(!sweeps.start(1, true));
    sweeps.changed();
    assert!(!sweeps.start(2, false));
    assert!(!sweeps.start(3, true));
}

#[test]
fn a_sweep_waits_for_every_visible_window_to_draw() {
    let mut sweeps = Sweeper::default();
    sweeps.changed();
    assert!(sweeps.start(7, true));
    assert_eq!(sweeps.ask(&[1, 2]), vec![1, 2]);
    assert!(sweeps.ask(&[1, 2]).is_empty());
    assert_eq!(sweeps.due(&[1, 2]), None);
    sweeps.drew(7, 1);
    sweeps.drew(6, 2);
    assert_eq!(sweeps.due(&[1, 2]), None, "an older sweep's draw");
    sweeps.drew(7, 2);
    assert_eq!(sweeps.due(&[1, 2]), Some(7));
}

#[test]
fn a_hidden_window_is_not_waited_for_and_one_shown_meanwhile_is() {
    let mut sweeps = Sweeper::default();
    sweeps.changed();
    assert!(sweeps.start(7, true));
    assert_eq!(sweeps.ask(&[1]), vec![1]);
    sweeps.drew(7, 1);
    assert_eq!(sweeps.due(&[1, 3]), None);
    assert_eq!(sweeps.ask(&[1, 3]), vec![3]);
    assert_eq!(sweeps.due(&[1]), Some(7));
}

#[test]
fn a_window_that_never_draws_ends_the_sweep_and_the_next_event_tries_again() {
    let mut sweeps = Sweeper::default();
    sweeps.changed();
    assert!(sweeps.start(7, true));
    sweeps.ask(&[1]);
    let tries = (1..100).find(|_| sweeps.gave_up());
    assert_eq!(tries, Some(10));
    assert_eq!(sweeps.due(&[1]), None, "nothing is dropped");
    assert!(sweeps.start(8, true));
}
