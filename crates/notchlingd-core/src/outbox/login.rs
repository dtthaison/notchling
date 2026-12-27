use crate::outbox_courier::Courier;
use notchling_engine::outbox::{Gate, Kind, Row, State, Why, LOGIN_RECHECK_MS, TRUST_RECHECK_MS};

pub(crate) fn hold(verdict: Gate, row: &Row, courier: &dyn Courier, now_ms: i64) -> Gate {
    let plain = row.kind == Kind::Prompt && row.why != Some(Why::Answer);
    match verdict {
        Gate::Go { .. } if plain && courier.signed_out(row) => Gate::Wait {
            why: Why::LoginNeeded,
            until_ms: now_ms + LOGIN_RECHECK_MS,
        },
        other => other,
    }
}

pub(crate) fn hold_for_trust(
    verdict: Gate,
    row: &Row,
    courier: &dyn Courier,
    now_ms: i64,
) -> (Gate, Option<String>) {
    let waits = matches!(
        verdict,
        Gate::Go { .. }
            | Gate::NeedsUser(State::Stopped)
            | Gate::Wait {
                why: Why::Retry | Why::Waking,
                ..
            }
    );
    match courier.untrusted_folder(row).filter(|_| waits) {
        Some(folder) => {
            let until_ms = now_ms + TRUST_RECHECK_MS;
            (
                Gate::Wait {
                    why: Why::Untrusted,
                    until_ms,
                },
                Some(folder),
            )
        }
        None => (hold(verdict, row, courier, now_ms), None),
    }
}
