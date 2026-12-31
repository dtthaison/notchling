use super::*;

fn all_states() -> Vec<State> {
    let resumes = [
        Resume::Queued,
        Resume::Planning,
        Resume::Building,
        Resume::Review,
    ];
    let mut out = vec![
        State::Proposed,
        State::Queued,
        State::Planning,
        State::Building,
        State::Review,
        State::WaitingForYou(Ask::Issue),
        State::WaitingForYou(Ask::Plan),
        State::WaitingForYou(Ask::Merge),
        State::Done,
        State::Closed,
        State::Stuck,
        State::Split,
    ];
    for r in resumes {
        out.push(State::Parked(r));
        out.push(State::Blocked(r));
    }
    out
}

fn all_events() -> Vec<Event> {
    vec![
        Event::Approved,
        Event::QueuedLabel,
        Event::Started,
        Event::PlanReady,
        Event::PlanApproved,
        Event::BuildPassed,
        Event::ReviewMerge,
        Event::ReviewChanges,
        Event::LimitHit { resets_at: 5 },
        Event::LimitReset,
        Event::Question,
        Event::Answered,
        Event::FixFailed { attempt: 1 },
        Event::FixFailed { attempt: 2 },
        Event::Merged,
        Event::Closed,
        Event::Stop,
        Event::PlanEdited,
        Event::SplitApproved,
        Event::ChildrenDone,
        Event::Refused,
        Event::Park,
        Event::PlanKept,
    ]
}

#[test]
fn only_a_queued_item_goes_on_with_the_plan_it_has() {
    for state in all_states() {
        let next = transition(state, Event::PlanKept).ok();
        let expected = (state == State::Queued).then_some(State::Building);
        assert_eq!(next, expected, "{state:?}");
    }
}

#[test]
fn legal_transitions() {
    let legal: Vec<(State, Event, State)> = vec![
        (
            State::Proposed,
            Event::Approved,
            State::WaitingForYou(Ask::Issue),
        ),
        (State::Proposed, Event::QueuedLabel, State::Queued),
        (
            State::WaitingForYou(Ask::Issue),
            Event::QueuedLabel,
            State::Queued,
        ),
        (State::Stuck, Event::QueuedLabel, State::Queued),
        (State::Queued, Event::Started, State::Planning),
        (State::Queued, Event::PlanKept, State::Building),
        (
            State::Planning,
            Event::PlanReady,
            State::WaitingForYou(Ask::Plan),
        ),
        (
            State::WaitingForYou(Ask::Plan),
            Event::PlanApproved,
            State::Building,
        ),
        (State::Building, Event::BuildPassed, State::Review),
        (
            State::Review,
            Event::ReviewMerge,
            State::WaitingForYou(Ask::Merge),
        ),
        (State::Review, Event::ReviewChanges, State::Building),
        (
            State::Building,
            Event::FixFailed { attempt: 1 },
            State::Building,
        ),
        (
            State::Building,
            Event::FixFailed { attempt: 2 },
            State::Building,
        ),
        (State::Review, Event::Merged, State::Done),
        (State::WaitingForYou(Ask::Merge), Event::Merged, State::Done),
        (
            State::Building,
            Event::LimitHit { resets_at: 9 },
            State::Parked(Resume::Building),
        ),
        (
            State::Queued,
            Event::LimitHit { resets_at: 9 },
            State::Parked(Resume::Queued),
        ),
        (
            State::Parked(Resume::Review),
            Event::LimitReset,
            State::Review,
        ),
        (
            State::Planning,
            Event::Question,
            State::Blocked(Resume::Planning),
        ),
        (
            State::Blocked(Resume::Building),
            Event::Answered,
            State::Building,
        ),
        (State::Proposed, Event::Closed, State::Closed),
        (
            State::Parked(Resume::Building),
            Event::Closed,
            State::Closed,
        ),
        (State::Building, Event::Stop, State::Stuck),
        (State::Blocked(Resume::Review), Event::Stop, State::Stuck),
        (
            State::WaitingForYou(Ask::Plan),
            Event::PlanEdited,
            State::Planning,
        ),
        (
            State::WaitingForYou(Ask::Plan),
            Event::SplitApproved,
            State::Split,
        ),
        (State::Split, Event::ChildrenDone, State::Done),
        (State::Split, Event::Closed, State::Closed),
        (
            State::Queued,
            Event::Refused,
            State::Blocked(Resume::Queued),
        ),
        (
            State::Planning,
            Event::Refused,
            State::Blocked(Resume::Planning),
        ),
        (
            State::WaitingForYou(Ask::Plan),
            Event::Refused,
            State::Blocked(Resume::Planning),
        ),
        (State::Review, Event::Park, State::Parked(Resume::Review)),
        (
            State::Building,
            Event::Park,
            State::Parked(Resume::Building),
        ),
    ];
    for (from, event, to) in &legal {
        assert_eq!(transition(*from, *event), Ok(*to), "{from:?} {event:?}");
    }
    for (from, event, _) in &legal {
        assert!(transition(*from, *event).is_ok());
    }
    let ok = all_states()
        .into_iter()
        .flat_map(|s| all_events().into_iter().map(move |e| (s, e)))
        .filter(|(s, e)| transition(*s, *e).is_ok())
        .count();
    assert_eq!(ok, OK_PAIRS);
}

