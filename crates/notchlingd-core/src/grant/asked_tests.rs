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
