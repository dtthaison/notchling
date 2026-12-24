use crate::providers::ProviderId;
use notchling_events::kinds::choices::Provider;

const LOGGED: [(Provider, &str); 4] = [
    (Provider::Claude, ProviderId::CLAUDE_CODE),
    (Provider::ClaudeDesktop, ProviderId::CLAUDE_DESKTOP),
    (Provider::Codex, ProviderId::CODEX),
    (Provider::Agy, ProviderId::ANTIGRAVITY),
];

pub fn provider_of(logged: &str) -> Option<&'static str> {
    let known = LOGGED.iter().find(|(tool, _)| tool.name() == logged);
    known.map(|(_, id)| *id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logged_tool_is_its_provider() {
        for (logged, id) in [
            ("claude", Some("claudeCode")),
            ("claude_desktop", Some("claudeDesktop")),
            ("codex", Some("codex")),
            ("agy", Some("antigravity")),
            ("other", None),
        ] {
            assert_eq!(provider_of(logged), id, "{logged}");
        }
    }
}
