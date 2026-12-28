use super::*;
use notchling_engine::checks::repo::repo_dir;
use notchling_engine::delegate::agy_trust::claude_trusts_any;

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
        let written_in = self.written_in(&real);
        let counted = up_to_git(Path::new(folder))
            .chain(up_to_git(&real))
            .chain(written_in.as_deref());
        !claude_trusts_any(&login, counted)
    }

    fn refused_folder(&self, words: &str, agent: &Agent) -> String {
        let written_for = |folder: &str| {
            self.written_in(Path::new(folder))
                .map(|found| found.to_string_lossy().into_owned())
        };
        let worktree = agent.worktree_path.as_deref();
        let repository = written_for(&agent.cwd).or_else(|| worktree.and_then(written_for));
        let own: Vec<&str> = [Some(agent.cwd.as_str()), worktree, repository.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        let find = |wanted: &str| {
            let wanted = std::fs::canonicalize(wanted).ok()?;
            own.iter()
                .find(|folder| std::fs::canonicalize(folder).is_ok_and(|real| real == wanted))
        };
        let picked = named_folder(words)
            .and_then(find)
            .or_else(|| repository.as_deref().and_then(find))
            .map_or(agent.cwd.as_str(), |folder| folder);
        match written_for(picked) {
            Some(written) => find(&written).map_or(written, |folder| folder.to_string()),
            None => picked.to_string(),
        }
    }

    fn written_in(&self, folder: &Path) -> Option<PathBuf> {
        let real = std::fs::canonicalize(folder).ok()?;
        let home = PathBuf::from(home_of(&self.roots));
        let main = repo_dir(&real, Some(&home))
            .filter(|common| common.file_name().is_some_and(|name| name == ".git"))
            .and_then(|common| common.parent().map(Path::to_path_buf));
        main.or_else(|| {
            real.ancestors()
                .find(|dir| holds_git(dir))
                .map(Path::to_path_buf)
        })
        .filter(|found| !self.never_trusted(found))
    }
}

fn holds_git(folder: &Path) -> bool {
    std::fs::symlink_metadata(folder.join(".git")).is_ok()
}

fn up_to_git(folder: &Path) -> impl Iterator<Item = &Path> {
    let depth = folder
        .ancestors()
        .position(holds_git)
        .map_or(usize::MAX, |at| at + 1);
    folder.ancestors().take(depth)
}

fn named_folder(words: &str) -> Option<&str> {
    let (_, rest) = words.split_once("`claude` in ")?;
    rest.split_once(" once ").map(|(folder, _)| folder)
}
