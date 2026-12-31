use serde::{Deserialize, Serialize};
use std::fmt;

pub const FIX_ATTEMPTS: u32 = 2;
pub const STEP_UPS: u32 = 1;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    Writing,
    CheckingRepro,
    Checking,
    Preparing,
    Fixing,
    StepUp,
    Reviewing,
    ReReviewing,
    Publishing,
    Ci,
    Ready,
    Limit,
    Budget,
    Wip,
    NoMachine,
    LowDisk,
    LowMemory,
    SlowHere,
    Leftover,
    VaultOff,
    NeedsNetwork,
    Unsaved,
    CiRed,
    TooBig,
    Protected,
    ReproUnclear,
    ReviewSplit,
}

impl Detail {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Writing => "writing",
            Self::CheckingRepro => "checking_repro",
            Self::Checking => "checking",
            Self::Preparing => "preparing",
            Self::Fixing => "fixing",
            Self::StepUp => "step_up",
            Self::Reviewing => "reviewing",
            Self::ReReviewing => "re_reviewing",
            Self::Publishing => "publishing",
            Self::Ci => "ci",
            Self::Ready => "ready",
            Self::Limit => "limit",
            Self::Budget => "budget",
            Self::Wip => "wip",
            Self::NoMachine => "no_machine",
            Self::LowDisk => "low_disk",
            Self::LowMemory => "low_memory",
            Self::SlowHere => "slow_here",
            Self::Leftover => "leftover",
            Self::VaultOff => "vault_off",
            Self::NeedsNetwork => "needs_network",
            Self::Unsaved => "unsaved",
            Self::CiRed => "ci_red",
            Self::TooBig => "too_big",
            Self::Protected => "protected",
            Self::ReproUnclear => "repro_unclear",
            Self::ReviewSplit => "review_split",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "writing" => Some(Self::Writing),
            "checking_repro" => Some(Self::CheckingRepro),
            "checking" => Some(Self::Checking),
            "preparing" => Some(Self::Preparing),
            "fixing" => Some(Self::Fixing),
            "step_up" => Some(Self::StepUp),
            "reviewing" => Some(Self::Reviewing),
            "re_reviewing" => Some(Self::ReReviewing),
            "publishing" => Some(Self::Publishing),
            "ci" => Some(Self::Ci),
            "ready" => Some(Self::Ready),
            "limit" => Some(Self::Limit),
            "budget" => Some(Self::Budget),
            "wip" => Some(Self::Wip),
            "no_machine" => Some(Self::NoMachine),
            "low_disk" => Some(Self::LowDisk),
            "low_memory" => Some(Self::LowMemory),
            "slow_here" => Some(Self::SlowHere),
            "leftover" => Some(Self::Leftover),
            "vault_off" => Some(Self::VaultOff),
            "needs_network" => Some(Self::NeedsNetwork),
            "unsaved" => Some(Self::Unsaved),
            "ci_red" => Some(Self::CiRed),
            "too_big" => Some(Self::TooBig),
            "protected" => Some(Self::Protected),
            "repro_unclear" => Some(Self::ReproUnclear),
            "review_split" => Some(Self::ReviewSplit),
            _ => None,
        }
    }

    pub fn waits_for(self) -> Option<Ask> {
        match self {
            Self::CiRed => Some(Ask::Merge),
            Self::TooBig | Self::Protected | Self::ReproUnclear | Self::ReviewSplit => {
                Some(Ask::Plan)
            }
            _ => None,
        }
    }

    pub fn fits(self, state: State) -> bool {
        match self {
            Self::Writing
            | Self::CheckingRepro
            | Self::Checking
            | Self::Preparing
            | Self::Fixing
            | Self::StepUp => {
                matches!(state, State::Building)
            }
            Self::Reviewing | Self::ReReviewing | Self::Publishing | Self::Ci => {
                matches!(state, State::Review)
            }
            Self::Ready => matches!(state, State::WaitingForYou(Ask::Merge)),
            Self::Limit
            | Self::Budget
            | Self::Wip
            | Self::NoMachine
            | Self::LowDisk
            | Self::LowMemory
            | Self::SlowHere
            | Self::Leftover
            | Self::VaultOff
            | Self::NeedsNetwork
            | Self::Unsaved => matches!(state, State::Parked(_)),
            Self::CiRed
            | Self::TooBig
            | Self::Protected
            | Self::ReproUnclear
            | Self::ReviewSplit => matches!(state, State::WaitingForYou(_)),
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
    Step(Detail),
    NeedsYou(Detail),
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
    PlanKept,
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
            Event::Step(_) => "step",
            Event::NeedsYou(_) => "needs_you",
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
            Event::PlanKept => "plan_kept",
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
        (State::Queued, Event::PlanKept) => State::Building,
        (State::Planning, Event::PlanReady) => State::WaitingForYou(Ask::Plan),
        (State::WaitingForYou(Ask::Plan), Event::PlanApproved) => State::Building,
        (State::Building, Event::BuildPassed) => State::Review,
        (s @ (State::Building | State::Review), Event::Step(detail)) if detail.fits(s) => s,
        (State::Building | State::Review, Event::NeedsYou(detail)) => match detail.waits_for() {
            Some(ask) => State::WaitingForYou(ask),
            None => return Err(refused),
        },
        (State::Review, Event::ReviewMerge) => State::WaitingForYou(Ask::Merge),
        (State::Review, Event::ReviewChanges) => State::Building,
        (State::Building, Event::FixFailed { attempt }) => {
            if attempt >= FIX_ATTEMPTS + STEP_UPS {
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
#[path = "machine_tests.rs"]
mod tests;
