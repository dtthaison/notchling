use std::collections::BTreeMap;

use notchling_engine::transcript::limits;
use notchling_local_api::footprint::{Held, Store};

fn store(entries: usize, bytes: usize) -> Store {
    Store {
        entries: entries as u64,
        bytes: bytes as u64,
    }
}

pub fn report(picture_bytes: u64, terminal_tabs: usize, terminal_rows: usize) -> Held {
    let mut stores: BTreeMap<String, Store> = limits::held()
        .into_iter()
        .map(|held| (held.name.to_owned(), store(held.entries, held.bytes)))
        .collect();
    let (entries, bytes) = crate::chat::cleared::held();
    stores.insert("clearedCopies".to_owned(), store(entries, bytes));
    Held {
        stores,
        picture_bytes,
        terminal_tabs: terminal_tabs as u64,
        terminal_rows: terminal_rows as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;
    use notchling_engine::transcript::conversation;

    #[test]
    fn the_report_says_what_each_store_the_pictures_and_the_terminals_hold() {
        let s = Scratch::new("held-report");
        let line = r#"{"type":"user","timestamp":"2026-11-08T08:00:00.000Z","message":{"role":"user","content":"hello"}}"#;
        let file = s.write("p/held.jsonl", &format!("{line}\n"));
        let read = conversation::read_shared(&file.to_string_lossy());
        assert!(!read.items.is_empty());

        let held = report(5, 2, 900);
        for name in [
            "sessions",
            "subagents",
            "joined",
            "sessionRows",
            "codex",
            "codexRows",
            "agent",
            "agentRows",
            "clearedCopies",
        ] {
            assert!(held.stores.contains_key(name), "{name}: {held:?}");
        }
        let sessions = held.stores["sessions"];
        assert!(sessions.entries >= 1 && sessions.bytes > 0, "{sessions:?}");
        assert_eq!(
            (held.picture_bytes, held.terminal_tabs, held.terminal_rows),
            (5, 2, 900)
        );
    }
}
