use super::{kind_of, HostKind, HostRules, RemoteUrl};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Flow {
    Github,
    Git,
    Bundle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub root: Option<String>,
    pub has_commits: bool,
    pub branch: Option<String>,
    pub remote: Option<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detection {
    pub repo: bool,
    pub kind: HostKind,
    pub flow: Option<Flow>,
    pub remote: Option<String>,
    pub remote_name: Option<String>,
    pub host: Option<String>,
    pub branch: Option<String>,
    pub root: Option<String>,
    pub why: Option<String>,
}

pub const NOT_A_REPO: &str =
    "That folder isn't in a git repository, so there is no code to send as commits";
pub const NO_COMMITS: &str = "That repository has no commits yet";
pub const DETACHED: &str = "Check out a branch first: this repository is on a detached HEAD";
pub const BAD_ADDRESS: &str =
    "The remote's address isn't one Notchling will clone from (no password in it, https, ssh, git or a path)";

fn refused(seen: &Seen, why: &str) -> Detection {
    Detection {
        repo: seen.root.is_some(),
        kind: HostKind::None,
        flow: None,
        remote: None,
        remote_name: None,
        host: None,
        branch: seen.branch.clone(),
        root: seen.root.clone(),
        why: Some(why.to_string()),
    }
}

pub fn detect(seen: &Seen, rules: &HostRules) -> Detection {
    if seen.root.is_none() {
        return refused(seen, NOT_A_REPO);
    }
    if !seen.has_commits {
        return refused(seen, NO_COMMITS);
    }
    if seen.branch.is_none() {
        return refused(seen, DETACHED);
    }
    let Some((name, raw)) = &seen.remote else {
        return Detection {
            repo: true,
            kind: HostKind::None,
            flow: Some(Flow::Bundle),
            remote: None,
            remote_name: None,
            host: None,
            branch: seen.branch.clone(),
            root: seen.root.clone(),
            why: None,
        };
    };
    let Ok(url) = RemoteUrl::parse(raw) else {
        return refused(seen, BAD_ADDRESS);
    };
    let kind = kind_of(Some(&url), rules);
    let flow = match kind {
        HostKind::Github => Flow::Github,
        HostKind::Git | HostKind::None => Flow::Git,
    };
    Detection {
        repo: true,
        kind,
        flow: Some(flow),
        remote: Some(url.clean()),
        remote_name: Some(name.clone()),
        host: url.reaches_over_network().then(|| url.host.clone()),
        branch: seen.branch.clone(),
        root: seen.root.clone(),
        why: None,
    }
}
