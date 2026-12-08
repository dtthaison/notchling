use super::types::ReadyPull;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotReady {
    Draft,
    NotApproved,
    GateNotPassed,
    ChecksNotGreen,
    NoMergeBase,
}

impl NotReady {
    pub fn as_str(&self) -> &'static str {
        match self {
            NotReady::Draft => "draft",
            NotReady::NotApproved => "not_approved",
            NotReady::GateNotPassed => "gate_not_passed",
            NotReady::ChecksNotGreen => "checks_not_green",
            NotReady::NoMergeBase => "no_merge_base",
        }
    }
}

pub fn eligible(p: &ReadyPull) -> Result<(), NotReady> {
    if p.draft {
        return Err(NotReady::Draft);
    }
    if !p.approved_at_head {
        return Err(NotReady::NotApproved);
    }
    if !p.gate_ok {
        return Err(NotReady::GateNotPassed);
    }
    if !p.checks_green {
        return Err(NotReady::ChecksNotGreen);
    }
    if !p.base_resolvable {
        return Err(NotReady::NoMergeBase);
    }
    Ok(())
}
