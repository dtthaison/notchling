use notchling_engine::github::types::Repo;
use notchling_locale as t;

const ROOT_CHARS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormError {
    Missing,
    Repo,
    Root,
}

impl FormError {
    pub fn word(self) -> &'static str {
        match self {
            FormError::Missing => t::bots::board_repo_missing(),
            FormError::Repo => t::bots::board_repo_bad_repo(),
            FormError::Root => t::bots::board_repo_bad_root(),
        }
    }
}

pub fn check(repo: &str, root: &str) -> Result<(String, String), FormError> {
    let (repo, root) = (repo.trim(), root.trim());
    if repo.is_empty() || root.is_empty() {
        return Err(FormError::Missing);
    }
    let repo = Repo::parse(repo).map_err(|_| FormError::Repo)?.full();
    let rooted = root.starts_with('/')
        && root.chars().count() <= ROOT_CHARS
        && !root.chars().any(char::is_control);
    if !rooted {
        return Err(FormError::Root);
    }
    Ok((repo, root.to_owned()))
}
