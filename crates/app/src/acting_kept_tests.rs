use crate::acting::{after_error, failure_message};
use notchling_local_api::{ApiError, ClientError, ErrorCode};
use serde_json::json;

fn kept() -> ClientError {
    ClientError::Api(
        ApiError::new(
            ErrorCode::Failed,
            "Claude Code kept this session. Its worktree is still at /w/x. It has uncommitted changes.",
        )
        .with_reason("kept")
        .with_field("worktree", json!("/w/x")),
    )
}

#[test]
fn a_kept_remove_shows_the_reason_and_leaves_acting_alone() {
    assert_eq!(after_error(&kept()), None);
    let shown = failure_message(kept());
    assert!(shown.contains("/w/x"), "{shown}");
    assert!(shown.contains("uncommitted changes"), "{shown}");
}
