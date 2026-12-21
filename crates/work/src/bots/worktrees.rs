use crate::github::Repo;
use notchling_engine::bridge::net::crypto::{hex, random_bytes};
use notchling_engine::control::{LaunchOutput, Launcher};
use notchling_engine::organizations::PERSONAL_ID;
use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const MAIN: &str = "refs/remotes/origin/main";
const FETCH_MAIN: &str = "+refs/heads/main:refs/remotes/origin/main";
const LOCAL_TIMEOUT: Duration = Duration::from_secs(10);
const FETCH_TIMEOUT: Duration = Duration::from_secs(45);
pub(super) const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;
static CLONE_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> =
    LazyLock::new(Mutex::default);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreeError {
    Path,
    Clone,
    Fetch,
    Base,
    Checkout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub clone: PathBuf,
    pub root: PathBuf,
    pub base: String,
}

pub struct Worktrees {
    pub(super) data: PathBuf,
    pub(super) launcher: Arc<dyn Launcher>,
    #[cfg(test)]
    fixture: Option<PathBuf>,
}

impl Worktrees {
    pub fn new(data: &Path, launcher: Arc<dyn Launcher>) -> Self {
        Self {
            data: data.to_path_buf(),
            launcher,
            #[cfg(test)]
            fixture: None,
        }
    }

