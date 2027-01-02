use notchling_engine::forge::links;
use notchling_platform::caller_env;
use notchling_work::bots::publish::{Failure, Head, Push};
use notchling_work::bots::publish_text::{valid_base, valid_branch, valid_sha, word};
use notchling_work::github::{write::Token, Repo};
use std::fs;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

pub const GIT_BUDGET: Duration = Duration::from_secs(330);
const GIT_TIMEOUT: Duration = Duration::from_secs(300);
const LOCAL_TIMEOUT: Duration = Duration::from_secs(20);
const OUTPUT_MAX: u64 = 4 * 1024 * 1024;
const SAID_MAX: u64 = 64 * 1024;
const TOO_LATE: Failure = Failure::Failed("publish_git_timeout");
const SAYS: [&str; 3] = ["fatal:", "error:", "remote:"];
const DENIED: &[&str] = &[
    "authentication failed",
    "could not read username",
    "write access to repository not granted",
    "permission to ",
];
const AWAY: &[&str] = &[
    "unable to access ",
    "could not read from remote repository",
    "could not resolve ",
    "failed to connect ",
    "timed out",
    "hung up",
    "early eof",
    "rpc failed",
    "unexpected disconnect",
];

fn failed() -> Failure {
    Failure::Failed("publish_git")
}

fn unreached() -> Failure {
    Failure::Failed("git_offline")
}

fn cause_of(said: &str) -> Failure {
    let said: Vec<String> = said
        .lines()
        .map(|line| line.trim_start().to_ascii_lowercase())
        .filter(|line| SAYS.iter().any(|who| line.starts_with(who)))
        .collect();
    let has = |words: &[&str]| {
        said.iter()
            .any(|line| words.iter().any(|w| line.contains(w)))
    };
    let code = said.iter().find_map(|line| {
        let (_, code) = line.split_once("returned error: ")?;
        code.get(..3)?.parse::<u16>().ok()
    });
    match code {
        Some(401 | 403) => return Failure::Failed("git_denied"),
        Some(301 | 302 | 307 | 308 | 404 | 410) => return Failure::Failed("git_no_repo"),
        Some(_) => return unreached(),
        None => {}
    }
    if has(&["repository not found", "' not found"]) {
        return Failure::Failed("git_no_repo");
    }
    if has(DENIED) {
        return Failure::Failed("git_denied");
    }
    if has(AWAY) {
        return unreached();
    }
    failed()
}

fn objects_bad() -> Failure {
    Failure::Refused("publish_objects")
}

pub struct GitPush {
    pub root: PathBuf,
    pub clone: PathBuf,
    pub repo: Repo,
    #[cfg(test)]
    pub remote: Option<String>,
}

pub struct Scratch {
    space: TempDir,
    git: PathBuf,
    remote: String,
    protocol: &'static str,
}

fn objects(clone: &Path) -> Result<PathBuf, Failure> {
    let clone = clone.canonicalize().map_err(|_| objects_bad())?;
    let objects = clone.join("objects");
    let info = objects.join("info");
    if !fs::symlink_metadata(&objects).is_ok_and(|m| m.is_dir())
        || !fs::symlink_metadata(&info).is_ok_and(|m| m.is_dir())
    {
        return Err(objects_bad());
    }
    for name in [
        "alternates",
        "http-alternates",
        "commit-graph",
        "commit-graphs",
    ] {
        match fs::symlink_metadata(info.join(name)) {
            Ok(_) if matches!(name, "alternates" | "http-alternates") => return Err(objects_bad()),
            Ok(m) if m.is_symlink() => return Err(objects_bad()),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(objects_bad()),
            _ => {}
        }
    }
    let mut dirs = vec![objects.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).map_err(|_| objects_bad())? {
            let entry = entry.map_err(|_| objects_bad())?;
            let kind = entry.file_type().map_err(|_| objects_bad())?;
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if !kind.is_file() {
                return Err(objects_bad());
            }
        }
    }
    Ok(objects)
}

impl Scratch {
    pub fn new(root: &Path, repo: &Repo, format: &str) -> Result<Self, Failure> {
        Self::at(root, links::clone_address(&repo.full()), "https", format)
    }

