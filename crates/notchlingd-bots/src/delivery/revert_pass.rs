use notchling_work::delivery::train::types::{Member, ReadyPull, Standing};

#[derive(Clone, Debug)]
pub(super) struct Pass {
    pub(super) number: u64,
    pub(super) head: String,
    pub(super) granted: bool,
    pub(super) level_ok: bool,
}

impl Pass {
    pub(super) fn is(&self, number: u64, head: &str) -> bool {
        self.number == number && self.head == head
    }

    pub(super) fn allows(&self, member: &Member) -> bool {
        self.granted && self.is(member.number, &member.head)
    }

    pub(super) fn lands(&self, members: &[Member]) -> bool {
        self.level_ok && matches!(members, [only] if self.is(only.number, &only.head))
    }

    pub(super) fn opens(&self) -> bool {
        self.level_ok
    }

    pub(super) fn keep_only(&self, pulls: &mut Vec<ReadyPull>) {
        pulls.retain(|p| self.is(p.number, &p.head));
    }

    pub(super) fn others(&self, pulls: &[ReadyPull]) -> Vec<ReadyPull> {
        pulls
            .iter()
            .filter(|p| p.number != self.number)
            .cloned()
            .collect()
    }

    pub(super) fn mark_ready(&self, pulls: &mut [ReadyPull]) {
        for pull in pulls.iter_mut().filter(|p| self.is(p.number, &p.head)) {
            pull.alone = true;
            if self.granted {
                pull.approved_at_head = true;
                pull.gate_ok = true;
            }
        }
    }

    pub(super) fn mark_standing(&self, seen: &mut [Standing]) {
        for standing in seen.iter_mut().filter(|s| self.is(s.number, &s.head)) {
            if self.granted && !standing.changes_requested {
                standing.approved_at_head = true;
            }
        }
    }
}
