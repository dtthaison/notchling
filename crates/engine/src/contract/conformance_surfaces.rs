use super::channel;
use super::conformance::Checked;
use super::{Capability, Kind, Registry, Tool};

pub fn phone_reply(registry: &Registry, tool: Tool) -> Checked {
    let channel = channel::of(tool)
        .first()
        .unwrap_or_else(|| panic!("{}: no channel takes phone replies", tool.name()));
    let abilities = channel.abilities();
    assert!(
        abilities.reply && abilities.phone,
        "{}: {} takes no phone reply",
        tool.name(),
        channel.id()
    );
    assert_eq!(
        registry.support(tool, Capability::TurnSend).kind(),
        Kind::Native,
        "{}: a phone reply needs turn.send",
        tool.name()
    );
    Checked::Passed
}

#[cfg(test)]
#[path = "conformance_surfaces_tests.rs"]
mod tests;
