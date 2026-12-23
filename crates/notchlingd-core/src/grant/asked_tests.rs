use super::*;
use crate::cluster_node::wire_error;
use crate::vault_ops::reason_of;

#[test]
fn a_call_a_change_of_term_turned_away_reads_as_unreachable() {
    for code in ["stale_term", notchling_cluster::core::PEER_STALE_TERM] {
        let error = asked_error(WireError::new(code, "{}"));
        assert_eq!(reason_of(&error), Some(UNREACHABLE), "{code}");
    }
}

#[test]
fn a_machine_that_no_longer_holds_the_vault_reads_as_unreachable() {
    let mut elsewhere = WireError::new("forbidden", "m1 holds the vault");
    elsewhere.reason = Some(PEER_NOT_VAULT.to_string());
    let error = asked_error(elsewhere);
    assert_eq!(reason_of(&error), Some(UNREACHABLE));
    assert_eq!(error.message, "m1 holds the vault");
}

#[test]
fn only_a_vault_machine_that_was_not_reached_reads_as_unreachable() {
    for code in NOT_REACHED {
        let error = asked_error(WireError::new(code, "gone"));
        assert_eq!(reason_of(&error), Some(UNREACHABLE), "{code}");
    }
    for reason in ["denied", "expired", "cancelled", "would_ask"] {
        let at_vault = ApiError::new(ErrorCode::NeedsApproval, "no").with_reason(reason);
        let here = asked_error(wire_error(at_vault));
        assert_eq!(reason_of(&here), Some(reason));
    }
    let refused = asked_error(wire_error(ApiError::new(ErrorCode::Forbidden, "no")));
    assert_eq!(reason_of(&refused), None);
}
