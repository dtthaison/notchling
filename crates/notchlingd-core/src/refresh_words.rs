use notchling_engine::accounts::antigravity::cli_usage::RefreshError;
use notchling_engine::providers::RefreshFailure;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::Value;

pub(crate) fn words(code: &str) -> &'static str {
    match RefreshError::from_code(code) {
        Some(RefreshError::NoAgy) => "agy isn't installed on this Mac.",
        Some(RefreshError::AgyTooOld) => "The agy here is too old to read limits. Update it.",
        Some(RefreshError::SignIn) => {
            "Antigravity wouldn't accept the saved sign-in for that account."
        }
        Some(RefreshError::NotEligible) => "Antigravity says that account can't read its limits.",
        Some(RefreshError::ApiKey) => "agy was set up with an API key, so it has no limits to read.",
        Some(RefreshError::Network) => "agy couldn't reach Antigravity. Check the network.",
        Some(RefreshError::Timeout) => "agy took too long, so the read was stopped.",
        Some(RefreshError::TurnStarted) => {
            "agy started a chat instead of reading limits, so Refresh is off until Notchling restarts."
        }
        Some(RefreshError::WrongAccount) => {
            "agy signed in as a different account, so nothing was stored."
        }
        Some(RefreshError::LiveChanged) => {
            "The login in use changed during the read, so nothing was stored."
        }
        Some(RefreshError::NotIsolated) => {
            "This agy didn't keep to its private folder in a test, so Refresh stays off for it until agy is updated."
        }
        Some(RefreshError::NoLiveLogin) => {
            "Sign in to Antigravity on this Mac first, so Notchling can check that agy keeps to its private folder."
        }
        Some(RefreshError::UnsupportedOs) => "Refresh needs a Mac or Linux machine. It can't run on Windows.",
        Some(RefreshError::InUse) => "That account is, or just was, in use by agy.",
        Some(RefreshError::Busy) => "Another account change or read is under way.",
        Some(RefreshError::Cooldown) => "That account was read a moment ago. Try again in a minute.",
        Some(RefreshError::BadOutput) => "agy answered with something Notchling can't read.",
        Some(RefreshError::Active) => "That account is in use, so its limits are read live.",
        Some(RefreshError::NoAccount) => "No account here has that id.",
        Some(RefreshError::Cancelled) => "The read was stopped because the accounts changed.",
        Some(RefreshError::Failed) | None => "The read failed.",
    }
}

pub(crate) fn refused(code: &str) -> ApiError {
    ApiError::new(ErrorCode::Failed, words(code)).with_reason(code)
}

pub(crate) fn card_failure(code: &str, trace: Option<&Value>) -> crate::consent_failure::Failure {
    let mut failure = crate::consent_failure::Failure::new(code, words(code));
    failure.trace = trace.filter(|t| !t.is_null()).cloned();
    failure
}

pub(crate) fn failed(failure: &RefreshFailure) -> ApiError {
    let mut error = refused(failure.code);
    if failure.trace != Value::Null {
        error = error.with_field("trace", failure.trace.clone());
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_engine::accounts::antigravity::cli_usage::ALL;

    #[test]
    fn every_code_has_its_own_words() {
        let mut seen = std::collections::HashSet::new();
        for error in ALL {
            let text = words(error.code());
            assert!(!text.is_empty());
            assert!(seen.insert(text), "{}", error.code());
        }
        assert_eq!(words("nonsense"), "The read failed.");
    }

    #[test]
    fn a_refusal_carries_its_code_as_the_reason() {
        let error = refused("cooldown");
        assert_eq!(error.code, ErrorCode::Failed);
        assert_eq!(error.data.as_ref().unwrap()["reason"], "cooldown");
    }
}
