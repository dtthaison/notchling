use super::*;

fn held(asked: &Asked<usize>) -> usize {
    asked.lately.len() + asked.before.len()
}

#[test]
fn what_is_asked_for_stays_however_much_there_is_and_however_long_the_pause() {
    let mut asked = Asked::default();
    let start = Instant::now();
    for n in 0..30_000 {
        asked.put(format!("row {n}"), n, start);
    }
    for turn in [1, 2, 3, 50, 51] {
        let now = start + TURN * turn;
        assert!((0..30_000).all(|n| asked.get(&format!("row {n}"), now) == Some(&n)));
        assert_eq!(held(&asked), 30_000);
    }
}

#[test]
fn what_nobody_asks_for_any_more_goes_within_two_turns() {
    let mut asked = Asked::default();
    let start = Instant::now();
    asked.put("gone".into(), 1, start);
    asked.put("here".into(), 2, start);
    for turn in 1..=2 {
        assert_eq!(asked.get("here", start + TURN * turn), Some(&2));
    }
    assert_eq!(held(&asked), 1);
    assert_eq!(asked.get("gone", start + TURN * 2), None);
}

#[test]
fn a_new_value_takes_the_place_of_an_older_one() {
    let mut asked = Asked::default();
    let start = Instant::now();
    asked.put("row".into(), 1, start);
    asked.put("row".into(), 2, start + TURN);
    assert_eq!(asked.get("row", start + TURN), Some(&2));
    assert_eq!(held(&asked), 1);
}
