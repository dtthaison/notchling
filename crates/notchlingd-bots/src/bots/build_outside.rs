use crate::bots_build_budget::BUDGET_PARK_MS;
use crate::github_watch::read::{KEY_HELD, VAULT_OFF};
use notchling_work::bots::Detail;
use notchling_work::github::{passes, Error};

pub const OUTSIDE_PARK_MS: i64 = 5 * 60_000;
pub const GITHUB_DOWN: &str = "github_down";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outside {
    pub detail: Detail,
    pub wait_ms: i64,
}

pub fn outside(reason: &str) -> Option<Outside> {
    let (detail, wait_ms) = match reason {
        "vault_off" | "vault_unavailable" | "key_unavailable" => {
            (Detail::VaultOff, OUTSIDE_PARK_MS)
        }
        "key_not_released" => (Detail::VaultOff, BUDGET_PARK_MS),
        GITHUB_DOWN | "github_rate" | "git_offline" => (Detail::NeedsNetwork, OUTSIDE_PARK_MS),
        "worker_unconfirmed" => (Detail::NoMachine, OUTSIDE_PARK_MS),
        _ => return None,
    };
    Some(Outside { detail, wait_ms })
}

pub fn unread(error: &Error) -> Option<&'static str> {
    match error {
        Error::Unavailable(VAULT_OFF) => Some("vault_off"),
        Error::Unavailable(KEY_HELD) => Some("key_not_released"),
        Error::RateLimited(_) | Error::Status(429) => Some("github_rate"),
        error if passes(error) => Some(GITHUB_DOWN),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_work::github::Backoff;

    #[test]
    fn only_what_the_builder_cannot_change_is_an_outside_cause() {
        for (reason, detail) in [
            ("vault_off", Detail::VaultOff),
            ("key_not_released", Detail::VaultOff),
            ("key_unavailable", Detail::VaultOff),
            ("github_down", Detail::NeedsNetwork),
            ("github_rate", Detail::NeedsNetwork),
            ("git_offline", Detail::NeedsNetwork),
            ("worker_unconfirmed", Detail::NoMachine),
        ] {
            assert_eq!(outside(reason).map(|o| o.detail), Some(detail), "{reason}");
        }
        for reason in [
            "branch_moved",
            "pull_moved",
            "key_denied",
            "github_write",
            "github_forbidden",
            "publish_git",
            "protected_path",
        ] {
            assert_eq!(outside(reason), None, "{reason}");
        }
    }

    #[test]
    fn a_read_that_failed_names_its_cause() {
        for (error, reason) in [
            (Error::Unavailable(VAULT_OFF), Some("vault_off")),
            (Error::Unavailable(KEY_HELD), Some("key_not_released")),
            (Error::Unavailable("gh"), Some("github_down")),
            (Error::Server(502), Some("github_down")),
            (Error::Timeout, Some("github_down")),
            (Error::RateLimited(Backoff::NONE), Some("github_rate")),
            (Error::NotFound, None),
            (Error::Forbidden, None),
            (Error::Unreadable("x"), None),
        ] {
            assert_eq!(unread(&error), reason, "{error:?}");
        }
    }
}
