use crate::permission::Mode;
use crate::rules::Rules;
use crate::sandbox::{self, Policy};
use crate::sandbox_rules::{self, Hidden, Short};
use crate::secrets::Env;
use crate::tools::paths;
use crate::tools::{bash::Bash, Class, Tool, ToolContext};
use notchling_locale::delegate;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const DENIED: &[&str] = &[
    "Library/Keychains",
    ".ssh",
    ".aws",
    ".gnupg",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".codex/auth.json",
    ".claude/.credentials.json",
    ".claude.json",
    ".gemini/oauth_creds.json",
    ".gemini/jetski-standalone-oauth-token",
    ".gemini/antigravity-cli/oauth_creds.json",
];
const NO_ADB_SERVER: &str = "(deny network-bind (local ip \"*:5037\"))\n";
const SHELL_RC: &[&str] = &[
    ".profile",
    ".bash_profile",
    ".bash_login",
    ".bashrc",
    ".zshenv",
    ".zprofile",
    ".zshrc",
    ".zlogin",
    ".zlogout",
    ".config/fish/config.fish",
    ".config/fish/conf.d",
];

pub(crate) const DENIED_PATH: &str =
    "This path is on the agent's deny list. Don't look for another way to reach it: tell the user.";

#[derive(Default)]
pub(crate) struct FilePolicy {
    pub added: Vec<PathBuf>,
    denied: Vec<PathBuf>,
}

#[derive(Default)]
pub(crate) struct Sandbox {
    pub files: Arc<FilePolicy>,
    pub profile: Option<Arc<str>>,
    pub read_only_profile: Option<Arc<str>>,
    pub network_profile: Option<Arc<str>>,
    pub network: bool,
    pub temps: Vec<PathBuf>,
    pub home: Option<PathBuf>,
    pub hidden: Arc<Hidden>,
    pub cwd: PathBuf,
    pub writable: Vec<PathBuf>,
    pub notchling: Vec<PathBuf>,
}

pub(crate) struct Settings<'a> {
    pub added: &'a [PathBuf],
    pub mode: Mode,
    pub network: bool,
    pub disabled: bool,
    pub probe: bool,
}

fn add_path(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if let Ok(resolved) = paths::resolve(Path::new("."), &path) {
        if path != resolved {
            paths.push(resolved);
        }
    }
    paths.push(path);
}

