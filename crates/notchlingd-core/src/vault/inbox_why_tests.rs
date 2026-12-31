use super::*;

#[test]
fn a_press_on_a_request_that_ended_says_so() {
    let responder = ApprovalResponder {
        approvals: Arc::new(Waiters::new("vault-approval-", 1)),
        ticket: "vault-approval-gone".to_string(),
        why: Why::default(),
    };
    assert!(!responder.answered_by(&Item::default(), ActionId::AllowOnce, "phone"));
    assert_eq!(
        responder.refusal_note().as_deref(),
        Some(notchling_locale::inbox::banner_already_ended())
    );
}
