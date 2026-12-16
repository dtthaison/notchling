use notchling_engine::contract::{Kind, Registry, Tool};

const OPEN: [&str; 7] = [
    "command.slash",
    "conversation.visualize",
    "delegate.target",
    "phone.reply",
    "session.history",
    "session.new.app",
    "turn.suggested_reply",
];

#[test]
fn only_the_known_notchling_agent_gaps_are_left_open() {
    let registry = Registry::standard();
    let mut open: Vec<String> = registry
        .cells()
        .into_iter()
        .filter(|c| c.tool == Tool::Notchling && c.support.kind() == Kind::Gap)
        .map(|c| c.capability.id().to_string())
        .collect();
    open.sort();
    assert_eq!(open, OPEN, "Notchling Agent gaps left in the matrix");
}