fn env_path(env: &dyn Env, name: &str) -> Option<PathBuf> {
    env.get(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

fn protects(root: &Path, path: &Path) -> bool {
    if cfg!(any(target_os = "macos", windows)) {
        Path::new(&path.to_string_lossy().to_lowercase())
            .starts_with(root.to_string_lossy().to_lowercase())
    } else {
        path.starts_with(root)
    }
}

impl FilePolicy {
    fn new(env: &dyn Env, agent_home: &Path, data: Option<&Path>, added: Vec<PathBuf>) -> Self {
        let mut denied = Vec::new();
        add_path(&mut denied, agent_home.to_path_buf());
        if let Some(data) = data {
            add_path(&mut denied, data.to_path_buf());
        }
        let home_var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        if let Some(home) = env_path(env, home_var) {
            for path in DENIED {
                add_path(&mut denied, home.join(path));
            }
        }
        for (var, file) in [
            ("CODEX_HOME", "auth.json"),
            ("CLAUDE_CONFIG_DIR", ".credentials.json"),
            ("CLAUDE_CONFIG_DIR", ".claude.json"),
            ("GEMINI_CLI_HOME", ".gemini/oauth_creds.json"),
            ("GEMINI_CLI_HOME", ".gemini/jetski-standalone-oauth-token"),
        ] {
            if let Some(root) = env_path(env, var) {
                add_path(&mut denied, root.join(file));
            }
        }
        if cfg!(target_os = "macos") {
            denied.push("/Library/Keychains".into());
        }
        denied.sort();
        denied.dedup();
        Self { added, denied }
    }

    pub fn denied(&self, path: &Path) -> bool {
        self.denied.iter().any(|root| protects(root, path))
    }

    pub fn matches(&self, cwd: &Path, path: &str) -> Result<PathBuf, String> {
        let joined = cwd.join(path);
        if self.denied(&joined) {
            return Err(DENIED_PATH.into());
        }
        let resolved = paths::resolve(cwd, Path::new(path))?;
        if self.denied(&resolved) {
            return Err(DENIED_PATH.into());
        }
        Ok(resolved)
    }
}

const ENV_TEMPLATES: &[&str] = &[".example", ".sample", ".template", ".dist", ".defaults"];

pub(crate) fn env_file(name: &str) -> bool {
    name.starts_with(".env") && !ENV_TEMPLATES.iter().any(|end| name.ends_with(end))
}

pub(crate) fn sensitive(path: &Path) -> bool {
    path.iter()
        .map(|part| part.to_string_lossy().to_ascii_lowercase())
        .any(|name| env_file(&name) || name.ends_with(".pem") || name.starts_with("id_"))
}

pub(crate) fn target(class: Class, name: &str) -> Option<(&'static str, &'static str)> {
    match (class, name) {
        (Class::Read, "Read") | (Class::Edit, "Write" | "Edit") => Some(("file_path", "")),
        (Class::Read, "Glob" | "Grep") => Some(("path", ".")),
        _ => None,
    }
}

fn git_dir(pointer: &Path, prefix: &str) -> Option<PathBuf> {
    use std::io::Read;
    let meta = pointer.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 8192 {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(pointer)
        .ok()?
        .take(8193)
        .read_to_string(&mut text)
        .ok()?;
    Some(
        pointer
            .parent()?
            .join(text.trim().strip_prefix(prefix)?.trim()),
    )
}

fn protect_project(protected: &mut Vec<PathBuf>, root: &Path) {
    for path in SHELL_RC {
        add_path(protected, root.join(path));
    }
    add_path(protected, root.join(".notchling"));
    let git = root.join(".git");
    let dir = git_dir(&git, "gitdir:").unwrap_or_else(|| git.clone());
    let common = git_dir(&dir.join("commondir"), "").unwrap_or_else(|| dir.clone());
    if dir != git || git.symlink_metadata().is_err() {
        add_path(protected, git);
    }
    for path in [
        dir.join("config"),
        dir.join("config.worktree"),
        dir.join("commondir"),
        common.join("config"),
        common.join("hooks"),
    ] {
        add_path(protected, path);
    }
}

fn works(cwd: &Path, profile: &Arc<str>) -> bool {
    let mut ctx = ToolContext::new(cwd.to_path_buf(), Arc::new(AtomicBool::new(false)));
    ctx.shell_profile = Some(profile.clone());
    !Bash::with_env(Vec::new())
        .run(&json!({"command": "exit 0", "timeout": 2000}), &ctx)
        .is_error
}

impl Sandbox {
    pub fn enforce(&mut self, rules: &mut Rules, cancel: &AtomicBool) -> Option<String> {
        self.hidden = Arc::new(rules.hidden());
        let (Some(open), Some(read_only)) = (&self.profile, &self.read_only_profile) else {
            return None;
        };
        if self.hidden.is_empty() {
            return None;
        }
        let compiled = sandbox_rules::compile(&self.hidden, &self.writable, cancel);
        let [open, read_only] =
            [open, read_only].map(|p| Arc::<str>::from(format!("{p}{}", compiled.text)));
        if !works(&self.cwd, &open) {
            return Some(delegate::agent_deny_sandbox().to_string());
        }
        self.profile = Some(open);
        self.read_only_profile = Some(read_only);
        self.network_profile = self
            .network_profile
            .take()
            .map(|p| Arc::from(format!("{p}{}", compiled.text)));
        rules.enforced(compiled.unexpressed.is_empty());
        match compiled.short {
            Some(Short::Scan) => Some(delegate::agent_deny_scan().to_string()),
            Some(Short::Size) => Some(delegate::agent_deny_size().to_string()),
            None => (!compiled.unexpressed.is_empty())
                .then(|| delegate::agent_deny_rules(&compiled.unexpressed.join(", "))),
        }
    }

    pub fn offline(&self) -> bool {
        self.profile.is_some() && !self.network
    }

    pub fn new(
        cwd: &Path,
        agent_home: &Path,
        env: &dyn Env,
        location: Option<(&Path, &Path)>,
        settings: Settings<'_>,
    ) -> Result<Self, String> {
        let added = settings
            .added
            .iter()
            .map(|path| {
                std::fs::canonicalize(path)
                    .ok()
                    .filter(|p| p.is_dir())
                    .ok_or_else(|| format!("{} is not a folder.", path.display()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let home = std::path::absolute(agent_home).map_err(|e| e.to_string())?;
        let files = FilePolicy::new(env, &home, location.map(|(data, _)| data), added);
        let mut ready = Self {
            files: Arc::new(files),
            profile: None,
            read_only_profile: None,
            network_profile: None,
            network: settings.network,
            temps: std::iter::once(PathBuf::from("/tmp"))
                .chain(env_path(env, "TMPDIR"))
                .collect(),
            home: env_path(env, "HOME"),
            hidden: Arc::default(),
            cwd: PathBuf::new(),
            writable: Vec::new(),
            notchling: location
                .map(|(data, socket)| vec![data.to_path_buf(), socket.to_path_buf()])
                .unwrap_or_default(),
        };
        if settings.disabled || !settings.probe || !sandbox::available() {
            return Ok(ready);
        }
        let mut protected = Vec::new();
        let cwd = paths::resolve(Path::new("."), cwd)?;
        for root in std::iter::once(&cwd).chain(&ready.files.added) {
            protect_project(&mut protected, root);
        }
        if let Some(home) = env_path(env, "HOME") {
            for path in SHELL_RC {
                add_path(&mut protected, home.join(path));
            }
        }
        protected.sort();
        protected.dedup();
        let mut writable = ready.files.added.clone();
        for temp in &ready.temps {
            writable.push(paths::resolve(Path::new("."), temp)?);
        }
        let build = |read_only: bool, network: bool| {
            sandbox::profile(&Policy {
                cwd: cwd.clone(),
                writable: writable.clone(),
                protected: protected.clone(),
                denied: ready.files.denied.clone(),
                socket: location
                    .and_then(|(_, socket)| paths::resolve(Path::new("."), socket).ok()),
                network,
                read_only,
            })
        };
        let profile = build(settings.mode == Mode::Plan, settings.network)?;
        let other = build(settings.mode != Mode::Plan, settings.network)?;
        let networked = build(false, true)?;
        let profile = Arc::<str>::from(profile);
        if works(&cwd, &profile) {
            let other = Arc::<str>::from(other);
            let (open, read_only) = if settings.mode == Mode::Plan {
                (other, profile)
            } else {
                (profile, other)
            };
            ready.profile = Some(open);
            ready.read_only_profile = Some(read_only);
            ready.network_profile = Some(format!("{networked}{NO_ADB_SERVER}").into());
            ready.writable = std::iter::once(&cwd).chain(&writable).cloned().collect();
            ready.cwd = cwd;
        }
        Ok(ready)
    }
}

#[cfg(test)]
#[path = "sandbox_paths_tests.rs"]
mod tests;
