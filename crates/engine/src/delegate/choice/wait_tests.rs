use super::learn::{learn, Rows, Special};
use super::replay::{new_choice, replay_all, Due, Plan, Refusal, Replayed, Score, Worths};
use super::replay_tests::{plan, replays, HOUR, START};
use super::*;

const DAYS: f64 = 7.0;
const REVIEWS: usize = 680;
const OTHERS: usize = 740;
const MOST_WAIT: f64 = 5.0 * HOUR;

fn busy_week(not_known: f64) -> Vec<Plan> {
    let claude =
        |id: &str, week_work: f64, resets_in: f64| plan("claude", id, week_work, resets_in);
    let mut main = claude("main", 600.0, 3.0);
    main.seat.main = true;
    main.chat = (0..7)
        .flat_map(|day| {
            (0..10).map(move |hour| {
                let at = START + f64::from(day) * DAY + (8.0 + f64::from(hour)) * HOUR;
                (at, 5.0)
            })
        })
        .collect();
    let agy = |id: &str, week_work: f64, resets_in: f64| {
        let mut one = plan("agy", id, week_work, resets_in);
        one.seat.most = Some(3);
        one
    };
    vec![
        main,
        claude("second", 400.0, not_known),
        claude("third", 400.0, 2.0),
        claude("fourth", 400.0, not_known),
        agy("large", 330.0, not_known),
        agy("small", 60.0, not_known),
        agy("smaller", 40.0, not_known),
    ]
}

fn asked() -> Vec<Due> {
    let spread = |count: usize, review: bool| {
        (0..count).map(move |at| Due {
            at: START + (at as f64 + 0.5) * DAYS * DAY / count as f64,
            role: if review { "review" } else { "code" }.into(),
            needs: Vec::new(),
            special: review,
            urgent: false,
            maker: review.then(|| "claude".to_string()),
            author: (review && at % 9 < 4).then(|| "opus".to_string()),
            takes: 1_200.0,
            work: 1.0,
        })
    };
    spread(REVIEWS, true).chain(spread(OTHERS, false)).collect()
}

fn told(due: &[Due], replayed: &Replayed) -> String {
    let longest = |role: &str| {
        let own = replayed
            .waited
            .iter()
            .filter(|one| due[one.due].role == role);
        own.map(|one| one.secs / HOUR).fold(0.0, f64::max)
    };
    let open = |wanted: &dyn Fn(&Due, &Refusal) -> bool| {
        let refused = replayed.open.iter().filter(|one| {
            let refused = one.refused.as_ref();
            refused.is_some_and(|refused| wanted(&due[one.due], refused))
        });
        refused.count()
    };
    format!(
        "{:?}; longest wait in hours: review {:.1}, code {:.1}; waiting at the end: {} reviews, {} of them of an unnamed writer, {} others",
        replayed.score,
        longest("review"),
        longest("code"),
        open(&|due, _| due.maker.is_some()),
        open(&|due, _| due.maker.is_some() && due.author.is_none()),
        open(&|due, _| due.maker.is_none()),
    )
}

fn of_a_busy_week(not_known: f64, worths: Worths) -> (Score, Score, String) {
    let (plans, due) = (busy_week(not_known), asked());
    let (old, new) = replays(&plans, &due, DAYS, worths);
    let shown = format!("old {}\nnew {}", told(&due, &old), told(&due, &new));
    let (a, b) = (old.score, new.score);
    assert!(b.lost < a.lost, "{shown}");
    assert!(b.reviews_elsewhere > a.reviews_elsewhere, "{shown}");
    assert!(b.limits_met <= a.limits_met, "{shown}");
    let longest = new.waited.iter().map(|one| one.secs).fold(0.0, f64::max);
    assert!(longest <= MOST_WAIT, "{shown}");
    (a, b, shown)
}

#[test]
fn a_busy_week_leaves_no_more_jobs_open_than_the_old_choice() {
    for worths in [Worths::Shipped, Worths::Exact] {
        let (old, new, shown) = of_a_busy_week(DAYS + 0.5, worths);
        assert!(new.open <= old.open, "{shown}");
        assert!(new.done >= old.done, "{shown}");
    }
}

#[test]
fn only_jobs_of_the_last_hours_wait_for_a_week_that_ends_with_the_replay() {
    let (old, new, shown) = of_a_busy_week(DAYS, Worths::Shipped);
    let of_five_hours = (REVIEWS as f64 * MOST_WAIT / (DAYS * DAY)).ceil() as u32;
    assert!(new.open <= old.open + of_five_hours, "{shown}");
}

#[test]
fn a_job_that_only_kept_room_stops_waits_five_hours_and_then_takes_it() {
    let one = Plan {
        week_used: 60.0,
        ..plan("codex", "only", 100.0, 3.0)
    };
    let job = Due {
        at: START,
        takes: 600.0,
        ..asked().remove(REVIEWS)
    };
    let kinds = [Special {
        role: "review".into(),
        needs: Vec::new(),
        by_another: true,
    }];
    let learned = learn(&Rows::default(), START);
    let pick = new_choice(&learned, &kinds, None);
    let span = (START, START + DAY);
    let replayed = replay_all(&[one], &[job], span, Worths::Shipped, &pick);
    assert_eq!((replayed.score.done, replayed.score.refused), (1, 1));
    assert_eq!(replayed.waited[0].secs, MOST_WAIT);
}
