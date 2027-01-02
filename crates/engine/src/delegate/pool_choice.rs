use super::{Asker, PoolAccount, Ranking, Seat};
use crate::delegate::choice::learn::UNKNOWN_KEPT;
use crate::delegate::choice::{
    choose, plain_usual, Closed, Decision, Job, Kept, Offer, Seat as Place, Seen, Usual, Wait,
};
use crate::delegate::options::Tool;
use crate::delegate::record::PlanUse;
use crate::delegate::role_models::why_chosen;
use crate::delegate::target;

const ANY: &str = "";

impl PoolAccount {
    pub(in crate::delegate) fn closed(&self, tool: Tool, model: &str, now: f64) -> Option<Closed> {
        if self.off {
            return Some(Closed::Off);
        }
        if !self.reachable || self.signed_out || self.login_failed {
            return Some(Closed::SignedOut);
        }
        if self.held {
            return Some(Closed::Until(None));
        }
        self.blocked_until(tool, model, now)
            .map(|at| Closed::Until(Some(at)))
    }

    pub(in crate::delegate) fn may_have_room(&self, tool: Tool, model: &str, now: f64) -> bool {
        let closed = self.closed(tool, model, now);
        !matches!(closed, Some(Closed::Off | Closed::SignedOut))
    }

    pub(in crate::delegate) fn plan_use(&self, tool: Tool, model: &str) -> Option<PlanUse> {
        let model = target::spends(tool, model);
        let [session, week] = self.both_windows(tool, model);
        (session.is_some() || week.is_some()).then(|| PlanUse {
            account: self.id.clone(),
            pool: self.pool_of(tool, model),
            session: session.map(|window| window.used),
            week: week.map(|window| window.used),
            session_resets_at: session.and_then(|window| window.resets_at),
            week_resets_at: week.and_then(|window| window.resets_at),
            chat: false,
            read_at: self.read_at,
        })
    }

    pub(in crate::delegate) fn place(
        &self,
        tool: Tool,
        offer: Offer,
        usual: &Usual,
        now: f64,
    ) -> Place {
        let model = target::spends(tool, &offer.model);
        let [session, week] = self.both_windows(tool, model);
        let jobs = f64::from(self.jobs);
        Place {
            id: self.id.clone(),
            tool: tool.raw().to_string(),
            pool: self.pool_of(tool, model),
            session,
            week,
            running: self.jobs,
            held_session: usual.mark.in_session().times(jobs),
            held_week: usual.mark.in_week().times(jobs),
            most: self.most_jobs(tool, model),
            closed: self.closed(tool, model, now),
            offers: vec![offer],
            ..Place::default()
        }
    }
}

pub(super) fn rank(tool: Tool, accounts: &[PoolAccount], asker: Asker<'_>, now: f64) -> Ranking {
    let usual = plain_usual(asker.model);
    let places: Vec<Place> = accounts
        .iter()
        .map(|account| {
            let offer = Offer {
                model: asker.model.to_string(),
                roles: vec![ANY.to_string()],
                ..Offer::default()
            };
            let main = account.active || asker.caller == Some(account.id.as_str());
            Place {
                main,
                chat: if main {
                    Kept::Share(UNKNOWN_KEPT)
                } else {
                    Kept::Nothing
                },
                ..account.place(tool, offer, &usual, now)
            }
        })
        .collect();
    let job = Job {
        role: ANY.to_string(),
        known_only: asker.caps.strict,
        usual: vec![usual],
        ..Job::default()
    };
    let chosen = choose(&job, &places, now);
    let (best, next_reset) = match chosen.decision {
        Decision::Take { seat, why, .. } => {
            let account = &accounts[seat];
            let reason = crate::words::delegate::choice_reason(
                &account.usage_text(tool, asker.model),
                &why_chosen(why, now),
            );
            let seat = Seat {
                id: account.id.clone(),
                label: account.label.clone(),
                active: account.active,
                reason,
                skipped: Vec::new(),
            };
            (Some(seat), None)
        }
        Decision::Wait(Wait::Reset(at)) => (None, Some(at)),
        Decision::Wait(_) => (None, None),
        Decision::Nobody => (None, None),
    };
    let count =
        |wanted: fn(&Seen) -> bool| chosen.looked.iter().filter(|one| wanted(&one.seen)).count();
    Ranking {
        best,
        next_reset,
        capped: count(|seen| matches!(seen, Seen::Busy | Seen::Crowded)) > 0,
        only_off: !accounts.is_empty() && count(|seen| *seen == Seen::Off) == accounts.len(),
    }
}

#[cfg(test)]
#[path = "pool_choice_tests.rs"]
mod tests;
