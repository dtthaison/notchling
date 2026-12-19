use std::collections::BTreeSet;

use notchling_engine::install::{detect, plan_hooks, Want, Wanted, SLOTS};

use super::agents::*;

fn written() -> BTreeSet<(String, String)> {
    let wanted = Wanted {
        command: "'/Applications/Notchling.app/Contents/MacOS/notchling' hook".into(),
        prompt: Want::Install,
        pages: Want::Install,
        fence: Want::Install,
        guard: Want::Install,
        gate: Want::Install,
    };
    let plan = plan_hooks("{}", &wanted).expect("an empty settings file takes the hooks");
    detect(&plan.text)
        .expect("what install wrote can be read back")
        .into_iter()
        .map(|f| (f.event, f.matcher.unwrap_or_default()))
        .collect()
}

#[test]
fn every_hook_install_writes_has_a_text_and_every_text_is_written() {
    let texts: BTreeSet<_> = HOOKS
        .iter()
        .map(|h| (h.event.to_owned(), h.matcher.to_owned()))
        .collect();
    assert_eq!(texts.len(), HOOKS.len(), "no slot is explained twice");
    assert_eq!(texts, written());
    for slot in SLOTS {
        assert!(info(slot.event, slot.matcher).is_some(), "{slot:?}");
    }
    assert_eq!(HOOKS.len(), SLOTS.len());
}

#[test]
fn the_texts_are_one_plain_sentence_each() {
    for h in HOOKS {
        let what = h.what.english();
        assert!(what.ends_with('.') && !what.contains('\n'), "{h:?}");
        assert!(what.len() < 120, "{h:?}");
    }
    let pass_note = notchling_locale::settings::HOOKS_PASS_NOTE.english();
    assert!(pass_note.contains("daemon") && pass_note.contains("Artifact"));
}

#[test]
fn the_page_and_tool_lists_keep_their_order() {
    assert_eq!(
        Page::ALL,
        [
            Page::Changed,
            Page::General,
            Page::Notch,
            Page::Chat,
            Page::Search,
            Page::KeepAwake,
            Page::Agent(Tool::ClaudeCode),
            Page::Agent(Tool::Codex),
            Page::Agent(Tool::Antigravity),
            Page::Agent(Tool::NotchlingAgent),
            Page::Delegation,
            Page::Limits,
            Page::Costs,
            Page::Permissions,
            Page::Organizations,
            Page::Delivery,
            Page::Autonomy,
            Page::Checks,
            Page::Activity
        ]
    );
    assert_eq!(
        Tool::ALL,
        [
            Tool::ClaudeCode,
            Tool::Codex,
            Tool::Antigravity,
            Tool::NotchlingAgent
        ]
    );
    assert_eq!(
        Tool::ClaudeCode.sections(),
        [
            Section::Settings,
            Section::Client,
            Section::Chrome,
            Section::Hooks,
            Section::Capabilities
        ]
    );
    assert_eq!(
        Tool::Codex.sections(),
        [Section::Settings, Section::Capabilities]
    );
    assert_eq!(
        Tool::Antigravity.sections(),
        [Section::Settings, Section::Capabilities]
    );
    assert_eq!(Tool::NotchlingAgent.sections(), [Section::Settings]);
    assert_eq!(Page::Organizations.title(), "Organizations");
    assert_eq!(Page::Agent(Tool::Codex).title(), "Codex");
    assert_eq!(Page::Costs.title(), "Models & Costs");
    assert_eq!(Page::Limits.title(), "Limits & Switching");
    assert_eq!(Page::Permissions.title(), "Permissions");
    assert_eq!(Page::Changed.title(), "Changed");
    assert_eq!(Page::Delivery.title(), "Delivery");
    assert_eq!(Page::Activity.title(), "Activity");
}

#[test]
fn no_tool_has_a_gap_in_what_the_user_meets_first_so_none_is_labelled_preview() {
    assert!(!Tool::NotchlingAgent.preview());
    assert!(!Tool::ClaudeCode.preview());
    assert!(!Tool::Codex.preview());
    assert!(!Tool::Antigravity.preview());
    assert_eq!(notchling_locale::settings::agent_preview(), "Preview");
}
