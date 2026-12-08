mod detect;
mod github;
mod url;

#[cfg(test)]
mod tests_detect;
#[cfg(test)]
mod tests_github;
#[cfg(test)]
mod tests_url;

pub use detect::{detect, Detection, Flow, Seen};
pub use github::Github;
pub use url::{RemoteUrl, Scheme, UrlProblem};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostKind {
    Github,
    Git,
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostRules {
    pub github: Vec<String>,
}

fn rule_matches(rule: &str, host: &str, port: Option<u16>) -> bool {
    if let Some((name, tail)) = rule.rsplit_once(':') {
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
            return name.eq_ignore_ascii_case(host)
                && tail.parse::<u16>().ok().is_some_and(|p| Some(p) == port);
        }
    }
    rule.eq_ignore_ascii_case(host)
}

pub fn kind_of(url: Option<&RemoteUrl>, rules: &HostRules) -> HostKind {
    let Some(url) = url else {
        return HostKind::None;
    };
    if !url.reaches_over_network() {
        return HostKind::None;
    }
    let host = url.host.as_str();
    let github = matches!(host, "github.com" | "ssh.github.com")
        || host.ends_with(".ghe.com")
        || rules
            .github
            .iter()
            .any(|rule| rule_matches(rule, host, url.port));
    if github {
        HostKind::Github
    } else {
        HostKind::Git
    }
}

pub fn kind_of_text(raw: &str, rules: &HostRules) -> HostKind {
    kind_of(RemoteUrl::parse(raw).ok().as_ref(), rules)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshAlias {
    pub alias: String,
    pub host_name: String,
    pub port: Option<u16>,
    pub user: String,
    pub key_file: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeySetup {
    Api,
    Manual { page: Option<String> },
    NotNeeded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnlyProof {
    HostSays(&'static str),
    CantTell,
}

pub trait CodeHost: Send + Sync {
    fn kind(&self) -> HostKind;
    fn repo_id(&self, url: &RemoteUrl) -> Option<String>;
    fn alias(&self, url: &RemoteUrl) -> Option<SshAlias>;
    fn clone_url(&self, url: &RemoteUrl, alias: Option<&SshAlias>) -> String;
    fn key_setup(&self, url: &RemoteUrl) -> KeySetup;
    fn read_only_proof(&self) -> ReadOnlyProof;
    fn change_link(&self, url: &RemoteUrl, base: &str, branch: &str) -> Option<String>;
}

pub fn host(kind: HostKind) -> Option<&'static dyn CodeHost> {
    match kind {
        HostKind::Github => Some(&Github),
        HostKind::Git | HostKind::None => None,
    }
}
