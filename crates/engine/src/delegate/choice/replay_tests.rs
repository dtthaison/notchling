use super::learn::{learn, End, JobRow, Learned, Rows, Special};
use super::replay::{
    new_choice, old_choice, replay, replay_all, Due, Plan, Refusal, Replayed, Score, Worths,
};
use super::*;

pub(super) const START: f64 = 1_798_000_000.0;
pub(super) const HOUR: f64 = 3_600.0;
const DAYS: usize = 14;

const CODE: [(&str, &str); 3] = [
    ("agy", "gemini-4-hydrogen"),
    ("codex", "gpt-6-sol"),
    ("claude", "opus"),
];
const REVIEW: [(&str, &str); 4] = [
    ("agy", "gemini-4-hydrogen"),
    ("codex", "gpt-6-sol"),
    ("claude", "opus"),
    ("claude", "sonnet"),
];

pub(super) fn steps(role: &str) -> &'static [(&'static str, &'static str)] {
    match role {
        "review" => &REVIEW,
        _ => &CODE,
    }
}

fn offer(model: &str, maker: &str, roles: &[&str]) -> Offer {
    Offer {
        model: model.into(),
        effort: "high".into(),
        maker: maker.into(),
        roles: roles.iter().map(|role| role.to_string()).collect(),
        ..Offer::default()
    }
}

pub(super) fn plan(tool: &str, id: &str, week_work: f64, resets_in: f64) -> Plan {
    let offers = steps("review")
        .iter()
        .filter(|(own, _)| *own == tool)
        .map(|(_, model)| match *model {
            "sonnet" => offer(model, tool, &["review"]),
            _ => offer(model, tool, &["code", "review"]),
        })
        .collect();
    Plan {
        seat: Seat {
            id: id.into(),
            tool: tool.into(),
            offers,
            ..Seat::default()
        },
        session_work: week_work / 6.0,
        week_work,
        week_used: 0.0,
        week_resets_at: START + resets_in * DAY,
        later_resets: Vec::new(),
        chat: Vec::new(),
    }
}

fn plans() -> Vec<Plan> {
    let mut main = plan("claude", "main", 600.0, 5.0);
    main.seat.main = true;
    main.chat = (0..DAYS)
        .flat_map(|day| {
            (0..8).map(move |hour| {
                let at = START + day as f64 * DAY + (9.0 + f64::from(hour)) * HOUR;
                (at, 6.0)
            })
        })
        .collect();
    vec![
        main,
        plan("claude", "second", 400.0, 1.5),
        plan("codex", "small", 120.0, 3.0),
        plan("agy", "middle", 200.0, 6.0),
    ]
}

fn work_of(at: usize) -> f64 {
    [6.0, 5.0, 8.0, 6.0, 7.0][at % 5]
}

fn due() -> Vec<Due> {
    (0..DAYS)
        .flat_map(|day| {
            let one = move |at: usize, hour: f64, review: bool| Due {
                at: START + day as f64 * DAY + hour * HOUR,
                role: if review { "review" } else { "code" }.into(),
                needs: Vec::new(),
                special: review,
                urgent: false,
                maker: review.then(|| "claude".to_string()),
                author: review.then(|| "opus".to_string()),
                takes: 2_400.0,
                work: work_of(at + day) * if review { 0.5 } else { 1.0 },
            };
            let code = (0..14).map(move |at| one(at, 8.5 + at as f64 * 0.6, false));
            let reviews = (0..6).map(move |at| one(at, 10.2 + at as f64 * 1.4, true));
            code.chain(reviews)
        })
        .collect()
}

fn learned_from(plans: &[Plan], due: &[Due], back: f64) -> Learned {
    let jobs = due
        .iter()
        .flat_map(|due| {
            steps(&due.role).iter().map(move |(maker, model)| JobRow {
                began: due.at - back,
                ended: due.at - back + due.takes,
                role: due.role.clone(),
                special: due.special && *maker == "agy",
                model: model.to_string(),
                maker: maker.to_string(),
                account: String::new(),
                pool: String::new(),
                written_by: due.maker.clone(),
                work: Some(due.work),
                part: 1.0,
                beside_chat: false,
                end: End::Well,
            })
        })
        .collect();
    let chat = plans[0]
        .chat
        .iter()
        .map(|(at, work)| super::learn::ChatRow {
            began: at - back,
            ended: at - back + 60.0,
            account: "main".into(),
            work: *work,
        })
        .collect();
    let rows = Rows {
        jobs,
        chat,
        readings: Vec::new(),
    };
    learn(&rows, START)
}

