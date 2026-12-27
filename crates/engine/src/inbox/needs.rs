use super::model::{ActionId, Item, Kind, OutcomeState, State, DISK_LOW_ID_PREFIX};

pub const NEVER_ENDS_KEY: &str = "never_ends";

const NOTICES_THAT_WAIT: [&str; 18] = [
    "bot-action:",
    "bot-build:stuck:",
    "bot-build:waiting-",
    "bot-plan:",
    "bot-reminder:",
    "bot-secret-leak:",
    "bot-setup:",
    "bot-stop:",
    "bots-channel-pair-",
    "checks-upgrade-pull:",
    "delegate-stuck:",
    "delivery-train:broken:",
    "delivery-train:held:",
    "github-app-missing:",
    "github-watch:signed-out:",
    "grant-wait:",
    "log-warning:",
    "pr-merge:",
];

const NOTICES_THAT_INFORM: [&str; 4] = [
    "github-app-extra:",
    "open-files",
    "switch-off:",
    DISK_LOW_ID_PREFIX,
];

const NOTICES_WITH_A_REASON: [&str; 2] = ["verify-post-notice:", "work-status-notice:"];

const REASONS_THAT_WAIT: [&str; 6] = [
    "credentials",
    "failed",
    "no-app",
    "paused",
    "permission",
    "token",
];

impl Item {
    pub fn needs_user(&self) -> bool {
        let applying = self
            .outcome
            .as_ref()
            .is_some_and(|outcome| outcome.state == OutcomeState::Applying);
        if self.state != State::Open || applying {
            return false;
        }
        if self.is_blocking() {
            return true;
        }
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
            Kind::ActionFailed => self.offers_a_decision(),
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

    fn notice_needs_user(&self) -> bool {
        let id = self.id_where_raised();
        if NOTICES_THAT_WAIT
            .iter()
            .any(|prefix| id.starts_with(prefix))
        {
            return true;
        }
        if NOTICES_THAT_INFORM
            .iter()
            .any(|prefix| id.starts_with(prefix))
        {
            return false;
        }
        let reason = NOTICES_WITH_A_REASON
            .iter()
            .find_map(|prefix| id.strip_prefix(prefix))
            .and_then(|rest| rest.split(':').nth(1));
        reason.is_some_and(|reason| REASONS_THAT_WAIT.contains(&reason)) || self.offers_a_decision()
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
