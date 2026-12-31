use crate::bots_build_budget::BUDGET_PARK_MS;
use crate::bots_checks_here::{LEFTOVER, NEEDS_NETWORK, SLOW_HERE};
use crate::github_watch::read::{KEY_DENIED, KEY_HELD, KEY_INVALID, NO_APP, VAULT_OFF};
use notchling_work::bots::Detail;
use notchling_work::github::{passes, Error};

pub const OUTSIDE_PARK_MS: i64 = 5 * 60_000;
pub const SLOW_PARK_MS: i64 = 6 * 60 * 60_000;
pub const GITHUB_DOWN: &str = "github_down";
pub const PULL_CLOSED: &str = "pull_closed";
pub const CHECK_TIMEOUT: &str = "check_timeout";
pub const CHECKS_FORBIDDEN: &str = "checks_forbidden";
pub const STATUSES_FORBIDDEN: &str = "statuses_forbidden";
pub const TOO_LARGE: &str = "too_large";
pub const UNSAVED: &str = "unsaved";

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
        UNSAVED => (Detail::Unsaved, BUDGET_PARK_MS),
        NEEDS_NETWORK => (Detail::NeedsNetwork, OUTSIDE_PARK_MS),
        SLOW_HERE => (Detail::SlowHere, SLOW_PARK_MS),
        LEFTOVER => (Detail::Leftover, BUDGET_PARK_MS),
        "worker_unconfirmed" => (Detail::NoMachine, OUTSIDE_PARK_MS),
        _ => return None,
    };
    Some(Outside { detail, wait_ms })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lasting {
    Key,
    Access,
    Checks,
    Statuses,
    Closed,
    Slow,
    Large,
}

pub fn lasting(reason: &str) -> Option<Lasting> {
    match reason {
        "key_denied" | "key_invalid" | "no_app_id" | "github_auth" => Some(Lasting::Key),
        "git_denied" | "git_no_repo" | "github_forbidden" | "github_not_found" => {
            Some(Lasting::Access)
        }
        CHECKS_FORBIDDEN => Some(Lasting::Checks),
        STATUSES_FORBIDDEN => Some(Lasting::Statuses),
        PULL_CLOSED => Some(Lasting::Closed),
        CHECK_TIMEOUT => Some(Lasting::Slow),
        TOO_LARGE => Some(Lasting::Large),
        _ => None,
    }
}

pub fn unread(error: &Error) -> Option<&'static str> {
    match error {
        Error::Unavailable(VAULT_OFF) => Some("vault_off"),
        Error::Unavailable(KEY_HELD) => Some("key_not_released"),
        Error::Unavailable(KEY_DENIED) => Some("key_denied"),
        Error::Unavailable(KEY_INVALID) => Some("key_invalid"),
        Error::Unavailable(NO_APP) => Some("no_app_id"),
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
            ("unsaved", Detail::Unsaved),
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
    fn what_waiting_does_not_change_is_never_an_outside_cause() {
        for (reason, why) in [
            ("key_denied", Lasting::Key),
            ("key_invalid", Lasting::Key),
            ("no_app_id", Lasting::Key),
            ("github_auth", Lasting::Key),
            ("git_denied", Lasting::Access),
            ("git_no_repo", Lasting::Access),
            ("github_forbidden", Lasting::Access),
            ("github_not_found", Lasting::Access),
            ("checks_forbidden", Lasting::Checks),
            ("statuses_forbidden", Lasting::Statuses),
            ("pull_closed", Lasting::Closed),
            ("check_timeout", Lasting::Slow),
            ("too_large", Lasting::Large),
        ] {
            assert_eq!(lasting(reason), Some(why), "{reason}");
            assert_eq!(outside(reason), None, "{reason}");
        }
        assert_eq!(lasting("branch_moved"), None);
    }

    #[test]
    fn a_read_that_failed_names_its_cause() {
        for (error, reason) in [
            (Error::Unavailable(VAULT_OFF), Some("vault_off")),
            (Error::Unavailable(KEY_HELD), Some("key_not_released")),
            (Error::Unavailable(KEY_DENIED), Some("key_denied")),
            (Error::Unavailable(KEY_INVALID), Some("key_invalid")),
            (Error::Unavailable(NO_APP), Some("no_app_id")),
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