    fn at(
        root: &Path,
        remote: String,
        protocol: &'static str,
        format: &str,
    ) -> Result<Self, Failure> {
        let space = tempfile::Builder::new()
            .prefix("publish-")
            .tempdir_in(root)
            .map_err(|_| failed())?;
        let git = space.path().join("bare.git");
        let scratch = Self {
            space,
            git,
            remote,
            protocol,
        };
        scratch.run(
            &[
                "init",
                "--bare",
                "--quiet",
                "--template=",
                &format!("--object-format={format}"),
            ],
            None,
            LOCAL_TIMEOUT,
        )?;
        Ok(scratch)
    }

    fn command(&self, args: &[&str], token: Option<&Token>) -> Command {
        let mut cmd = Command::new("/usr/bin/git");
        caller_env::pass_places(cmd.env_clear())
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.space.path())
            .env("LANG", "C")
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", self.protocol)
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .current_dir(self.space.path())
            .arg("--git-dir")
            .arg(&self.git)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.commitGraph=false",
                "-c",
                "gc.auto=0",
                "-c",
                "maintenance.auto=false",
                "-c",
                "http.followRedirects=false",
                "-c",
                "credential.helper=",
                "-c",
                "push.default=nothing",
                "-c",
                "push.followTags=false",
            ]);
        if let Some(token) = token {
            cmd.env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "http.https://github.com/.extraHeader")
                .env(
                    "GIT_CONFIG_VALUE_0",
                    format!("Authorization: Basic {}", token.basic().as_str()),
                );
        }
        #[cfg(unix)]
        cmd.process_group(0);
        cmd.args(args);
        cmd
    }

    fn run(
        &self,
        args: &[&str],
        token: Option<&Token>,
        deadline: Duration,
    ) -> Result<Vec<u8>, Failure> {
        run(self.command(args, token), deadline)
    }

    fn reach(&self, mut command: Command, deadline: Duration) -> Result<Vec<u8>, Failure> {
        let path = self.space.path().join("git-said");
        command.stderr(fs::File::create(&path).map_err(|_| failed())?);
        run(command, deadline).map_err(|failure| {
            if failure == TOO_LATE {
                return unreached();
            }
            let mut said = Vec::new();
            let read =
                fs::File::open(&path).and_then(|file| file.take(SAID_MAX).read_to_end(&mut said));
            read.map_or(failure, |_| cause_of(&String::from_utf8_lossy(&said)))
        })
    }

    pub fn local(&self, args: &[&str]) -> Result<Vec<u8>, Failure> {
        self.run(args, None, LOCAL_TIMEOUT)
    }

    pub fn local_sha(&self, args: &[&str]) -> Result<String, Failure> {
        let value = self.local(args)?;
        let sha = std::str::from_utf8(&value)
            .map_err(|_| failed())?
            .trim_end();
        if !valid_sha(sha) {
            return Err(failed());
        }
        Ok(sha.into())
    }

    pub fn probe_file(&self, contents: &str) -> Result<String, Failure> {
        let path = self.space.path().join("probe-file");
        fs::write(path, contents).map_err(|_| failed())?;
        self.local_sha(&["hash-object", "-w", "--no-filters", "probe-file"])
    }

    fn indexed(&self, index: &Path, args: &[&str]) -> Result<Vec<u8>, Failure> {
        let mut command = self.command(args, None);
        command.env("GIT_INDEX_FILE", index);
        run(command, LOCAL_TIMEOUT)
    }

    pub fn probe_commit(&self, base: &str, issue: u64) -> Result<String, Failure> {
        if !valid_sha(base) || issue == 0 {
            return Err(Failure::Refused("bad_publish_target"));
        }
        let blob = self.probe_file(&format!("{}\n", word("bots-publish-probe-file")))?;
        let index = self.space.path().join("probe-index");
        self.indexed(&index, &["read-tree", base])?;
        let entry = format!("100644,{blob},changes/probe-{issue}.txt");
        self.indexed(&index, &["update-index", "--add", "--cacheinfo", &entry])?;
        let written = self.indexed(&index, &["write-tree"])?;
        let tree = std::str::from_utf8(&written)
            .map_err(|_| failed())?
            .trim_end();
        if !valid_sha(tree) {
            return Err(failed());
        }
        let mut command = self.command(
            &[
                "commit-tree",
                tree,
                "-p",
                base,
                "-m",
                word("bots-publish-probe-title"),
            ],
            None,
        );
        for (key, value) in [
            ("GIT_AUTHOR_NAME", "notchling-agents[bot]"),
            ("GIT_COMMITTER_NAME", "notchling-agents[bot]"),
            (
                "GIT_AUTHOR_EMAIL",
                "notchling-agents[bot]@users.noreply.github.com",
            ),
            (
                "GIT_COMMITTER_EMAIL",
                "notchling-agents[bot]@users.noreply.github.com",
            ),
            ("GIT_AUTHOR_DATE", "2000-01-01T00:00:00Z"),
            ("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z"),
        ] {
            command.env(key, value);
        }
        let made = run(command, LOCAL_TIMEOUT)?;
        let sha = std::str::from_utf8(&made).map_err(|_| failed())?.trim_end();
        if !valid_sha(sha) {
            return Err(failed());
        }
        Ok(sha.into())
    }

    fn fetch_command(&self, base: &str, token: &Token) -> Result<Command, Failure> {
        if !valid_base(base) {
            return Err(Failure::Refused("bad_publish_target"));
        }
        Ok(self.command(
            &[
                "fetch",
                "--no-tags",
                "--no-recurse-submodules",
                "--no-write-fetch-head",
                &self.remote,
                &format!("refs/heads/{base}:refs/heads/probe-base"),
            ],
            Some(token),
        ))
    }

    pub fn fetch_base(&self, base: &str, token: &Token) -> Result<String, Failure> {
        self.reach(self.fetch_command(base, token)?, GIT_TIMEOUT)?;
        self.local_sha(&["rev-parse", "--verify", "refs/heads/probe-base^{commit}"])
    }

    fn fork_point(&self, base_branch: &str, sha: &str, token: &Token) -> Result<String, Failure> {
        if !valid_sha(sha) {
            return Err(Failure::Refused("bad_publish_target"));
        }
        self.fetch_base(base_branch, token)?;
        self.local_sha(&["merge-base", "refs/heads/probe-base", sha])
    }

    fn with_objects(&self, clone: &Path) -> Result<(), Failure> {
        let path = objects(clone)?;
        let path = path
            .to_str()
            .filter(|p| !p.contains(['\r', '\n']))
            .ok_or_else(objects_bad)?;
        fs::write(
            self.git.join("objects/info/alternates"),
            format!("{path}\n"),
        )
        .map_err(|_| failed())
    }

    fn inspect(&self, head: &Head<'_>) -> Result<(), Failure> {
        if !valid_branch(head.branch, head.issue)
            || !valid_sha(head.base)
            || !valid_sha(head.sha)
            || head.base.len() != head.sha.len()
            || head.base == head.sha
        {
            return Err(Failure::Refused("bad_publish_target"));
        }
        for sha in [head.base, head.sha] {
            if self.local(&["cat-file", "-t", sha])?.as_slice() != b"commit\n" {
                return Err(Failure::Refused("unchecked_commit"));
            }
        }
        self.local(&["merge-base", "--is-ancestor", head.base, head.sha])
            .map_err(|_| Failure::Refused("unchecked_base"))?;
        let range = format!("{}..{}", head.base, head.sha);
        let paths = self.local(&[
            "log",
            "--format=",
            "--no-show-signature",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-only",
            "-m",
            "-z",
            &range,
            "--",
            ":(icase).github",
        ])?;
        if !paths.is_empty() {
            return Err(Failure::Refused("protected_path"));
        }
        Ok(())
    }

    fn remote_sha(&self, reference: &str, token: &Token) -> Result<Option<String>, Failure> {
        let asked = self.command(
            &["ls-remote", "--refs", &self.remote, reference],
            Some(token),
        );
        let value = self.reach(asked, LOCAL_TIMEOUT)?;
        if value.is_empty() {
            return Ok(None);
        }
        let s = std::str::from_utf8(&value).map_err(|_| failed())?;
        let (sha, found) = s
            .strip_suffix('\n')
            .and_then(|s| s.split_once('\t'))
            .ok_or_else(failed)?;
        if !valid_sha(sha) || found != reference {
            return Err(failed());
        }
        Ok(Some(sha.into()))
    }
}