    pub fn prepare(
        &self,
        organization: &str,
        repo: &Repo,
        item: &str,
        base: Option<&str>,
        record: impl FnOnce(&Worktree) -> bool,
    ) -> Result<Worktree, WorktreeError> {
        if base.is_some_and(|sha| !commit_id(sha)) {
            return Err(WorktreeError::Base);
        }
        let (org, root, home) = self.paths(organization, item)?;
        let clone = org.join(format!("{}-{}.git", repo.owner(), repo.name()).to_ascii_lowercase());
        let (url, protocol) = self.origin(repo)?;
        let git = BotGit {
            home: &home,
            launcher: &*self.launcher,
            protocol,
        };
        let clone_lock = {
            let mut locks = CLONE_LOCKS.lock().map_err(|_| WorktreeError::Clone)?;
            locks.retain(|_, lock| Arc::strong_count(lock) > 1);
            locks.entry(clone.clone()).or_default().clone()
        };
        let clone_guard = clone_lock.lock().map_err(|_| WorktreeError::Clone)?;
        git.ensure_clone(&org, &clone, &url)?;
        let existing = checkout_git_dir(&root, &clone)?;
        let base = if let Some(admin) = &existing {
            let head = read_small(&admin.join("HEAD")).ok_or(WorktreeError::Checkout)?;
            let head = head.trim_end_matches(['\r', '\n']);
            if !commit_id(head) || base.is_some_and(|base| head != base) {
                return Err(WorktreeError::Checkout);
            }
            git.check_base(&clone, head)?;
            head.to_owned()
        } else {
            match base {
                Some(base) => {
                    if git.check_base(&clone, base).is_err() {
                        git.fetch(&clone, &url)?;
                        git.check_base(&clone, base)?;
                    }
                    base.to_owned()
                }
                None => {
                    git.fetch(&clone, &url)?;
                    git.main(&clone)?
                }
            }
        };
        drop(clone_guard);
        let tree = Worktree { clone, root, base };
        if !record(&tree) {
            return Err(WorktreeError::Checkout);
        }
        if existing.is_none() {
            git.local(
                &tree.clone,
                &[
                    "worktree",
                    "add",
                    "--detach",
                    "--",
                    path_text(&tree.root)?,
                    &tree.base,
                ],
            )
            .ok_or(WorktreeError::Checkout)?;
            checkout_git_dir(&tree.root, &tree.clone)?.ok_or(WorktreeError::Checkout)?;
        }
        let status = git
            .local(
                &tree.root,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--untracked-files=all",
                    "--ignored=matching",
                ],
            )
            .ok_or(WorktreeError::Checkout)?;
        if !status.output.is_empty() {
            return Err(WorktreeError::Checkout);
        }
        Ok(tree)
    }

    pub fn existing(
        &self,
        organization: &str,
        repo: &Repo,
        item: &str,
        base: &str,
    ) -> Result<Worktree, WorktreeError> {
        if !commit_id(base) {
            return Err(WorktreeError::Base);
        }
        let (org, root, _) = self.paths(organization, item)?;
        let clone = org.join(format!("{}-{}.git", repo.owner(), repo.name()).to_ascii_lowercase());
        checkout_git_dir(&root, &clone)?.ok_or(WorktreeError::Checkout)?;
        Ok(Worktree {
            clone,
            root,
            base: base.to_owned(),
        })
    }

    pub fn remove(
        &self,
        organization: &str,
        item: &str,
        stored_path: &Path,
    ) -> Result<(), WorktreeError> {
        let (org, root, home) = self.paths(organization, item)?;
        if stored_path != root {
            return Err(WorktreeError::Path);
        }
        if !exists_dir(&root)? {
            return Ok(());
        }
        let admin = checkout_pointer(&root)?;
        let clone = admin
            .parent()
            .filter(|parent| parent.file_name().is_some_and(|name| name == "worktrees"))
            .and_then(Path::parent)
            .filter(|clone| {
                clone.parent() == Some(org.as_path())
                    && clone.extension().is_some_and(|ext| ext == "git")
            })
            .ok_or(WorktreeError::Checkout)?;
        if !exists_dir(clone)? {
            return Err(WorktreeError::Checkout);
        }
        checkout_git_dir(&root, clone)?.ok_or(WorktreeError::Checkout)?;
        let git = BotGit {
            home: &home,
            launcher: &*self.launcher,
            protocol: "",
        };
        git.check_clone(clone, None)?;
        git.local(
            clone,
            &["worktree", "remove", "--force", "--", path_text(&root)?],
        )
        .ok_or(WorktreeError::Checkout)?;
        Ok(())
    }

    pub fn tracked(&self, tree: &Worktree) -> Option<Vec<String>> {
        let data = fs::canonicalize(&self.data).ok()?;
        let home = data.join("bots/git-home");
        let git = BotGit {
            home: &home,
            launcher: &*self.launcher,
            protocol: "",
        };
        checkout_git_dir(&tree.root, &tree.clone).ok()??;
        let out = git.local(&tree.root, &["ls-files", "-z"])?;
        if out.output.contains('\u{fffd}')
            || (!out.output.is_empty() && !out.output.ends_with('\0'))
        {
            return None;
        }
        Some(
            out.output
                .split_terminator('\0')
                .map(String::from)
                .collect(),
        )
    }

    fn paths(
        &self,
        organization: &str,
        item: &str,
    ) -> Result<(PathBuf, PathBuf, PathBuf), WorktreeError> {
        let organization = if organization.is_empty() {
            PERSONAL_ID
        } else {
            organization
        };
        if !safe_id(organization) || !safe_id(item) || !self.data.is_absolute() {
            return Err(WorktreeError::Path);
        }
        fs::create_dir_all(&self.data).map_err(|_| WorktreeError::Path)?;
        let data = fs::canonicalize(&self.data).map_err(|_| WorktreeError::Path)?;
        let bots = private_child(&data, "bots")?;
        let org = private_child(&private_child(&bots, "clones")?, organization)?;
        let trees = private_child(&bots, "worktrees")?;
        let home = private_child(&bots, "git-home")?;
        Ok((org, trees.join(item), home))
    }

    fn origin(&self, repo: &Repo) -> Result<(String, &'static str), WorktreeError> {
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            return Ok((path_text(fixture)?.to_owned(), "file"));
        }
        Ok((
            format!(
                "https://github.com/{}.git",
                repo.full().to_ascii_lowercase()
            ),
            "https",
        ))
    }
}