const OK_PAIRS: usize = 74;

#[test]
fn split_and_park_refusals() {
    assert!(transition(State::Split, Event::Park).is_err());
    assert!(transition(State::Split, Event::LimitHit { resets_at: 1 }).is_err());
    assert!(transition(State::Proposed, Event::Park).is_err());
    assert!(transition(State::Building, Event::Refused).is_err());
    assert!(transition(State::WaitingForYou(Ask::Merge), Event::PlanEdited).is_err());
    assert_eq!(State::Split.shown(), "building");
    assert_eq!(State::Stuck.shown(), "blocked");
    assert_eq!(State::WaitingForYou(Ask::Issue).shown(), "waiting_for_you");
    assert_eq!(State::Parked(Resume::Queued).shown(), "parked");
    assert_eq!(State::parse("split"), Some(State::Split));
}

#[test]
fn terminal_states_refuse_everything() {
    for state in [State::Done, State::Closed] {
        for event in all_events() {
            assert!(transition(state, event).is_err(), "{state:?} {event:?}");
        }
    }
}

#[test]
fn refused_transitions() {
    let refused = [
        (State::Proposed, Event::Started),
        (State::Proposed, Event::PlanApproved),
        (State::Proposed, Event::LimitHit { resets_at: 1 }),
        (State::Queued, Event::PlanReady),
        (State::Queued, Event::Question),
        (State::Planning, Event::BuildPassed),
        (State::Planning, Event::Merged),
        (State::Building, Event::PlanApproved),
        (State::Building, Event::ReviewMerge),
        (State::Building, Event::Merged),
        (State::Review, Event::BuildPassed),
        (State::Review, Event::FixFailed { attempt: 1 }),
        (State::WaitingForYou(Ask::Plan), Event::Merged),
        (State::WaitingForYou(Ask::Merge), Event::PlanApproved),
        (State::WaitingForYou(Ask::Issue), Event::PlanApproved),
        (
            State::WaitingForYou(Ask::Plan),
            Event::LimitHit { resets_at: 1 },
        ),
        (State::Parked(Resume::Building), Event::Answered),
        (
            State::Parked(Resume::Building),
            Event::LimitHit { resets_at: 1 },
        ),
        (State::Parked(Resume::Building), Event::Question),
        (State::Blocked(Resume::Building), Event::LimitReset),
        (
            State::Blocked(Resume::Building),
            Event::LimitHit { resets_at: 1 },
        ),
        (State::Stuck, Event::PlanApproved),
        (State::Stuck, Event::Stop),
        (State::Proposed, Event::Stop),
        (State::Done, Event::QueuedLabel),
        (State::Closed, Event::QueuedLabel),
    ];
    for (state, event) in refused {
        let err = transition(state, event).expect_err("refused");
        assert_eq!(err.from, state);
        assert_eq!(err.event, event.name());
    }
}

#[test]
fn parked_returns_to_where_it_was() {
    for from in [
        State::Queued,
        State::Planning,
        State::Building,
        State::Review,
    ] {
        let parked = transition(from, Event::LimitHit { resets_at: 100 }).expect("park");
        assert!(matches!(parked, State::Parked(_)));
        assert_eq!(transition(parked, Event::LimitReset), Ok(from));
    }
}

#[test]
fn question_returns_to_where_it_was() {
    for from in [State::Planning, State::Building, State::Review] {
        let blocked = transition(from, Event::Question).expect("block");
        assert_eq!(transition(blocked, Event::Answered), Ok(from));
    }
}

