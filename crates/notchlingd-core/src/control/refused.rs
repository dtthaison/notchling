use super::*;
use notchling_engine::checks::repo::repo_dir;
use notchling_engine::delegate::agy_trust::claude_trusts_itself;

impl ActingOps {
    pub(crate) fn claude_refused(
        &self,
        words: &str,
        agent: &Agent,
        config_dir: Option<&str>,
    ) -> Option<String> {
        let folder = self.refused_folder(words, agent);
        if !self.still_untrusted(&folder, config_dir) {
            return None;
        }
        self.refuse_trust(&folder);
        Some(folder)
    }

    pub(crate) fn still_untrusted(&self, folder: &str, config_dir: Option<&str>) -> bool {
        let Ok(real) = std::fs::canonicalize(folder) else {
            return false;
        };
        if !real.is_dir() || self.never_trusted(&real) {
            return false;
        }
        let login =
            std::fs::read_to_string(claude_json_for(&self.roots, config_dir)).unwrap_or_default();
        let repository = self.repository(&real);
        let accepted = [
            Some(Path::new(folder)),
            Some(real.as_path()),
            repository.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|dir| claude_trusts_itself(&login, dir));
        !accepted
    }

    fn refused_folder(&self, words: &str, agent: &Agent) -> String {
        let repository_of = |folder: &str| {
            self.repository(Path::new(folder))
                .map(|found| found.to_string_lossy().into_owned())
        };
        let worktree = agent.worktree_path.as_deref();
        let repository = repository_of(&agent.cwd).or_else(|| worktree.and_then(repository_of));
        let own: Vec<&str> = [Some(agent.cwd.as_str()), worktree, repository.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        let find = |wanted: &str| {
            let wanted = std::fs::canonicalize(wanted).ok()?;
            own.iter()
                .find(|folder| std::fs::canonicalize(folder).is_ok_and(|real| real == wanted))
        };
        named_folder(words)
            .and_then(find)
            .or_else(|| repository.as_deref().and_then(find))
            .map_or_else(|| agent.cwd.clone(), |folder| folder.to_string())
    }

    fn repository(&self, folder: &Path) -> Option<PathBuf> {
        let home = PathBuf::from(home_of(&self.roots));
        let common = repo_dir(folder, Some(&home))?;
        if common.file_name()? != ".git" {
            return None;
        }
        common.parent().map(Path::to_path_buf)
    }
}

fn named_folder(words: &str) -> Option<&str> {
    let (_, rest) = words.split_once("`claude` in ")?;
    rest.split_once(" once ").map(|(folder, _)| folder)
}
