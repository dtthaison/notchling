use std::collections::HashSet;

use notchling_engine::sessions::Agent;
use notchling_locale as t;

use super::data::Session;
use super::sidebar::SidebarModel;

pub fn is_gone(gone: &HashSet<String>, agent: &Agent) -> bool {
    !gone.is_empty()
        && !agent.cwd.is_empty()
        && !super::remote::is_remote(agent)
        && gone.contains(&agent.cwd)
}

pub fn gone_folders(sessions: &[Session]) -> HashSet<String> {
    notchling_engine::tools::folder::gone_among(
        sessions
            .iter()
            .filter(|s| !super::remote::is_remote(&s.agent))
            .map(|s| s.agent.cwd.as_str()),
    )
}

impl SidebarModel {
    pub fn with_folders(mut self, gone: &HashSet<String>, sessions: &[Session]) -> SidebarModel {
        if gone.is_empty() {
            return self;
        }
        let ids: HashSet<&str> = sessions
            .iter()
            .filter(|s| is_gone(gone, &s.agent))
            .map(|s| s.agent.id.as_str())
            .collect();
        for row in self.sections.iter_mut().flat_map(|s| &mut s.rows) {
            if ids.contains(row.id.as_str()) {
                row.status_line = t::chat::folder_missing_row().to_owned();
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use notchling_engine::sessions::AgentGroup;

    use super::*;
    use crate::accounts::store::Snapshot;
    use crate::chat::data::Tool;
    use crate::chat::sidebar::sidebar_model;
    use crate::chat::sidebar::tests::session;

    const NOW: i64 = 1_000_000_000_000;

    fn lines(model: &SidebarModel) -> Vec<(String, String)> {
        model
            .sections
            .iter()
            .flat_map(|s| &s.rows)
            .map(|r| (r.id.clone(), r.status_line.clone()))
            .collect()
    }

    #[test]
    fn a_row_whose_folder_is_gone_says_so_and_the_others_keep_their_line() {
        let mut lost = session("a", AgentGroup::Completed, None, Tool::Claude);
        lost.agent.cwd = "/gone/here".into();
        let kept = session("b", AgentGroup::Completed, None, Tool::Claude);
        let sessions = [lost, kept];
        let gone: HashSet<String> = ["/gone/here".to_owned()].into();
        let model = sidebar_model(&sessions, NOW, None, &Snapshot::default(), None)
            .with_folders(&gone, &sessions);
        let rows = lines(&model);
        let missing = t::chat::folder_missing_row();
        assert!(rows.contains(&("a".to_owned(), missing.to_owned())));
        assert!(rows.contains(&("b".to_owned(), "Idle".to_owned())));
    }

    #[test]
    fn only_local_rows_with_a_missing_folder_are_listed() {
        let scratch = crate::testutil::Scratch::new("folder-gone-rows");
        let here = scratch.dir("here");
        let missing = scratch.path().join("deleted");
        let mut lost = session("a", AgentGroup::Completed, None, Tool::Claude);
        lost.agent.cwd = missing.to_string_lossy().into_owned();
        let mut kept = session("b", AgentGroup::Completed, None, Tool::Codex);
        kept.agent.cwd = here.to_string_lossy().into_owned();
        let mut remote = session(
            "0123456789abcdef/c",
            AgentGroup::Completed,
            None,
            Tool::Claude,
        );
        remote.agent.cwd = "/nowhere/on/this/mac".into();
        let mut blank = session("d", AgentGroup::Completed, None, Tool::Claude);
        blank.agent.cwd = String::new();
        let listed = gone_folders(&[lost, kept, remote, blank]);
        assert_eq!(
            listed,
            HashSet::from([missing.to_string_lossy().into_owned()])
        );
    }

    #[test]
    fn nothing_gone_changes_nothing() {
        let sessions = [session("a", AgentGroup::Working, None, Tool::Codex)];
        let plain = sidebar_model(&sessions, NOW, None, &Snapshot::default(), None);
        let same = sidebar_model(&sessions, NOW, None, &Snapshot::default(), None)
            .with_folders(&HashSet::new(), &sessions);
        assert_eq!(lines(&plain), lines(&same));
    }

    #[test]
    fn an_empty_folder_is_never_gone() {
        let mut one = session("a", AgentGroup::Working, None, Tool::Codex);
        one.agent.cwd = String::new();
        let gone: HashSet<String> = [String::new()].into();
        assert!(!is_gone(&gone, &one.agent));
    }
}
