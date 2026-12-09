use super::channel;
use super::conformance::Checked;
use super::{Capability, Kind, Registry, Tool};
use crate::bridge::foreign::{self, ForeignRow};
use crate::bridge::model::Control;

pub fn covered_by(tool: Tool, capability: Capability) -> Checked {
    let suite = match (tool, capability) {
        (Tool::Notchling, Capability::AccountManage) => "notchling-app store_agent_tests",
        (Tool::Notchling, Capability::SessionRowAccount) => "notchling-app sidebar_surface_tests",
        (Tool::Notchling, Capability::SessionNewApp) => "notchling-app new_session_surface_tests",
        (Tool::Notchling, Capability::SessionNewAgent) => {
            "notchling-notchlingd session_asks::tests::agent_tests"
        }
        _ => return Checked::NotWritten,
    };
    Checked::CoveredBy(suite)
}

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
    if let Some(foreign_tool) = bridge_tool(tool) {
        let row = ForeignRow {
            id: format!("{}surface", foreign_tool.id_prefix()),
            name: "surface".into(),
            project: "p".into(),
            cwd: "/work/p".into(),
            since_ms: 1.0,
            working: false,
            needs_input: false,
            transcript_path: None,
        };
        let session = foreign::session(&row, false, None)
            .unwrap_or_else(|| panic!("{}: the bridge drops its rows", tool.name()));
        assert_eq!(
            session.control,
            Control::Job(row.id.clone()),
            "{}: the phone must reach it through a job, not view only",
            tool.name()
        );
    }
    Checked::Passed
}

fn bridge_tool(tool: Tool) -> Option<foreign::Tool> {
    match tool {
        Tool::Codex => Some(foreign::Tool::Codex),
        Tool::Antigravity => Some(foreign::Tool::Agy),
        _ => None,
    }
}

#[cfg(test)]
#[path = "conformance_surfaces_tests.rs"]
mod tests;
