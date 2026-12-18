pub mod http_get;
pub mod push_probe;

use super::error::{ForgeError, ForgeErrorKind};
use super::{CheckRun, Forge, RepoId, ISSUE_LIST_LIMIT};
use crate::code_host::{self, Github, HostKind, HostRules, RemoteUrl};
use crate::github::{Error as ApiError, GH_SIGNED_OUT};
use crate::machines::merge::tail;
use crate::machines::morning::GhIssue;
use crate::machines::runner::{
    Call, CommandResult, Runner, CANCELLED, NOT_FOUND, REFUSED, TIMED_OUT,
};
use crate::machines::shell;

pub const HOST: &str = "github.com";
pub const CLI: &str = "gh";
pub const AUTH_EXIT: i32 = 4;
pub const HOST_ENV: &str = "GH_HOST";
const SSH_HOST: &str = "ssh.github.com";

pub const LINUX_CLI_INSTALL: &str = r#"mkdir -p -m 755 /etc/apt/keyrings
wget -nv -O /etc/apt/keyrings/githubcli-archive-keyring.gpg https://cli.github.com/packages/githubcli-archive-keyring.gpg
chmod go+r /etc/apt/keyrings/githubcli-archive-keyring.gpg
echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/githubcli-archive-keyring.gpg] https://cli.github.com/packages stable main" > /etc/apt/sources.list.d/github-cli.list
apt-get update
apt-get install -y gh --no-upgrade"#;

pub fn cli_path() -> String {
    shell::tool_path(CLI)
}

pub fn issue_url(slug: &str, number: u64) -> String {
    format!("https://github.com/{slug}/issues/{number}")
}

pub fn repo_api_url(slug: &str, suffix: &str) -> String {
    format!("https://{}/repos/{slug}{suffix}", http_get::API_HOST)
}

pub fn host_for(url: &RemoteUrl, rules: &HostRules, slug: &str) -> Result<String, ForgeError> {
    let host = url.host.to_ascii_lowercase();
    if host == Github::alias_name(slug) {
        return Ok(HOST.to_string());
    }
    match code_host::kind_of(Some(url), rules) {
        HostKind::Github if host == SSH_HOST => Ok(HOST.to_string()),
        HostKind::Github => Ok(host),
        _ => Err(ForgeError::invalid(format!(
            "{host} is not a forge Notchling supports yet"
        ))),
    }
}

fn served(repo: &RepoId) -> Result<(), ForgeError> {
    if repo.host() == HOST {
        return Ok(());
    }
    Err(ForgeError::invalid(format!(
        "{} is not {HOST}: Notchling reaches only {HOST} through {CLI} for now",
        repo.host()
    )))
}

pub fn kind_of(code: i32, text: &str) -> ForgeErrorKind {
    match code {
        TIMED_OUT | NOT_FOUND | CANCELLED => return ForgeErrorKind::Unavailable,
        REFUSED | AUTH_EXIT => return ForgeErrorKind::Denied,
        _ => {}
    }
    let text = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if has(&["command not found"]) {
        ForgeErrorKind::Unavailable
    } else if has(&["rate limit", "http 429"]) {
        ForgeErrorKind::RateLimited
    } else if has(&["http 404", "could not resolve to", "not found"]) {
        ForgeErrorKind::NotFound
    } else if has(&[
        "http 401",
        "http 403",
        "must have",
        "permission",
        "not authorized",
        "resource not accessible",
        "authentication",
        "auth login",
    ]) {
        ForgeErrorKind::Denied
    } else if has(&[
        "http 422",
        "validation failed",
        "invalid",
        "unknown flag",
        "unknown command",
        "required flag",
    ]) {
        ForgeErrorKind::Invalid
    } else {
        ForgeErrorKind::Unavailable
    }
}

pub fn from_command(result: &CommandResult) -> ForgeError {
    let text = format!("{}\n{}", result.err, result.out);
    ForgeError::new(kind_of(result.code, &text), tail(result))
}

pub fn from_api(error: &ApiError) -> ForgeError {
    let message = error.to_string();
    match error {
        ApiError::NotFound | ApiError::Status(404) => ForgeError::not_found(message),
        ApiError::Forbidden | ApiError::Status(401) | ApiError::Status(403) => {
            ForgeError::denied(message)
        }
        ApiError::Unavailable(why) if *why == GH_SIGNED_OUT => ForgeError::denied(message),
        ApiError::RateLimited(_) | ApiError::Status(429) => ForgeError::rate_limited(message),
        ApiError::Server(_) | ApiError::Timeout | ApiError::Unavailable(_) => {
            ForgeError::unavailable(message)
        }
        ApiError::Invalid(_) | ApiError::Status(_) | ApiError::Unreadable(_) => {
            ForgeError::invalid(message)
        }
    }
}

pub struct CliForge<'a> {
    runner: &'a dyn Runner,
    cli: String,
    secs: u64,
}

impl<'a> CliForge<'a> {
    pub fn new(runner: &'a dyn Runner, cli: &str, secs: u64) -> CliForge<'a> {
        CliForge {
            runner,
            cli: cli.to_string(),
            secs,
        }
    }

    pub fn argv(&self, words: &[&str]) -> Vec<String> {
        std::iter::once(self.cli.clone())
            .chain(words.iter().map(|w| w.to_string()))
            .collect()
    }

    fn run(&self, repo: &RepoId, words: &[&str]) -> Result<CommandResult, ForgeError> {
        served(repo)?;
        let call = Call::secs(self.argv(words), self.secs).without_env(HOST_ENV);
        let result = self.runner.run(&call);
        if result.code == 0 {
            Ok(result)
        } else {
            Err(from_command(&result))
        }
    }
}

impl Forge for CliForge<'_> {
    fn issues_with_label(&self, repo: &RepoId, label: &str) -> Result<Vec<GhIssue>, ForgeError> {
        let slug = repo.slug();
        let limit = ISSUE_LIST_LIMIT.to_string();
        let result = self.run(
            repo,
            &[
                "issue",
                "list",
                "-R",
                &slug,
                "--label",
                label,
                "--json",
                "number,title,labels,comments",
                "--limit",
                &limit,
            ],
        )?;
        Ok(GhIssue::decode_list(&result.out))
    }

    fn comment_issue(&self, repo: &RepoId, number: i64, body: &str) -> Result<(), ForgeError> {
        let slug = repo.slug();
        let number = number.to_string();
        self.run(
            repo,
            &["issue", "comment", &number, "-R", &slug, "--body", body],
        )
        .map(|_| ())
    }

    fn relabel_issue(
        &self,
        repo: &RepoId,
        number: i64,
        add: &[&str],
        remove: &[&str],
    ) -> Result<(), ForgeError> {
        let slug = repo.slug();
        let number = number.to_string();
        let mut words: Vec<&str> = vec!["issue", "edit", number.as_str(), "-R", slug.as_str()];
        for label in remove {
            words.push("--remove-label");
            words.push(*label);
        }
        for label in add {
            words.push("--add-label");
            words.push(*label);
        }
        self.run(repo, &words).map(|_| ())
    }

    fn close_issue(&self, repo: &RepoId, number: i64, comment: &str) -> Result<(), ForgeError> {
        let slug = repo.slug();
        let number = number.to_string();
        self.run(
            repo,
            &["issue", "close", &number, "-R", &slug, "--comment", comment],
        )
        .map(|_| ())
    }

    fn post_check_run(&self, repo: &RepoId, run: &CheckRun) -> Result<(), ForgeError> {
        let words = run.api_words(&repo.slug());
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        self.run(repo, &words).map(|_| ())
    }
}
