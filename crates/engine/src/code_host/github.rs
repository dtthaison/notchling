use super::{CodeHost, HostKind, KeySetup, ReadOnlyProof, RemoteUrl, SshAlias};

pub struct Github;

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-'
}

impl Github {
    pub const HOST: &'static str = "github.com";
    pub const SSH_USER: &'static str = "git";
    pub const READ_ONLY_WORDS: &'static str = "marked as read only";

    pub fn is_valid_repo(repo: &str) -> bool {
        let Some((owner, name)) = repo.split_once('/') else {
            return false;
        };
        let mut o = owner.chars();
        let owner_ok = o.next().is_some_and(|c| c.is_ascii_alphanumeric()) && o.all(name_char);
        let mut n = name.chars();
        let name_ok = n
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
            && n.all(name_char)
            && name != "."
            && name != "..";
        owner_ok && name_ok
    }

    pub fn slug(repo: &str) -> String {
        repo.to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    }

    pub fn alias_name(repo: &str) -> String {
        format!("github-agents-{}", Self::slug(repo))
    }

    pub fn key_file(repo: &str) -> String {
        format!("~/.ssh/agents-{}", Self::slug(repo))
    }

    pub fn clone_remote(repo: &str) -> String {
        format!("git@{}:{repo}.git", Self::alias_name(repo))
    }

    pub fn source_remote(repo: &str) -> String {
        format!("{}@{}:{repo}.git", Self::SSH_USER, Self::HOST)
    }

    pub fn ssh_config_block(repo: &str) -> String {
        format!(
            "\nHost {}\n  HostName {}\n  User {}\n  IdentityFile ~/.ssh/agents-{}\n  IdentitiesOnly yes\n",
            Self::alias_name(repo),
            Self::HOST,
            Self::SSH_USER,
            Self::slug(repo)
        )
    }

    pub fn keyscan_script() -> String {
        format!("ssh-keyscan -t ed25519 {} 2>/dev/null", Self::HOST)
    }

    pub fn known_hosts_entry(host_key: &str) -> String {
        format!("{} {host_key}", Self::HOST)
    }

    pub fn meta_words() -> Vec<String> {
        ["api", "meta", "--jq", ".ssh_keys[]"]
            .iter()
            .map(|w| w.to_string())
            .collect()
    }

    pub fn list_keys_words(repo: &str) -> Vec<String> {
        vec![
            "api".to_string(),
            "--paginate".to_string(),
            format!("repos/{repo}/keys"),
        ]
    }

    pub fn add_key_words(file: &str, repo: &str, title: &str) -> Vec<String> {
        [
            "repo",
            "deploy-key",
            "add",
            file,
            "-R",
            repo,
            "--title",
            title,
        ]
        .iter()
        .map(|w| w.to_string())
        .collect()
    }

    pub fn delete_key_words(id: &str, repo: &str) -> Vec<String> {
        ["repo", "deploy-key", "delete", id, "-R", repo]
            .iter()
            .map(|w| w.to_string())
            .collect()
    }
}

impl CodeHost for Github {
    fn kind(&self) -> HostKind {
        HostKind::Github
    }

    fn repo_id(&self, url: &RemoteUrl) -> Option<String> {
        let path = url.path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        Self::is_valid_repo(path).then(|| path.to_string())
    }

    fn alias(&self, url: &RemoteUrl) -> Option<SshAlias> {
        let repo = self.repo_id(url)?;
        Some(SshAlias {
            alias: Self::alias_name(&repo),
            host_name: url.host.clone(),
            port: url.port,
            user: url
                .user
                .clone()
                .unwrap_or_else(|| Self::SSH_USER.to_string()),
            key_file: Self::key_file(&repo),
        })
    }

    fn clone_url(&self, url: &RemoteUrl, alias: Option<&SshAlias>) -> String {
        match (alias, self.repo_id(url)) {
            (Some(alias), Some(repo)) => format!("git@{}:{repo}.git", alias.alias),
            _ => url.clean(),
        }
    }

    fn key_setup(&self, _url: &RemoteUrl) -> KeySetup {
        KeySetup::Api
    }

    fn read_only_proof(&self) -> ReadOnlyProof {
        ReadOnlyProof::HostSays(Self::READ_ONLY_WORDS)
    }

    fn change_link(&self, url: &RemoteUrl, base: &str, branch: &str) -> Option<String> {
        let repo = self.repo_id(url)?;
        Some(format!(
            "https://{}/{repo}/compare/{base}...{branch}?expand=1",
            url.host
        ))
    }
}
