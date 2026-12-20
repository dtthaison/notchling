use super::*;

#[test]
fn an_allowed_remove_that_claude_keeps_stores_why_on_the_card() {
    let r = rig("kept-card");
    let kept = notchling_engine::control::Kept {
        job: "other".into(),
        worktree: Some("/work/a/.claude/worktrees/feat-x".into()),
        why: "The worktree has uncommitted changes. Deleting it would lose them.".into(),
    };
    *r.remove_says.lock().unwrap() = Some(crate::control_ops::kept_refusal(&kept));
    let reply = r
        .call(ops::SESSION_DISCARD, json!({"id": "other"}))
        .unwrap();
    let id = r.card_of(&reply);
    let row = r.allow(&id, "mac");
    assert_eq!(row.state.as_str(), "failed");
    let error = row.result.as_ref().unwrap()["error"].clone();
    assert_eq!(error["code"], "kept");
    assert_eq!(error["worktree"], "/work/a/.claude/worktrees/feat-x");
    assert_eq!(error["why"], kept.why);
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("uncommitted changes"));
}