fn safe_id(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn commit_id(id: &str) -> bool {
    id.len() == 40 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn path_text(path: &Path) -> Result<&str, WorktreeError> {
    path.to_str()
        .filter(|text| !text.contains(['\r', '\n']))
        .ok_or(WorktreeError::Path)
}

fn exists_dir(path: &Path) -> Result<bool, WorktreeError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && fs::canonicalize(path).ok().as_deref() == Some(path) => {
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        _ => Err(WorktreeError::Path),
    }
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    fs::create_dir(path)
}

fn private_child(parent: &Path, name: &str) -> Result<PathBuf, WorktreeError> {
    let path = parent.join(name);
    match create_private_dir(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(_) => return Err(WorktreeError::Path),
    }
    exists_dir(&path)?
        .then_some(path)
        .ok_or(WorktreeError::Path)
}

fn read_small(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() >= 8192 {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(8192)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() < 8192).then_some(text)
}

fn checkout_pointer(root: &Path) -> Result<PathBuf, WorktreeError> {
    let text = read_small(&root.join(".git")).ok_or(WorktreeError::Checkout)?;
    let pointer = text
        .trim_end_matches(['\r', '\n'])
        .strip_prefix("gitdir: ")
        .filter(|path| !path.contains(['\r', '\n']))
        .map(PathBuf::from)
        .ok_or(WorktreeError::Checkout)?;
    if !pointer.is_absolute() || !fs::symlink_metadata(&pointer).is_ok_and(|m| m.is_dir()) {
        return Err(WorktreeError::Checkout);
    }
    fs::canonicalize(pointer).map_err(|_| WorktreeError::Checkout)
}

pub(super) fn checkout_git_dir(
    root: &Path,
    clone: &Path,
) -> Result<Option<PathBuf>, WorktreeError> {
    if !exists_dir(root)? {
        return Ok(None);
    }
    let admin = checkout_pointer(root)?;
    if admin.parent() != Some(clone.join("worktrees").as_path()) {
        return Err(WorktreeError::Checkout);
    }
    let back = read_small(&admin.join("gitdir")).ok_or(WorktreeError::Checkout)?;
    let back = Path::new(back.trim_end_matches(['\r', '\n']));
    let marker = root.join(".git");
    if !back.is_absolute()
        || fs::canonicalize(back).ok() != fs::canonicalize(marker).ok()
        || read_small(&admin.join("commondir"))
            .as_deref()
            .map(str::trim)
            != Some("../..")
        || fs::symlink_metadata(admin.join("config.worktree")).is_ok()
    {
        return Err(WorktreeError::Checkout);
    }
    Ok(Some(admin))
}

pub(super) struct BotGit<'a> {
    pub(super) home: &'a Path,
    pub(super) launcher: &'a dyn Launcher,
    pub(super) protocol: &'a str,
}

