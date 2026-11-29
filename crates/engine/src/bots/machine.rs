use std::fmt;

pub const FIX_ATTEMPTS: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ask {
    Issue,
    Plan,
    Merge,
}

impl Ask {
    fn as_str(self) -> &'static str {
        match self {
            Ask::Issue => "issue",
            Ask::Plan => "plan",
            Ask::Merge => "merge",
        }
    }

    fn parse(text: &str) -> Option<Ask> {
        match text {
            "issue" => Some(Ask::Issue),
            "plan" => Some(Ask::Plan),
            "merge" => Some(Ask::Merge),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resume {
    Queued,
    Planning,
    Building,
    Review,
}

impl Resume {
    pub fn state(self) -> State {
        match self {
            Resume::Queued => State::Queued,
            Resume::Planning => State::Planning,
            Resume::Building => State::Building,
            Resume::Review => State::Review,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Resume::Queued => "queued",
            Resume::Planning => "planning",
            Resume::Building => "building",
            Resume::Review => "review",
        }
    }

    fn parse(text: &str) -> Option<Resume> {
        match text {
            "queued" => Some(Resume::Queued),
            "planning" => Some(Resume::Planning),
            "building" => Some(Resume::Building),
            "review" => Some(Resume::Review),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Proposed,
    Queued,
    Planning,
    Building,
    Review,
    WaitingForYou(Ask),
    Done,
    Closed,
    Parked(Resume),
    Blocked(Resume),
    Stuck,
    Split,
}

impl State {
    pub fn is_terminal(self) -> bool {
        matches!(self, State::Done | State::Closed)
    }

    fn resumable(self) -> Option<Resume> {
        match self {
            State::Queued => Some(Resume::Queued),
            State::Planning => Some(Resume::Planning),
            State::Building => Some(Resume::Building),
            State::Review => Some(Resume::Review),
            _ => None,
        }
    }

    pub fn shown(self) -> &'static str {
        match self {
            State::Proposed => "proposed",
            State::Queued => "queued",
            State::Planning => "planning",
            State::Building | State::Split => "building",
            State::Review => "review",
            State::WaitingForYou(_) => "waiting_for_you",
            State::Done => "done",
            State::Closed => "closed",
            State::Parked(_) => "parked",
            State::Blocked(_) | State::Stuck => "blocked",
        }
    }

    pub fn as_text(self) -> String {
        match self {
            State::Proposed => "proposed".to_string(),
            State::Queued => "queued".to_string(),
            State::Planning => "planning".to_string(),
            State::Building => "building".to_string(),
            State::Review => "review".to_string(),
            State::WaitingForYou(ask) => format!("waiting_for_you:{}", ask.as_str()),
            State::Done => "done".to_string(),
            State::Closed => "closed".to_string(),
            State::Parked(r) => format!("parked:{}", r.as_str()),
            State::Blocked(r) => format!("blocked:{}", r.as_str()),
            State::Stuck => "stuck".to_string(),
            State::Split => "split".to_string(),
        }
    }

    pub fn parse(text: &str) -> Option<State> {
        let (head, tail) = match text.split_once(':') {
            Some((head, tail)) => (head, Some(tail)),
            None => (text, None),
        };
        match (head, tail) {
            ("proposed", None) => Some(State::Proposed),
            ("queued", None) => Some(State::Queued),
            ("planning", None) => Some(State::Planning),
            ("building", None) => Some(State::Building),
            ("review", None) => Some(State::Review),
            ("done", None) => Some(State::Done),
            ("closed", None) => Some(State::Closed),
            ("stuck", None) => Some(State::Stuck),
            ("split", None) => Some(State::Split),
            ("waiting_for_you", Some(t)) => Ask::parse(t).map(State::WaitingForYou),
            ("parked", Some(t)) => Resume::parse(t).map(State::Parked),
            ("blocked", Some(t)) => Resume::parse(t).map(State::Blocked),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Approved,
    QueuedLabel,
    Started,
    PlanReady,
    PlanApproved,
    BuildPassed,
    ReviewMerge,
    ReviewChanges,
    LimitHit { resets_at: i64 },
    LimitReset,
    Question,
    Answered,
    FixFailed { attempt: u32 },
    Merged,
    Closed,
    Stop,
    PlanEdited,
    SplitApproved,
    ChildrenDone,
    Refused,
    Park,
}

impl Event {
    pub fn name(&self) -> &'static str {
        match self {
            Event::Approved => "approved",
            Event::QueuedLabel => "queued_label",
            Event::Started => "started",
            Event::PlanReady => "plan_ready",
            Event::PlanApproved => "plan_approved",
            Event::BuildPassed => "build_passed",
            Event::ReviewMerge => "review_merge",
            Event::ReviewChanges => "review_changes",
            Event::LimitHit { .. } => "limit_hit",
            Event::LimitReset => "limit_reset",
            Event::Question => "question",
            Event::Answered => "answered",
            Event::FixFailed { .. } => "fix_failed",
            Event::Merged => "merged",
            Event::Closed => "closed",
            Event::Stop => "stop",
            Event::PlanEdited => "plan_edited",
            Event::SplitApproved => "split_approved",
            Event::ChildrenDone => "children_done",
            Event::Refused => "refused",
            Event::Park => "park",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub from: State,
    pub event: &'static str,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} refused in {}", self.event, self.from.as_text())
    }
}

impl std::error::Error for Refusal {}

pub fn transition(state: State, event: Event) -> Result<State, Refusal> {
    let refused = Refusal {
        from: state,
        event: event.name(),
    };
    let next = match (state, event) {
        (State::Proposed, Event::Approved) => State::WaitingForYou(Ask::Issue),
        (State::Proposed | State::WaitingForYou(Ask::Issue) | State::Stuck, Event::QueuedLabel) => {
            State::Queued
        }
        (State::Queued, Event::Started) => State::Planning,
        (State::Planning, Event::PlanReady) => State::WaitingForYou(Ask::Plan),
        (State::WaitingForYou(Ask::Plan), Event::PlanApproved) => State::Building,
        (State::Building, Event::BuildPassed) => State::Review,
        (State::Review, Event::ReviewMerge) => State::WaitingForYou(Ask::Merge),
        (State::Review, Event::ReviewChanges) => State::Building,
        (State::Building, Event::FixFailed { attempt }) => {
            if attempt >= FIX_ATTEMPTS {
                State::Stuck
            } else {
                State::Building
            }
        }
        (State::Review | State::WaitingForYou(Ask::Merge), Event::Merged) => State::Done,
        (s, Event::LimitHit { .. } | Event::Park) => match s.resumable() {
            Some(r) => State::Parked(r),
            None => return Err(refused),
        },
        (State::WaitingForYou(Ask::Plan), Event::PlanEdited) => State::Planning,
        (State::WaitingForYou(Ask::Plan), Event::SplitApproved) => State::Split,
        (State::Split, Event::ChildrenDone) => State::Done,
        (State::Queued, Event::Refused) => State::Blocked(Resume::Queued),
        (State::Planning | State::WaitingForYou(Ask::Plan), Event::Refused) => {
            State::Blocked(Resume::Planning)
        }
        (State::Parked(r), Event::LimitReset) => r.state(),
        (s, Event::Question) => match s.resumable() {
            Some(Resume::Queued) | None => return Err(refused),
            Some(r) => State::Blocked(r),
        },
        (State::Blocked(r), Event::Answered) => r.state(),
        (s, Event::Closed) if !s.is_terminal() => State::Closed,
        (s, Event::Stop) if !s.is_terminal() && s != State::Proposed && s != State::Stuck => {
            State::Stuck
        }
        _ => return Err(refused),
    };
    Ok(next)
}

#[cfg(test)]
mod tests {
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
        ]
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
                State::Stuck,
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

    const OK_PAIRS: usize = 73;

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
    fn two_failed_fixes_make_the_item_stuck() {
        let first = transition(State::Building, Event::FixFailed { attempt: 1 });
        assert_eq!(first, Ok(State::Building));
        let second = transition(State::Building, Event::FixFailed { attempt: 2 });
        assert_eq!(second, Ok(State::Stuck));
        let third = transition(State::Building, Event::FixFailed { attempt: 3 });
        assert_eq!(third, Ok(State::Stuck));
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
}
