use super::antigravity::AntigravityProvider;
use super::claude::ClaudeProvider;
use super::codex::CodexProvider;
use super::notchling::NotchlingProvider;
use super::{Capability, Kind, Provider, Support, Tool};

fn codex() -> &'static CodexProvider {
    static ONE: std::sync::LazyLock<CodexProvider> = std::sync::LazyLock::new(|| {
        CodexProvider::new(std::sync::Arc::new(
            crate::tools::codex::children::DayFolders,
        ))
    });
    &ONE
}

fn all() -> [&'static dyn Provider; 4] {
    [
        &ClaudeProvider,
        codex(),
        &AntigravityProvider,
        &NotchlingProvider,
    ]
}

#[test]
fn the_providers_are_in_tool_order() {
    let tools: Vec<Tool> = all().iter().map(|p| p.tool()).collect();
    assert_eq!(tools, Tool::PROVIDERS);
}

#[test]
fn every_cell_has_a_short_line() {
    for p in all() {
        for c in Capability::ALL {
            let line = p.support(c).line();
            let at = format!("{} {}", p.tool().name(), c.id());
            assert!(!line.is_empty(), "{at}");
            assert!(line.chars().count() <= 120, "{at}: {line}");
            assert_eq!(line.trim(), line, "{at}");
            assert!(!line.contains('\n'), "{at}");
        }
    }
}

#[test]
fn fallbacks_name_a_flow_that_covers_them() {
    for p in all() {
        for c in Capability::ALL {
            match p.support(c) {
                Support::Fallback { flow, .. } => {
                    assert!(flow.covers(c), "{} {}", p.tool().name(), c.id())
                }
                Support::Gap {
                    meanwhile: Some(flow),
                    ..
                } => assert!(flow.covers(c), "{} {}", p.tool().name(), c.id()),
                Support::Gap { .. } | Support::Native { .. } | Support::NotApplicable { .. } => {}
            }
        }
    }
}

#[test]
fn gaps_name_a_phase_or_a_design() {
    for p in all() {
        for c in Capability::ALL {
            if let Support::Gap { plan, .. } = p.support(c) {
                let at = format!("{} {}: {plan}", p.tool().name(), c.id());
                let phase = plan
                    .strip_prefix("phase ")
                    .and_then(|r| r.split_once(": "))
                    .is_some_and(|(n, _)| matches!(n, "1" | "2" | "3" | "4" | "5" | "6"));
                let later = plan.starts_with("v2: ");
                let design =
                    plan.starts_with("design: 0019") || plan.starts_with("design: version-sync");
                assert!(phase || design || later, "{at}");
            }
        }
    }
}

#[test]
fn the_design_gaps_are_the_setup_and_version_rows() {
    let design = |p: &dyn Provider| -> Vec<Capability> {
        Capability::ALL
            .into_iter()
            .filter(|c| matches!(p.support(*c), Support::Gap { plan, .. } if plan.starts_with("design: ")))
            .collect()
    };
    assert_eq!(
        design(&ClaudeProvider),
        [
            Capability::SetupRules,
            Capability::VersionDetect,
            Capability::VersionUpdate
        ]
    );
    assert_eq!(
        design(codex()),
        [
            Capability::SetupRules,
            Capability::SetupHooks,
            Capability::VersionDetect,
            Capability::VersionUpdate,
        ]
    );
    assert_eq!(
        design(&AntigravityProvider),
        [
            Capability::SetupRules,
            Capability::VersionDetect,
            Capability::VersionUpdate,
        ]
    );
}

#[test]
fn the_cells_the_audit_found_wrong_say_what_the_code_does() {
    assert_eq!(
        ClaudeProvider.support(Capability::DelegateTarget).kind(),
        Kind::Native
    );
    assert_eq!(
        AntigravityProvider.support(Capability::SetupHooks).kind(),
        Kind::Native
    );
    for p in all() {
        let reply = p.support(Capability::PhoneReply).kind();
        let expected = if p.tool() == Tool::Notchling {
            Kind::Gap
        } else {
            Kind::Native
        };
        assert_eq!(reply, expected, "{}", p.tool().name());
    }
}

#[test]
fn claude_only_features_state_their_gap_for_every_other_tool() {
    let rows = [
        ("session.history", Capability::SessionHistory),
        ("conversation.visualize", Capability::ConversationVisualize),
        ("turn.suggested_reply", Capability::TurnSuggestedReply),
    ];
    for (id, c) in rows {
        assert_eq!(Capability::parse(id), Some(c));
        for p in all() {
            let support = p.support(c);
            let expected = if p.tool() == Tool::Claude {
                Kind::Native
            } else {
                Kind::Gap
            };
            assert_eq!(support.kind(), expected, "{} {id}", p.tool().name());
            if expected == Kind::Gap {
                assert!(support.line().contains("#476"), "{} {id}", p.tool().name());
            }
        }
    }
}

#[test]
fn built_setup_is_native() {
    for p in all() {
        assert_eq!(p.support(Capability::SetupSkills).kind(), Kind::Native);
    }
    assert_eq!(
        ClaudeProvider.support(Capability::SetupHooks).kind(),
        Kind::Native
    );
}

#[test]
fn the_wildcard_lint_is_on_in_every_declaration() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/contract");
    for dir in ["claude", "codex", "antigravity", "notchling"] {
        let text = std::fs::read_to_string(root.join(dir).join("support.rs")).unwrap();
        assert!(
            text.starts_with("#![deny(clippy::wildcard_enum_match_arm)]"),
            "{dir}"
        );
        assert!(!text.contains("_ =>"), "{dir}");
    }
}

#[test]
fn notchling_reads_natively_and_drives_in_phase_five() {
    let p = NotchlingProvider;
    assert_eq!(p.tool(), Tool::Notchling);
    assert_eq!(p.support(Capability::ConversationRead).kind(), Kind::Native);
    for c in [
        Capability::CatalogModels,
        Capability::SessionNew,
        Capability::SessionStop,
        Capability::SessionRemove,
        Capability::TurnInterrupt,
        Capability::SignalTurnFinished,
        Capability::TurnSend,
        Capability::TurnHold,
        Capability::TurnTakeBack,
        Capability::SignalNeedsYou,
        Capability::PromptPermission,
        Capability::PromptQuestion,
        Capability::TurnOptions,
    ] {
        assert_eq!(p.support(c).kind(), Kind::Native, "{}", c.id());
        assert!(NotchlingProvider::WIRED.contains(&c), "{}", c.id());
    }
    assert!(matches!(
        p.support(Capability::CommandSlash),
        Support::Gap { plan, .. } if plan.starts_with("v2: ")
    ));
}

#[test]
fn turn_gate_has_a_row_for_every_tool() {
    assert_eq!(Capability::parse("turn.gate"), Some(Capability::TurnGate));
    for p in all() {
        let support = p.support(Capability::TurnGate);
        assert_eq!(support.kind(), Kind::Native, "{}", p.tool().name());
        let blocking = matches!(p.tool(), Tool::Claude | Tool::Notchling);
        assert_eq!(
            support.line().starts_with("Holds the turn"),
            blocking,
            "{}",
            p.tool().name()
        );
    }
}
