use super::conformance::Checked;
use super::{Capability, Tool};
use crate::outbox::{Change, New, OutboxStore, Tool as RowTool, Via};

pub fn take_back(tool: Tool) -> Checked {
    assert!(
        comes_back_until_taken(tool),
        "{} {} failed its conformance check",
        tool.name(),
        Capability::TurnTakeBack.id()
    );
    Checked::Passed
}

fn comes_back_until_taken(tool: Tool) -> bool {
    let Ok(store) = OutboxStore::in_memory() else {
        return false;
    };
    let Some(kind) = RowTool::parse(tool.name()) else {
        return false;
    };
    let send = |text: &str| {
        let new = New {
            session: format!("{}conformance", tool.row_prefix()),
            tool: kind,
            text: text.to_string(),
            options: None,
            via: Via::Chat,
            clear_box: false,
        };
        store.insert(&new, 1).ok()
    };
    let (Some(first), Some(second)) = (send("one"), send("two")) else {
        return false;
    };
    let back = store.remove_unmoved(&second) == Ok(Change::Done);
    let gone = store.take(&second.id, 2) == Ok(None);
    let started = matches!(store.take(&first.id, 2), Ok(Some(_)));
    let stays = store.remove_unmoved(&first) == Ok(Change::Stale)
        && matches!(store.remove(&first.id), Ok((Change::Busy, None)));
    back && gone && started && stays
}
