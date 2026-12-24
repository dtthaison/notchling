use notchling_engine::providers::{LimitsNote, ProviderId};
use notchling_locale::accounts as t;

pub(super) fn remove_failed(tool: &str, why: &str) -> String {
    t::remove_failed(tool, why)
}

pub(super) fn limits_note(note: LimitsNote, provider: &str, tool: &str) -> String {
    match note {
        LimitsNote::SignedOut => t::limits_expired(tool),
        LimitsNote::Refused => t::limits_refused(tool),
        LimitsNote::NoAnswer if provider == ProviderId::ANTIGRAVITY => {
            t::limits_no_answer_antigravity().to_string()
        }
        LimitsNote::NoAnswer => t::limits_no_answer(tool),
        LimitsNote::Unreadable => t::limits_unreadable(tool),
    }
}
