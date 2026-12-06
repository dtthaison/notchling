use super::*;
use crate::bridge::foreign::{self, ForeignRow};
use crate::bridge::model::Control;
use crate::contract::channel::Ability;

#[test]
fn a_native_phone_reply_has_a_channel_that_replies_and_reaches_the_phone() {
    let registry = Registry::standard();
    for tool in Tool::PROVIDERS {
        let native = registry.support(tool, Capability::PhoneReply).kind() == Kind::Native;
        let channel = channel::of(tool).first();
        let reaches = channel.is_some_and(|c| {
            let a = c.abilities();
            a.has(Ability::Reply) && a.has(Ability::Phone)
        });
        assert_eq!(native, reaches, "{}", tool.name());
        if native {
            assert_eq!(phone_reply(&registry, tool), Checked::Passed);
        }
    }
}

#[test]
fn a_tool_without_a_channel_fails_the_check() {
    let registry = Registry::standard();
    let result = std::panic::catch_unwind(|| phone_reply(&Registry::standard(), Tool::Notchling));
    assert!(result.is_err());
    assert_eq!(
        registry
            .support(Tool::Notchling, Capability::PhoneReply)
            .kind(),
        Kind::Gap
    );
}

#[test]
fn the_bridge_gives_a_codex_or_agy_row_a_job_and_a_notchling_row_none() {
    let row = |tool: foreign::Tool| ForeignRow {
        id: format!("{}x", tool.id_prefix()),
        name: "x".into(),
        project: "p".into(),
        cwd: "/work/p".into(),
        since_ms: 1.0,
        working: false,
        needs_input: false,
        transcript_path: None,
    };
    for tool in [foreign::Tool::Codex, foreign::Tool::Agy] {
        let r = row(tool);
        assert_eq!(
            foreign::session(&r, false, None).unwrap().control,
            Control::Job(r.id.clone())
        );
    }
    let r = row(foreign::Tool::Notchling);
    assert_eq!(
        foreign::session(&r, false, None).unwrap().control,
        Control::ViewOnly
    );
}

#[test]
fn antigravity_is_native_through_the_acp_channel_and_its_app_and_remote_channels_are_not() {
    let channels = channel::of(Tool::Antigravity);
    assert_eq!(channels[0].id(), "acp");
    let phone = |id: &str| {
        channels
            .iter()
            .find(|c| c.id() == id)
            .map(|c| c.abilities().has(Ability::Phone))
    };
    assert_eq!(phone("acp"), Some(true));
    assert_eq!(phone("app"), Some(false));
    assert_eq!(phone("remote"), Some(false));
}
