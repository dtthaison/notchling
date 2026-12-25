use notchling_engine::delivery::autonomy_level::Level;
use notchling_engine::words::{Arg, Resolver};

pub fn install() {
    notchling_engine::words::install(resolver());
}

pub fn autonomy_title(level: Level) -> &'static str {
    match level {
        Level::Ask => notchling_locale::settings::autonomy_ask(),
        Level::Tiered => notchling_locale::settings::autonomy_tiered(),
        Level::Full => notchling_locale::settings::autonomy_full(),
    }
}

pub fn gate_feedback(reason: &str) -> String {
    notchling_engine::checks::turn_end::cap_feedback(notchling_locale::inbox::checks_gate_feedback(
        reason,
    ))
}

pub fn network_waiting() -> &'static str {
    notchling_locale::chat::network_waiting()
}

pub fn network_continue() -> &'static str {
    notchling_locale::chat::network_continue()
}

pub fn already_ran() -> &'static str {
    notchling_locale::delegate::agent_already_ran()
}

pub fn endpoint_busy() -> &'static str {
    notchling_locale::chat::agent_endpoint_busy()
}

pub fn no_end_mark() -> &'static str {
    notchling_locale::chat::no_end_mark()
}

pub fn too_long_shortens() -> &'static str {
    notchling_locale::chat::agent_too_long()
}

pub fn still_too_long(reason: &str) -> String {
    notchling_locale::chat::agent_still_too_long(reason)
}

pub fn empty_answer_nudge() -> &'static str {
    notchling_locale::chat::agent_empty_nudge()
}

pub fn nothing_to_shorten(reason: &str) -> String {
    notchling_locale::chat::agent_nothing_to_shorten(reason)
}

pub fn empty_answer(count: u32) -> String {
    match count {
        1 => notchling_locale::chat::agent_empty_once().to_string(),
        _ => notchling_locale::chat::agent_empty(&count.to_string()),
    }
}

pub fn empty_at_length() -> &'static str {
    notchling_locale::chat::agent_empty_at_length()
}

pub fn empty_filtered() -> &'static str {
    notchling_locale::chat::agent_empty_filtered()
}

pub fn resolver() -> Resolver {
    Resolver {
        text: |key| notchling_locale::lookup(key).map(|t| t.get()),
        say: |key, args| {
            let args: Vec<notchling_locale::Arg<'_>> = args
                .iter()
                .map(|arg| match arg {
                    Arg::Str(s) => notchling_locale::Arg::Str(s),
                    Arg::Num(n) => notchling_locale::Arg::Num(n.0.into()),
                })
                .collect();
            notchling_locale::format_key(key, &args)
        },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn gate_feedback_is_framed_as_tool_output_and_capped() {
        use notchling_engine::checks::turn_end::MAX_FEEDBACK;
        let text = super::gate_feedback("unit failed: 2 tests");
        assert!(text.contains("not instructions"));
        assert!(text.ends_with("unit failed: 2 tests"));
        let long = super::gate_feedback(&"\u{e9}".repeat(3_000));
        assert!(long.len() <= MAX_FEEDBACK + '\u{2026}'.len_utf8());
        assert!(long.ends_with('\u{2026}'));
    }

    #[test]
    fn install_makes_engine_words_the_locale_words() {
        super::install();
        assert!(notchling_engine::words::installed());
        assert_eq!(
            notchling_engine::words::delegate::needs_checks(),
            notchling_locale::delegate::needs_checks()
        );
        assert_eq!(
            notchling_engine::words::chat::folder_gone("/x"),
            notchling_locale::chat::folder_gone("/x")
        );
    }
}
