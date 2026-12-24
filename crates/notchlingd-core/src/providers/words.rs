use notchling_engine::providers::LimitsNote;
use notchling_locale::accounts as t;

pub(super) fn remove_failed(tool: &str, why: &str) -> String {
    t::remove_failed(tool, why)
}

pub(super) fn limits_note(note: LimitsNote, tool: &str) -> String {
    match note {
        LimitsNote::SignedOut => t::limits_expired(tool),
        LimitsNote::Expired => t::limits_ran_out(tool),
        LimitsNote::Refused => t::limits_refused(tool),
        LimitsNote::NoAnswer => t::limits_no_answer(tool),
        LimitsNote::NoAnswerWhileClosed => t::limits_no_answer_closed(tool),
        LimitsNote::Unreadable => t::limits_unreadable(tool),
        LimitsNote::NoKeychain => t::limits_no_keychain().to_string(),
    }
}
