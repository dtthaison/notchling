use super::model::{
    ActionId, Item, Kind, OutcomeState, State, CHECKS_SETUP_ID_PREFIX, DISK_LOW_ID_PREFIX,
};

pub const NEVER_ENDS_KEY: &str = "never_ends";

const NOTICES_THAT_INFORM: [&str; 26] = [
    "bot-budget-unknown:",
    "bot-budget:",
    "bot-build:parked-",
    "bot-digest:",
    "bot-limit:",
    "bot-review-failed:",
    "bot-secret-ending:",
    "bot-secret-own:",
    "bot-unreadable:",
    "bots-channel-paired-",
    "checks-nightly:",
    CHECKS_SETUP_ID_PREFIX,
    "delegate-claude:",
    "delivery-train:landed:",
    "github-app-extra:",
    "github-watch:capped:",
    "github-watch:slowed:",
    "install-auto:",
    "invite-joined:",
    "machine-update:",
    "open-files",
    "routine-",
    "switch-off:",
    "verify-digest:",
    "work-status-digest:",
    DISK_LOW_ID_PREFIX,
];

const MOVE_ANNOUNCED_PREFIX: &str = "cluster-move-";

const NOTICES_WITH_A_REASON: [&str; 2] = ["verify-post-notice:", "work-status-notice:"];

const REASONS_THAT_INFORM: [&str; 5] = ["cards", "comments", "labels", "limit", "status"];

const FAILURES_THAT_INFORM: [&str; 1] = ["checks-gate-slow:"];

impl Item {
    pub fn needs_user(&self) -> bool {
        if self.state != State::Open || self.is_applying() {
            return false;
        }
        self.is_blocking() || self.verdict()
    }

    pub fn counts_with_no_button(&self) -> bool {
        matches!(self.kind, Kind::Notice | Kind::ActionFailed)
            && self.actions.is_empty()
            && self.needs_user()
    }

    pub fn is_applying(&self) -> bool {
        self.outcome
            .as_ref()
            .is_some_and(|outcome| outcome.state == OutcomeState::Applying)
    }

    pub fn verdict(&self) -> bool {
        self.needs_you.unwrap_or_else(|| self.judged())
    }

    fn judged(&self) -> bool {
        match self.kind {
            Kind::SecretApproval
            | Kind::SecretRequest
            | Kind::SettingChange
            | Kind::Consent
            | Kind::Question
            | Kind::SessionWaits
            | Kind::NodeJoin
            | Kind::LoginNeeded
            | Kind::PausedStep
            | Kind::OutboxUnsent
            | Kind::PrimaryUnreachable
            | Kind::NoPrimary
            | Kind::PrimaryBack => true,
            Kind::LimitNotice | Kind::Failover | Kind::VersionCheckFailed | Kind::VersionDrift => {
                false
            }
            Kind::ActionFailed => !self.listed(&FAILURES_THAT_INFORM),
            Kind::ShellStuck => self.never_ends(),
            Kind::Notice => self.notice_needs_user(),
        }
    }

    pub fn offers_a_decision(&self) -> bool {
        self.actions
            .iter()
            .any(|action| action.id != ActionId::Done)
    }

    pub fn never_ends(&self) -> bool {
        self.open
            .as_ref()
            .and_then(|open| open.get(NEVER_ENDS_KEY))
            .and_then(serde_json::Value::as_bool)
            == Some(true)
    }

    fn listed(&self, prefixes: &[&str]) -> bool {
        let id = self.id_where_raised();
        prefixes.iter().any(|prefix| id.starts_with(prefix))
    }

    fn notice_needs_user(&self) -> bool {
        let id = self.id_where_raised();
        let announced_move = id
            .strip_prefix(MOVE_ANNOUNCED_PREFIX)
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()));
        if announced_move || self.listed(&NOTICES_THAT_INFORM) {
            return false;
        }
        let reason = NOTICES_WITH_A_REASON
            .iter()
            .find_map(|prefix| id.strip_prefix(prefix))
            .and_then(|rest| rest.split(':').nth(1));
        match reason {
            Some(reason) if REASONS_THAT_INFORM.contains(&reason) => self.offers_a_decision(),
            _ => true,
        }
    }

    fn id_where_raised(&self) -> &str {
        self.source
            .node
            .as_deref()
            .and_then(|node| self.id.strip_prefix(node))
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(&self.id)
    }
}

#[cfg(test)]
#[path = "needs_tests.rs"]
mod tests;