impl BotGit<'_> {
    pub(super) fn run(&self, cwd: &Path, args: &[&str], timeout: Duration) -> Option<LaunchOutput> {
        let mut safe = vec![
            "-c",
            "credential.helper=",
            "-c",
            "http.followRedirects=false",
            "-c",
            "http.lowSpeedLimit=1",
            "-c",
            "http.lowSpeedTime=15",
            "-c",
            "submodule.recurse=false",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
            "-c",
            "fetch.fsckObjects=true",
        ];
        safe.extend_from_slice(args);
        let home = path_text(self.home).ok()?;
        let mut command = notchling_engine::git::read::command(path_text(cwd).ok()?, &[], &safe);
        for (key, _) in std::env::vars_os() {
            if let Some(key) = key.to_str() {
                let lower = key.to_ascii_lowercase();
                if lower.starts_with("git_") || lower.ends_with("_proxy") {
                    command = command.with_env(key, None);
                }
            }
        }
        command = command
            .with_env("GIT_TERMINAL_PROMPT", Some("0"))
            .with_env("GIT_NO_LAZY_FETCH", Some("1"))
            .with_env("GIT_CONFIG_NOSYSTEM", Some("1"))
            .with_env(
                "GIT_CONFIG_GLOBAL",
                Some(if cfg!(windows) { "NUL" } else { "/dev/null" }),
            )
            .with_env("GIT_ALLOW_PROTOCOL", Some(self.protocol))
            .with_env("GIT_ATTR_NOSYSTEM", Some("1"))
            .with_env("GIT_ASKPASS", None)
            .with_env("SSH_ASKPASS", None)
            .with_env("NETRC", None)
            .with_env("HOME", Some(home))
            .with_env("XDG_CONFIG_HOME", Some(home));
        let (out, cut) = self
            .launcher
            .run_capped(&command, timeout, OUTPUT_LIMIT)
            .ok()?;
        (!cut && out.code == 0).then_some(out)
    }

    pub(super) fn local(&self, cwd: &Path, args: &[&str]) -> Option<LaunchOutput> {
        self.run(cwd, args, LOCAL_TIMEOUT)
    }

    fn ensure_clone(&self, org: &Path, clone: &Path, url: &str) -> Result<(), WorktreeError> {
        if !exists_dir(clone)? {
            let nonce = hex(&random_bytes(10).map_err(|_| WorktreeError::Clone)?);
            let stage = org.join(format!(".clone-{nonce}"));
            create_private_dir(&stage).map_err(|_| WorktreeError::Clone)?;
            let made = (|| {
                self.local(
                    &stage,
                    &["init", "--bare", "--template=", "--initial-branch=main"],
                )?;
                self.local(&stage, &["config", "--local", "remote.origin.url", url])?;
                match fs::rename(&stage, clone) {
                    Ok(()) => Some(()),
                    Err(_) if exists_dir(clone).ok() == Some(true) => Some(()),
                    Err(_) => None,
                }
            })();
            let _ = fs::remove_dir_all(stage);
            made.ok_or(WorktreeError::Clone)?;
        }
        self.check_clone(clone, Some(url))
    }

    fn check_clone(&self, clone: &Path, url: Option<&str>) -> Result<(), WorktreeError> {
        let config = clone.join("config");
        read_small(&config).ok_or(WorktreeError::Clone)?;
        let out = self
            .local(
                self.home,
                &[
                    "config",
                    "--file",
                    path_text(&config)?,
                    "--no-includes",
                    "--null",
                    "--list",
                ],
            )
            .ok_or(WorktreeError::Clone)?;
        let mut bare = false;
        let mut origin = false;
        for record in out.output.split_terminator('\0') {
            let (key, value) = record.split_once('\n').ok_or(WorktreeError::Clone)?;
            match key {
                "core.bare" if !bare && value == "true" => bare = true,
                "core.repositoryformatversion" if value == "0" => {}
                "core.filemode"
                | "core.ignorecase"
                | "core.precomposeunicode"
                | "core.symlinks"
                    if matches!(value, "true" | "false") => {}
                "remote.origin.url" if !origin && url.is_none_or(|url| url == value) => {
                    origin = true
                }
                _ => return Err(WorktreeError::Clone),
            }
        }
        if !bare || !origin {
            return Err(WorktreeError::Clone);
        }
        Ok(())
    }

    fn fetch(&self, clone: &Path, url: &str) -> Result<(), WorktreeError> {
        self.run(
            clone,
            &[
                "fetch",
                "--no-tags",
                "--no-recurse-submodules",
                "--no-write-fetch-head",
                "--",
                url,
                FETCH_MAIN,
            ],
            FETCH_TIMEOUT,
        )
        .map(|_| ())
        .ok_or(WorktreeError::Fetch)
    }

    fn main(&self, clone: &Path) -> Result<String, WorktreeError> {
        let main = format!("{MAIN}^{{commit}}");
        let out = self
            .local(clone, &["rev-parse", "--verify", &main])
            .ok_or(WorktreeError::Base)?;
        let head = out.output.trim_end_matches(['\r', '\n']);
        commit_id(head)
            .then(|| head.to_owned())
            .ok_or(WorktreeError::Base)
    }

    fn check_base(&self, clone: &Path, sha: &str) -> Result<(), WorktreeError> {
        let object = self
            .local(clone, &["cat-file", "-t", sha])
            .ok_or(WorktreeError::Base)?;
        if object.output.trim_end_matches(['\r', '\n']) != "commit" {
            return Err(WorktreeError::Base);
        }
        self.local(clone, &["merge-base", "--is-ancestor", sha, MAIN])
            .map(|_| ())
            .ok_or(WorktreeError::Base)
    }
}

