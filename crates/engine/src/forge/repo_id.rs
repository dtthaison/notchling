use super::error::ForgeError;
use super::github;
use crate::code_host::{HostRules, RemoteUrl};
use std::fmt;

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoId {
    host: String,
    owner: String,
    name: String,
}

fn plain(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 100
        && !part.starts_with('-')
        && part != "."
        && part != ".."
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn split_slug(slug: &str) -> Result<(String, String), ForgeError> {
    let refused = || ForgeError::invalid(format!("\"{}\" is not owner/name", slug.escape_debug()));
    let (owner, name) = slug.split_once('/').ok_or_else(refused)?;
    if !plain(owner) || !plain(name) {
        return Err(refused());
    }
    Ok((owner.to_string(), name.to_string()))
}

impl RepoId {
    pub fn from_slug(slug: &str) -> Result<RepoId, ForgeError> {
        let (owner, name) = split_slug(slug)?;
        Ok(RepoId {
            host: github::HOST.to_string(),
            owner,
            name,
        })
    }

    pub fn parse(remote: &str) -> Result<RepoId, ForgeError> {
        RepoId::parse_with(remote, &HostRules::default())
    }

    pub fn parse_with(remote: &str, rules: &HostRules) -> Result<RepoId, ForgeError> {
        let url = RemoteUrl::parse(remote).map_err(|p| ForgeError::invalid(p.to_string()))?;
        if !url.reaches_over_network() {
            return Err(ForgeError::invalid(
                "a local path is not a forge repository",
            ));
        }
        let path = url.path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let (owner, name) = split_slug(path.trim_end_matches('/'))?;
        let host = github::host_for(&url, rules, &format!("{owner}/{name}"))?;
        Ok(RepoId { host, owner, name })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

impl fmt::Debug for RepoId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}/{}", self.host, self.owner, self.name)
    }
}

impl fmt::Display for RepoId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}