impl Push for Scratch {
    fn push(
        &self,
        head: &Head<'_>,
        token: &Token,
        gate: &dyn Fn() -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        self.inspect(head)?;
        let reference = format!("refs/heads/{}", head.branch);
        gate()?;
        let was = self.remote_sha(&reference, token)?;
        match was.as_deref() {
            Some(sha) if sha == head.sha => return Ok(()),
            Some(sha) if !head.own.iter().any(|own| own == sha) => {
                return Err(Failure::Refused("branch_moved"));
            }
            _ => {}
        }
        gate()?;
        let expected = was.as_deref().unwrap_or_default();
        let lease = format!("--force-with-lease={reference}:{expected}");
        let spec = format!("{}:{reference}", head.sha);
        let push = self.command(
            &["push", "--no-verify", &lease, &self.remote, &spec],
            Some(token),
        );
        let Err(cause) = self.reach(push, GIT_TIMEOUT) else {
            return Ok(());
        };
        gate()?;
        let now = self.remote_sha(&reference, token)?;
        match now.as_deref() {
            Some(sha) if sha == head.sha => Ok(()),
            Some(_) if now != was => Err(Failure::Refused("branch_moved")),
            _ => Err(cause),
        }
    }
}

impl GitPush {
    pub(crate) fn scratch(&self, format: &str) -> Result<Scratch, Failure> {
        #[cfg(test)]
        if let Some(remote) = &self.remote {
            return Scratch::at(&self.root, remote.clone(), "file", format);
        }
        Scratch::new(&self.root, &self.repo, format)
    }