#[cfg(all(test, unix))]
#[path = "worktrees_tests.rs"]
mod tests;

const STUCK_KEEP_MS: i64 = 14 * 24 * 60 * 60 * 1_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetiredWorktree {
    pub item: String,
    pub organization: String,
    pub root: String,
}

const RETIRED: &str = "(state IN ('done', 'closed') OR
    (state = 'stuck' AND COALESCE(since_ms, updated_ms) <= ?1)) AND
    NOT EXISTS (SELECT 1 FROM bot_runs WHERE item = work_items.id AND ended_ms IS NULL)";

impl super::BotStore {
    pub fn plan_base(&self, item: &str) -> Result<Option<String>, super::StoreError> {
        Ok(self.lock().query_row(
            "SELECT base_sha FROM work_items WHERE id = ?1",
            [item],
            |row| row.get(0),
        )?)
    }

    pub fn record_plan_worktree(
        &self,
        item: &str,
        tree: &Worktree,
    ) -> Result<bool, super::StoreError> {
        let root = tree.root.to_str().filter(|_| commit_id(&tree.base));
        let Some(root) = root else {
            return Ok(false);
        };
        let changed = self.lock().execute(
            "UPDATE work_items SET worktree = ?2, base_sha = ?3, head_sha = ?3
             WHERE id = ?1 AND state = 'planning' AND branch IS NULL
               AND (base_sha IS NULL OR base_sha = ?3)
               AND (head_sha IS NULL OR head_sha = ?3)
               AND (worktree IS NULL OR worktree = ?2)",
            rusqlite::params![item, root, tree.base],
        )?;
        Ok(changed == 1)
    }

    pub fn record_commits(
        &self,
        item: &str,
        branch: &str,
        head: &str,
        runs: u32,
    ) -> Result<bool, super::StoreError> {
        if !commit_id(head) || !super::commit_split::branch_ok(branch) {
            return Ok(false);
        }
        let changed = self.lock().execute(
            "UPDATE work_items SET branch = ?2, head_sha = ?3,
                    writer_runs = COALESCE(writer_runs, 0) + ?4
             WHERE id = ?1 AND worktree IS NOT NULL AND base_sha IS NOT NULL
               AND (branch IS NULL OR branch = ?2)",
            rusqlite::params![item, branch, head, runs],
        )?;
        Ok(changed == 1)
    }

    pub fn retired_worktrees(&self, now: i64) -> Result<Vec<RetiredWorktree>, super::StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT id, organization, worktree FROM work_items
             WHERE worktree IS NOT NULL AND {RETIRED} ORDER BY id"
        ))?;
        let rows = query.query_map([now.saturating_sub(STUCK_KEEP_MS)], |row| {
            Ok(RetiredWorktree {
                item: row.get(0)?,
                organization: row.get(1)?,
                root: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn worktree_is_retired(
        &self,
        tree: &RetiredWorktree,
        now: i64,
    ) -> Result<bool, super::StoreError> {
        Ok(self.lock().query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM work_items
                 WHERE id = ?2 AND organization = ?3 AND worktree = ?4 AND {RETIRED})"
            ),
            rusqlite::params![
                now.saturating_sub(STUCK_KEEP_MS),
                tree.item,
                tree.organization,
                tree.root
            ],
            |row| row.get(0),
        )?)
    }

    pub fn clear_worktree(&self, tree: &RetiredWorktree) -> Result<(), super::StoreError> {
        self.lock().execute(
            "UPDATE work_items SET worktree = NULL WHERE id = ?1 AND organization = ?2 AND worktree = ?3",
            rusqlite::params![tree.item, tree.organization, tree.root],
        )?;
        Ok(())
    }
}