pub(super) fn replays(
    plans: &[Plan],
    due: &[Due],
    days: f64,
    worths: Worths,
) -> (Replayed, Replayed) {
    let span = (START, START + days * DAY);
    let kinds = [Special {
        role: "review".into(),
        needs: Vec::new(),
        by_another: true,
    }];
    let learned = learned_from(plans, due, days * DAY);
    let old = replay_all(plans, due, span, worths, &old_choice(steps));
    let new = replay_all(
        plans,
        due,
        span,
        worths,
        &new_choice(&learned, &kinds, Some("claude")),
    );
    (old, new)
}

fn both(worths: Worths) -> (Score, Score) {
    let (old, new) = replays(&plans(), &due(), DAYS as f64, worths);
    (old.score, new.score)
}

#[test]
fn with_what_the_shipped_rule_knows_the_new_choice_does_better() {
    let (old, new) = both(Worths::Shipped);
    let shown = format!("old {old:?}\nnew {new:?}");
    assert!(new.lost < old.lost, "{shown}");
    assert!(new.limits_met < old.limits_met, "{shown}");
    assert!(new.reviews_elsewhere > old.reviews_elsewhere, "{shown}");
    assert!(new.done >= old.done, "{shown}");
    assert!(new.open <= old.open, "{shown}");
}

#[test]
fn with_the_exact_worth_of_every_plan_the_new_choice_does_better() {
    let (old, new) = both(Worths::Exact);
    let shown = format!("old {old:?}\nnew {new:?}");
    assert!(new.lost < old.lost, "{shown}");
    assert!(new.limits_met < old.limits_met, "{shown}");
    assert!(new.reviews_elsewhere > old.reviews_elsewhere, "{shown}");
    assert!(new.done >= old.done, "{shown}");
    assert!(new.open <= old.open, "{shown}");
}

#[test]
fn a_replay_counts_what_a_weekly_reset_loses_and_what_a_limit_stops() {
    let one = Plan {
        week_resets_at: START + DAY,
        ..plan("codex", "only", 60.0, 1.0)
    };
    let job = |work: f64| Due {
        at: START,
        role: "code".into(),
        needs: Vec::new(),
        special: false,
        urgent: false,
        maker: None,
        author: None,
        takes: STEP_OF_ONE,
        work,
    };
    let span = (START, START + 1.5 * DAY);
    let first = |_: &Job, _: &mut [Seat], host: Host, _: f64| match host.running {
        0 => Ok((0, 0)),
        _ => Err(Refusal::default()),
    };
    let shipped = Worths::Shipped;
    let kept = replay(
        std::slice::from_ref(&one),
        &[job(5.0)],
        span,
        shipped,
        &first,
    );
    assert_eq!((kept.done, kept.limits_met, kept.lost), (1, 0, 55.0));
    let stopped = replay(&[one], &[job(50.0)], span, shipped, &first);
    assert_eq!(stopped.done, 0);
    assert!(stopped.limits_met > 0);
}

const STEP_OF_ONE: f64 = super::replay::STEP;

#[test]
fn a_week_begins_with_what_was_used_and_ends_at_its_real_resets() {
    let plan = Plan {
        week_used: 20.0,
        later_resets: vec![START + DAY, START + 3.0 * DAY],
        ..plan("codex", "only", 60.0, 1.0)
    };
    let span = (START, START + 4.0 * DAY);
    let none = |_: &Job, _: &mut [Seat], _: Host, _: f64| Err(Refusal::default());
    let score = replay(&[plan], &[], span, Worths::Shipped, &none);
    assert_eq!(score.lost, 40.0 + 60.0);
}

#[test]
fn the_old_order_looks_for_an_account_in_the_plan_that_has_the_model() {
    let pool = |name: &str, model: &str| Seat {
        id: "one".into(),
        tool: "agy".into(),
        pool: name.into(),
        offers: vec![offer(model, "agy", &["code"])],
        ..Seat::default()
    };
    let mut seats = vec![pool("other", "sonnet"), pool("own", "gemini-4-hydrogen")];
    let job = Job {
        role: "code".into(),
        ..Job::default()
    };
    let choose = old_choice(steps);
    let taken = choose(&job, &mut seats, Host::default(), START);
    assert_eq!(taken, Ok((1, 0)));
    seats[1].closed = Some(Closed::Off);
    assert!(choose(&job, &mut seats, Host::default(), START).is_err());
}