    pub fn base_of(&self, sha: &str, base_branch: &str, token: &Token) -> Result<String, Failure> {
        let format = if sha.len() == 64 { "sha256" } else { "sha1" };
        let scratch = self.scratch(format)?;
        scratch.with_objects(&self.clone)?;
        scratch.fork_point(base_branch, sha, token)
    }

    pub fn published(&self, base: &str, sha: &str) -> Result<[Vec<u8>; 2], Failure> {
        if !valid_sha(base) || !valid_sha(sha) {
            return Err(objects_bad());
        }
        let scratch = self.scratch(if sha.len() == 64 { "sha256" } else { "sha1" })?;
        scratch.with_objects(&self.clone)?;
        let range = format!("{base}..{sha}");
        let said = scratch.local(&["log", "--format=%an%n%ae%n%cn%n%ce%n%B", &range, "--"])?;
        let changes = scratch.local(&[
            "log",
            "-p",
            "-m",
            "--text",
            "--unified=0",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--format=",
            &range,
            "--",
        ])?;
        let added = changes
            .split(|byte| *byte == b'\n')
            .filter_map(|line| line.strip_prefix(b"+"))
            .flat_map(|line| line.iter().copied().chain(*b"\n"))
            .collect();
        Ok([said, added])
    }
}

impl Push for GitPush {
    fn push(
        &self,
        head: &Head<'_>,
        token: &Token,
        gate: &dyn Fn() -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let format = if head.sha.len() == 64 {
            "sha256"
        } else {
            "sha1"
        };
        let scratch = self.scratch(format)?;
        if self.clone.canonicalize().ok().as_deref() != Some(self.clone.as_path()) {
            return Err(objects_bad());
        }
        scratch.with_objects(&self.clone)?;
        scratch.push(head, token, gate)
    }
}

fn run(mut command: Command, timeout: Duration) -> Result<Vec<u8>, Failure> {
    let deadline = Instant::now() + timeout;
    let mut child = command.spawn().map_err(|_| failed())?;
    drop(command);
    let mut stdout = child.stdout.take().ok_or_else(failed)?.take(OUTPUT_MAX + 1);
    let (send, recv) = mpsc::sync_channel(1);
    if std::thread::Builder::new()
        .name("publisher-git-output".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            let result = stdout.read_to_end(&mut bytes).map(|_| bytes);
            let _ = send.send(result);
        })
        .is_err()
    {
        kill(&mut child);
        return Err(failed());
    }
    let status = loop {
        if let Ok(Some(status)) = child.try_wait() {
            break status;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            kill(&mut child);
            return Err(TOO_LATE);
        }
        std::thread::park_timeout(left.min(Duration::from_millis(20)));
    };
    let bytes = recv
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| failed())?
        .map_err(|_| failed())?;
    if !status.success() || bytes.len() as u64 > OUTPUT_MAX {
        return Err(failed());
    }
    Ok(bytes)
}

fn kill(child: &mut std::process::Child) {
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(child.id()) {
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
        std::thread::park_timeout(Duration::from_millis(10));
    }
}

#[cfg(all(test, unix))]
#[path = "publish_git_tests.rs"]
mod tests;
