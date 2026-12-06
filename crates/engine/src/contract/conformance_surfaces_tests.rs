use super::*;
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
