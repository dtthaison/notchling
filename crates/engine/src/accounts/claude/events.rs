use super::{ClaudeAccounts, SwitchWhy};
use notchling_events::field::Percent;
use notchling_events::kinds::accounts::{
    AccountLogin, AccountSwitched, LaneAction, LaneChanged, LoginAction,
};
use notchling_events::kinds::choices::{DoneOrFailed, Provider};
use notchling_events::spec::Outcome;
use notchling_events::{Account, Event, Lane, Ref};

fn outcome(result: DoneOrFailed) -> Outcome {
    match result {
        DoneOrFailed::Done => Outcome::Ok,
        _ => Outcome::Failed,
    }
}

impl ClaudeAccounts {
    pub(super) fn push_switch(&self, from: Option<&str>, to: &str, why: &SwitchWhy) {
        self.env.events.push(Event::new(
            &AccountSwitched {
                provider: Provider::Claude,
                from: from.map(Ref::<Account>::new),
                to: Ref::<Account>::new(to),
                cause: why.cause,
                window: why.window,
                used_pct: why
                    .used_pct
                    .map(|p| Percent::new(p.max(0.0).round() as u64)),
                result: DoneOrFailed::Done,
            },
            Outcome::Ok,
            self.now(),
        ));
    }

    pub(super) fn push_login(&self, account: &str, action: LoginAction, result: DoneOrFailed) {
        self.env.events.push(Event::new(
            &AccountLogin {
                provider: Provider::Claude,
                account: Ref::<Account>::new(account),
                action,
                result,
            },
            outcome(result),
            self.now(),
        ));
    }

    pub(super) fn push_lane(&self, lane: &str, action: LaneAction, account: Option<&str>) {
        self.env.events.push(Event::new(
            &LaneChanged {
                lane: Ref::<Lane>::new(lane),
                action,
                account: account.map(Ref::<Account>::new),
                holder: None,
            },
            Outcome::Ok,
            self.now(),
        ));
    }
}