#[test]
fn two_failed_fixes_leave_one_step_up() {
    for attempt in 1..=FIX_ATTEMPTS {
        assert_eq!(
            transition(State::Building, Event::FixFailed { attempt }),
            Ok(State::Building)
        );
    }
    assert_eq!(
        transition(State::Building, Event::Step(Detail::StepUp)),
        Ok(State::Building)
    );
    for attempt in [FIX_ATTEMPTS + STEP_UPS, u32::MAX] {
        assert_eq!(
            transition(State::Building, Event::FixFailed { attempt }),
            Ok(State::Stuck)
        );
    }
}

#[test]
fn detail_ownership_and_step_permissions() {
    type DetailCase = (Detail, &'static str, fn(State) -> bool);
    let cases: [DetailCase; 27] = [
        (Detail::Writing, "writing", |s| matches!(s, State::Building)),
        (Detail::CheckingRepro, "checking_repro", |s| {
            matches!(s, State::Building)
        }),
        (Detail::Checking, "checking", |s| {
            matches!(s, State::Building)
        }),
        (Detail::Preparing, "preparing", |s| {
            matches!(s, State::Building)
        }),
        (Detail::Fixing, "fixing", |s| matches!(s, State::Building)),
        (Detail::StepUp, "step_up", |s| matches!(s, State::Building)),
        (Detail::Reviewing, "reviewing", |s| {
            matches!(s, State::Review)
        }),
        (Detail::ReReviewing, "re_reviewing", |s| {
            matches!(s, State::Review)
        }),
        (Detail::Publishing, "publishing", |s| {
            matches!(s, State::Review)
        }),
        (Detail::Ci, "ci", |s| matches!(s, State::Review)),
        (Detail::Ready, "ready", |s| {
            matches!(s, State::WaitingForYou(Ask::Merge))
        }),
        (Detail::Limit, "limit", |s| matches!(s, State::Parked(_))),
        (Detail::Budget, "budget", |s| matches!(s, State::Parked(_))),
        (Detail::Wip, "wip", |s| matches!(s, State::Parked(_))),
        (Detail::NoMachine, "no_machine", |s| {
            matches!(s, State::Parked(_))
        }),
        (Detail::LowDisk, "low_disk", |s| {
            matches!(s, State::Parked(_))
        }),
        (Detail::LowMemory, "low_memory", |s| {
            matches!(s, State::Parked(_))
        }),
        (Detail::SlowHere, "slow_here", |s| {
            matches!(s, State::Parked(_))
        }),
        (Detail::Leftover, "leftover", |s| {
            matches!(s, State::Parked(_))
        }),
        (Detail::VaultOff, "vault_off", |s| {
            matches!(s, State::Parked(_))
        }),
        (Detail::NeedsNetwork, "needs_network", |s| {
            matches!(s, State::Parked(_))
        }),
        (Detail::Unsaved, "unsaved", |s| {
            matches!(s, State::Parked(_))
        }),
        (Detail::CiRed, "ci_red", |s| {
            matches!(s, State::WaitingForYou(_))
        }),
        (Detail::TooBig, "too_big", |s| {
            matches!(s, State::WaitingForYou(_))
        }),
        (Detail::Protected, "protected", |s| {
            matches!(s, State::WaitingForYou(_))
        }),
        (Detail::ReproUnclear, "repro_unclear", |s| {
            matches!(s, State::WaitingForYou(_))
        }),
        (Detail::ReviewSplit, "review_split", |s| {
            matches!(s, State::WaitingForYou(_))
        }),
    ];
    for (detail, text, fits) in cases {
        assert_eq!(detail.as_str(), text);
        assert_eq!(Detail::parse(text), Some(detail));
        assert_eq!(serde_json::to_value(detail).expect("wire detail"), text);
        for state in all_states() {
            assert_eq!(detail.fits(state), fits(state), "{state:?} {detail:?}");
            let expected = fits(state) && matches!(state, State::Building | State::Review);
            assert_eq!(
                transition(state, Event::Step(detail)).ok(),
                expected.then_some(state),
                "{state:?} {detail:?}"
            );
        }
    }
}

#[test]
fn happy_path_reaches_done() {
    let steps = [
        Event::QueuedLabel,
        Event::Started,
        Event::PlanReady,
        Event::PlanApproved,
        Event::BuildPassed,
        Event::ReviewMerge,
        Event::Merged,
    ];
    let mut state = State::Proposed;
    for event in steps {
        state = transition(state, event).expect("legal");
    }
    assert_eq!(state, State::Done);
}

#[test]
fn text_round_trips() {
    for state in all_states() {
        assert_eq!(State::parse(&state.as_text()), Some(state));
    }
    assert_eq!(State::parse("parked"), None);
    assert_eq!(State::parse("parked:done"), None);
    assert_eq!(State::parse("nope"), None);
}
