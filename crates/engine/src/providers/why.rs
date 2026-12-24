use notchling_events::kinds::accounts::AccountCause;
use notchling_events::kinds::choices::LimitWindow;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchWhy {
    pub cause: AccountCause,
    pub window: Option<LimitWindow>,
    pub used_pct: Option<f64>,
}

impl SwitchWhy {
    pub const USER: SwitchWhy = SwitchWhy::of(AccountCause::User);
    pub const MOVE_ALL: SwitchWhy = SwitchWhy::of(AccountCause::MoveAll);
    pub const OTHER: SwitchWhy = SwitchWhy::of(AccountCause::Other);

    pub const fn of(cause: AccountCause) -> SwitchWhy {
        SwitchWhy {
            cause,
            window: None,
            used_pct: None,
        }
    }

    pub fn limit(window: Option<LimitWindow>, used_pct: Option<f64>) -> SwitchWhy {
        SwitchWhy {
            cause: AccountCause::LimitAuto,
            window,
            used_pct,
        }
    }
}
