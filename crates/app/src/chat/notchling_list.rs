use std::path::{Path, PathBuf};

use notchling_engine::delegate::record::pid_alive;
use notchling_engine::sessions::Agent;
use notchling_engine::tools::notchling_agent::list;

use crate::tools::requests::RowTool;

pub const ROWS: usize = 30;
pub const DAYS: i64 = 14;

pub fn home(data_dir: &Path, fixture: bool) -> PathBuf {
    let env = std::env::var_os(list::ENV);
    list::home(data_dir, env.as_deref().filter(|_| !fixture))
}

pub fn rows(data_dir: &Path, fixture: bool, now_ms: i64) -> Vec<Agent> {
    list::sessions(
        &home(data_dir, fixture),
        (!fixture).then_some(DAYS),
        now_ms,
        ROWS,
        &pid_alive,
    )
}

pub fn is_row(id: &str) -> bool {
    RowTool::of(id) == Some(RowTool::Notchling)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixture_root_keeps_its_agent_home_under_its_data_folder() {
        assert_eq!(
            home(Path::new("/f/notchling"), true),
            PathBuf::from("/f/notchling/agent")
        );
    }

    #[test]
    fn the_row_prefix_marks_a_notchling_agent_row() {
        assert!(is_row("notchling:5a1b0001"));
        assert!(is_row("notchling-new:u1"));
        assert!(is_row("00000000000000a1/notchling:5a1b0001"));
        assert!(!is_row("00000000000000a1/5a1b0001"));
        assert!(!is_row("codex:5a1b0001"));
        assert!(!is_row("5a1b0001"));
    }

    #[test]
    fn an_empty_agent_home_lists_no_rows() {
        let none = std::env::temp_dir().join("notchling-no-such-agent-home-chat-view");
        assert!(list::sessions(&none, None, 0, ROWS, &|_| false).is_empty());
    }
}
