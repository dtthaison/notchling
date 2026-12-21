use super::github::{from_api, from_command, kind_of, AUTH_EXIT};
use super::ForgeError;
use super::ForgeErrorKind::*;
use crate::github::codes::{GH_NOT_FOUND, GH_SIGNED_OUT};
use crate::github::{rate::Backoff, types::Error as ApiError};
use crate::machines::runner::{CommandResult, CANCELLED, NOT_FOUND, REFUSED, TIMED_OUT};

#[test]
fn exit_codes_decide_before_the_words() {
    assert_eq!(kind_of(TIMED_OUT, "HTTP 404"), Unavailable);
    assert_eq!(kind_of(NOT_FOUND, ""), Unavailable);
    assert_eq!(kind_of(CANCELLED, ""), Unavailable);
    assert_eq!(kind_of(REFUSED, "Machines is off"), Denied);
    assert_eq!(kind_of(AUTH_EXIT, ""), Denied);
}

#[test]
fn a_missing_gh_is_unavailable_not_a_missing_issue() {
    for (code, text) in [
        (NOT_FOUND, "zsh: command not found: gh"),
        (NOT_FOUND, "gh: not found"),
        (1, "zsh: command not found: gh"),
        (1, "bash: line 1: gh: command not found"),
        (2, "sh: gh: Command Not Found"),
    ] {
        assert_eq!(kind_of(code, text), Unavailable, "{code} {text}");
    }
    assert_eq!(
        from_command(&CommandResult::new(1, "", "zsh: command not found: gh")).kind,
        Unavailable
    );
}

#[test]
fn stderr_shapes_map_to_one_kind_each() {
    for (text, kind) in [
        ("HTTP 404: Not Found (repos/acme/app/issues/7)", NotFound),
        (
            "GraphQL: Could not resolve to a Repository with the name 'acme/app'. (repository)",
            NotFound,
        ),
        ("could not add label: 'sd:ready' not found", NotFound),
        (
            "HTTP 403: API rate limit exceeded for user ID 1.",
            RateLimited,
        ),
        ("HTTP 429: Too Many Requests", RateLimited),
        ("HTTP 403: Resource not accessible by integration", Denied),
        ("HTTP 401: Bad credentials", Denied),
        (
            "To get started with GitHub CLI, please run:  gh auth login",
            Denied,
        ),
        (
            "GraphQL: acme does not have the correct permissions to execute `AddComment`",
            Denied,
        ),
        ("HTTP 422: Validation Failed", Invalid),
        ("unknown flag: --bogus", Invalid),
        ("HTTP 502: Bad Gateway", Unavailable),
        ("error connecting to api host", Unavailable),
        ("", Unavailable),
    ] {
        assert_eq!(kind_of(1, text), kind, "{text}");
    }
}

#[test]
fn a_failed_command_keeps_its_tail_as_the_message() {
    let error = from_command(&CommandResult::new(1, "", "HTTP 404: Not Found\n"));
    assert_eq!(error, ForgeError::not_found("HTTP 404: Not Found"));
    let timed_out = from_command(&CommandResult::new(TIMED_OUT, "", "late"));
    assert_eq!(timed_out, ForgeError::unavailable("timed out"));
}

#[test]
fn api_errors_map_to_the_same_kinds() {
    for (error, kind) in [
        (ApiError::NotFound, NotFound),
        (ApiError::Status(404), NotFound),
        (ApiError::Forbidden, Denied),
        (ApiError::Status(401), Denied),
        (ApiError::Unavailable(GH_SIGNED_OUT), Denied),
        (ApiError::RateLimited(Backoff::default()), RateLimited),
        (ApiError::Status(429), RateLimited),
        (ApiError::Server(502), Unavailable),
        (ApiError::Timeout, Unavailable),
        (ApiError::Unavailable(GH_NOT_FOUND), Unavailable),
        (ApiError::Invalid("path"), Invalid),
        (ApiError::Status(409), Invalid),
        (ApiError::Unreadable("json"), Invalid),
    ] {
        let mapped = from_api(&error);
        assert_eq!(mapped.kind, kind, "{error:?}");
        assert_eq!(mapped.message, error.to_string());
    }
}

#[test]
fn an_error_serializes_with_a_stable_code() {
    let error = ForgeError::rate_limited("slow down");
    assert_eq!(error.code(), "rate_limited");
    assert_eq!(
        serde_json::to_value(&error).expect("json"),
        serde_json::json!({"kind": "rate_limited", "message": "slow down"})
    );
    for (kind, code) in [
        (NotFound, "not_found"),
        (Denied, "denied"),
        (RateLimited, "rate_limited"),
        (Unavailable, "unavailable"),
        (Invalid, "invalid"),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(serde_json::to_value(kind).expect("json"), code);
    }
}
