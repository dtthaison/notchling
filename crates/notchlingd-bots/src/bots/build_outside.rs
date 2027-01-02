use crate::bots_build_budget::BUDGET_PARK_MS;
use crate::bots_checks_here::{
    DISK_FULL, FETCH_FAILED, LEFTOVER, NEEDS_NETWORK, NEEDS_PACKAGES, OLD_CACHE, RUNNER_ERROR,
    SLOW_HERE, SLOW_STEPS, TOO_BIG_HERE,
};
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
pub const STORE_UNREAD: &str = "store_unread";
pub const BOT_LEVEL: &str = "bot_level";
pub const SECRET_IN_CHANGE: &str = "secret_in_change";
pub const CI_TIMEOUT: &str = "ci_timeout";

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
        UNSAVED | STORE_UNREAD => (Detail::Unsaved, BUDGET_PARK_MS),
        NEEDS_NETWORK => (Detail::NeedsNetwork, OUTSIDE_PARK_MS),
        slow if slow.starts_with(SLOW_HERE) => (Detail::SlowHere, SLOW_PARK_MS),
        LEFTOVER => (Detail::Leftover, BUDGET_PARK_MS),
        RUNNER_ERROR | FETCH_FAILED | OLD_CACHE => (Detail::NoMachine, BUDGET_PARK_MS),
        DISK_FULL => (Detail::LowDisk, BUDGET_PARK_MS),
        "worker_unconfirmed" => (Detail::NoMachine, OUTSIDE_PARK_MS),
        _ => return None,
    };
    Some(Outside { detail, wait_ms })
}

pub fn most_parks(reason: &str) -> Option<(&str, u32)> {
    match reason {
        slow if slow.starts_with(SLOW_HERE) => Some((SLOW_HERE, 2)),
        FETCH_FAILED => Some((reason, 2)),
        RUNNER_ERROR | DISK_FULL => Some((reason, 3)),
        _ => None,
    }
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
    SlowHere(&'static str),
    TooBigHere,
    Runner,
    Disk,
    Fetch,
    Packages,
    Secret,
    Ci,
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
        TOO_BIG_HERE => Some(Lasting::TooBigHere),
        RUNNER_ERROR => Some(Lasting::Runner),
        DISK_FULL => Some(Lasting::Disk),
        FETCH_FAILED => Some(Lasting::Fetch),
        NEEDS_PACKAGES => Some(Lasting::Packages),
        SECRET_IN_CHANGE => Some(Lasting::Secret),
        CI_TIMEOUT => Some(Lasting::Ci),
        slow => SLOW_STEPS
            .iter()
            .find(|(_, known)| *known == slow)
            .map(|(_, known)| Lasting::SlowHere(known)),
    }
}

pub fn unread(error: &Error) -> Option<&'static str> {
    match error {
        Error::Unavailable(VAULT_OFF) => Some("vault_off"),
        Error::Unavailable(KEY_HELD) => Some("key_not_released"),
        Error::Unavailable(KEY_DENIED) => Some("key_denied"),
        Error::Unavailable(KEY_INVALID) => Some("key_invalid"),
        Error::Unavailable(NO_APP) => Some("no_app_id"),
        Error::Forbidden => Some("github_forbidden"),
        Error::NotFound => Some("github_not_found"),
        Error::RateLimited(_) | Error::Status(429) => Some("github_rate"),
        error if passes(error) => Some(GITHUB_DOWN),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots_checks_here::slow_here;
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
            ("store_unread", Detail::Unsaved),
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
            ("secret_in_change", Lasting::Secret),
            ("ci_timeout", Lasting::Ci),
        ] {
            assert_eq!(lasting(reason), Some(why), "{reason}");
            assert_eq!(outside(reason), None, "{reason}");
        }
        assert_eq!(lasting("branch_moved"), None);
    }

    #[test]
    fn what_fails_on_this_mac_waits_a_set_number_of_times_and_then_has_words() {
        let slow = slow_here("full");
        for (reason, parks, detail, why) in [
            (slow, 2, Detail::SlowHere, Lasting::SlowHere(slow)),
            (FETCH_FAILED, 2, Detail::NoMachine, Lasting::Fetch),
            (RUNNER_ERROR, 3, Detail::NoMachine, Lasting::Runner),
            (DISK_FULL, 3, Detail::LowDisk, Lasting::Disk),
        ] {
            assert_eq!(most_parks(reason).map(|m| m.1), Some(parks), "{reason}");
            assert_eq!(outside(reason).map(|o| o.detail), Some(detail), "{reason}");
            assert_eq!(lasting(reason), Some(why), "{reason}");
        }
        for reason in [
            NEEDS_NETWORK,
            OLD_CACHE,
            LEFTOVER,
            GITHUB_DOWN,
            "vault_off",
            UNSAVED,
        ] {
            assert_eq!(most_parks(reason), None, "{reason}");
            assert_eq!(lasting(reason), None, "{reason}");
        }
        assert_eq!(lasting(TOO_BIG_HERE), Some(Lasting::TooBigHere));
        assert_eq!(outside(TOO_BIG_HERE), None);
        assert_eq!(lasting(NEEDS_PACKAGES), Some(Lasting::Packages));
        assert_eq!(outside(NEEDS_PACKAGES), None);
        for step in ["base", "repro_main", "repro_branch", "full", "docs"] {
            assert_eq!(most_parks(slow_here(step)).map(|m| m.0), Some(SLOW_HERE));
            assert_ne!(slow_here(step), SLOW_HERE, "{step}");
        }
        assert_eq!(slow_here("odd"), SLOW_HERE);
        assert_eq!(lasting(SLOW_HERE), Some(Lasting::SlowHere(SLOW_HERE)));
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
            (Error::NotFound, Some("github_not_found")),
            (Error::Forbidden, Some("github_forbidden")),
            (Error::Unreadable("x"), None),
        ] {
            assert_eq!(unread(&error), reason, "{error:?}");
        }
    }
}
