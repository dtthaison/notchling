use crate::auto_hard_ask::{
    forms, only_a_git_lock, path_ask, started_command_ask, DOWNLOADED, GITHUB, IMAGES,
};
use crate::auto_hard_ask::{writes_by_name, LIVE, PUBLISHES, SECRET_READ, SECRET_URL};
use crate::auto_shell::tells_about_itself;
use crate::auto_shell::{command_ask, name_of, Check, DELETES, GIT_OPTION, INSTALLS};
use crate::auto_shell::{NOT_PLAIN, PUSHES, REMOTE, SCRIPTS, SENDS, SENDS_GIT, SHELLS, STDIN};
use crate::forge::github;
use crate::inline_code::code_ask;
use crate::sandbox_paths::{sensitive, FilePolicy, Sandbox};
use crate::shell_loose::{Step, READS, WRITES};
use crate::shell_lost;
use crate::shell_network::{settings, Settings};
use crate::shell_paths::{paths_ask, placed, secret_path, system_program};
use crate::shell_programs::{program, Program};
use crate::shell_reader::PART;
use crate::shell_sight::{named_by_input, unseen_args};
use crate::shell_split::Command;
use crate::shell_writes::{covers, writes_in};
use crate::tools::paths::walked;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) const THROUGH_NOTCHLING: &str = "acts through Notchling, outside the sandbox";

pub(crate) const NEEDS_NETWORK: &[&str] = &[
    PUSHES, SENDS_GIT, SENDS, SECRET_URL, REMOTE, INSTALLS, DOWNLOADED, PUBLISHES, IMAGES, LIVE,
    GITHUB,
];
const HOLDS_LOGINS: &[&str] = &["aws", "gcloud", "gsutil", "az", "rclone", "s3cmd"];
const NOTCHLING_READS: &[&str] = &[
    "status",
    "sessions",
    "providers",
    "whats-new",
    "diagnostics",
    "pages",
    "page",
    "delegate-models",
    "secrets",
    "consents",
    "receipts",
    "activity",
    "prompts",
    "inbox",
    "orgs",
    "search",
    "facets",
    "switches",
    "roles",
    "ask",
    "asks",
    "help",
    "capabilities",
    "jobs",
    "outputs",
];
const NOTCHLING_BARE: &[&str] = &[
    "limits", "models", "accounts", "versions", "shells", "outbox", "settings", "machines", "lanes",
];
const NOTCHLING_PARTS: &[(&str, &[&str])] = &[
    ("settings", &["list", "get"]),
    ("machines", &["list", "check", "plan", "peers"]),
    ("lanes", &["list"]),
    ("update", &["status"]),
    ("disk", &["status"]),
    ("delegate", &["status"]),
    ("cluster", &["status"]),
    ("cost", &["report", "check"]),
    ("work", &["list", "show", "cost", "proof", "outputs"]),
    ("project", &["list", "show", "rules"]),
    ("agent", &["skills"]),
];
pub(crate) const REMOVERS: &[&str] = &["rm", "unlink", "rmdir", "shred", "srm"];
const REBUILT: &[&str] = &[
    "target",
    "build",
    "dist",
    "out",
    "node_modules",
    "coverage",
    "deriveddata",
    "__pycache__",
    ".build",
    ".next",
    ".nuxt",
    ".turbo",
    ".parcel-cache",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".gradle",
    ".dart_tool",
];

#[derive(Default)]
pub(crate) struct Place {
    folder: Option<PathBuf>,
    temps: Vec<PathBuf>,
    programs: Vec<PathBuf>,
    home: Option<PathBuf>,
    open: Vec<String>,
    settings: Vec<Settings>,
    files: Arc<FilePolicy>,
    notchling: Vec<String>,
}

pub(crate) struct Run {
    pub path: PathBuf,
    pub sure: bool,
    pub fresh: bool,
}

const SOCKET_NAMES: &[&str] = &[
    "notchlingd.sock",
    "notchling_socket",
    "notchling_data_root",
    "applicationsupportnotchling",
    ".localsharenotchling",
];

fn joined_up(text: &str) -> String {
    let kept = |c: &char| c.is_alphanumeric() || "._-".contains(*c);
    text.to_lowercase().chars().filter(kept).collect()
}

fn names_of(own: &[PathBuf]) -> Vec<String> {
    let names = own.iter().map(|path| joined_up(&path.to_string_lossy()));
    names.filter(|name| !name.is_empty()).collect()
}

impl Place {
    pub fn new(folder: &Path, added: &[PathBuf], temps: &[PathBuf], home: Option<&Path>) -> Place {
        let open = std::iter::once(folder)
            .chain(added.iter().chain(temps).map(PathBuf::as_path))
            .flat_map(|root| forms(None, &root.to_string_lossy()))
            .collect();
        Place {
            folder: Some(folder.to_path_buf()),
            temps: temps.to_vec(),
            programs: Vec::new(),
            home: home.map(Path::to_path_buf),
            open,
            settings: Vec::new(),
            files: Arc::default(),
            notchling: Vec::new(),
        }
    }

    pub fn of(folder: &Path, sandbox: &Sandbox) -> Place {
        let home = sandbox.home.as_deref();
        let path = std::env::var_os("PATH").unwrap_or_default();
        Place {
            files: sandbox.files.clone(),
            programs: std::env::split_paths(&path).collect(),
            settings: settings(|name| std::env::var_os(name)),
            notchling: names_of(&sandbox.notchling),
            ..Place::new(folder, &sandbox.files.added, &sandbox.temps, home)
        }
    }

    #[cfg(test)]
    pub fn set_notchling(&mut self, own: &[PathBuf]) {
        self.notchling = names_of(own);
    }

    pub fn names_socket(&self, text: &str) -> bool {
        let text = joined_up(text);
        let own = self.notchling.iter().map(String::as_str);
        own.chain(SOCKET_NAMES.iter().copied())
            .any(|name| text.contains(name))
    }

    pub fn is_temporary(&self, dir: &Path, given: &str) -> bool {
        let below = |root: &PathBuf, place: &String| {
            let roots = forms(None, &root.to_string_lossy());
            let mut roots = roots.iter().skip(1);
            roots.any(|root| Path::new(place).starts_with(root))
        };
        forms(Some(dir), given).iter().skip(1).all(|place| {
            let mut kept = self.folder.iter().chain(&self.files.added);
            self.temps.iter().any(|temp| below(temp, place)) && !kept.any(|root| below(root, place))
        })
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    fn at_home(&self, given: &str) -> Option<String> {
        let rest = given
            .strip_prefix('~')
            .or_else(|| given.strip_prefix("$HOME"))
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))?;
        Some(format!("{}{rest}", self.home.as_ref()?.display()))
    }

    pub fn can_change(&self, dir: Option<&Path>, given: &str) -> bool {
        let given = self.at_home(given).unwrap_or_else(|| given.to_string());
        if self.open.is_empty() || dir.is_none() && !Path::new(&given).is_absolute() {
            return true;
        }
        forms(dir, &given).iter().skip(1).any(|form| {
            self.open
                .iter()
                .any(|root| Path::new(form).starts_with(root))
        })
    }

    pub fn shows(&self, dir: Option<&Path>, given: &str) -> bool {
        let Some(folder) = self.folder() else {
            return false;
        };
        let given = self.at_home(given).unwrap_or_else(|| given.to_string());
        if given.is_empty() || given.starts_with('~') || given.contains(['$', '\\']) {
            return false;
        }
        let roots = forms(None, &folder.to_string_lossy());
        let places = forms(dir, &given);
        let inside = |place: &String| roots.iter().any(|root| Path::new(place).starts_with(root));
        let path = dir.map_or_else(|| PathBuf::from(&given), |dir| dir.join(&given));
        places.len() > 2
            && places.iter().skip(1).all(inside)
            && !secret_path(dir, &given)
            && self.may_show(&path)
    }

    pub fn has_settings(&self, name: &str, dir: &Path) -> bool {
        self.settings.iter().filter(|own| own.0 == name).any(|own| {
            let path = dir.join(&own.1);
            path.symlink_metadata().is_ok() || self.can_change(None, &path.to_string_lossy())
        })
    }

    #[cfg(test)]
    pub fn set_settings(&mut self, settings: Vec<Settings>) {
        self.settings = settings;
    }

    #[cfg(test)]
    pub fn set_programs(&mut self, programs: Vec<PathBuf>) {
        self.programs = programs;
    }

    fn program(&self, name: &str) -> Option<PathBuf> {
        let first = self.programs.iter().find(|folder| {
            let folder = folder.as_path();
            !folder.is_absolute() || folder.join(name).is_file()
        })?;
        Some(first.join(name))
    }

    pub fn trusts(&self, name: &str) -> bool {
        self.program(name).is_none_or(|path| {
            path.is_absolute() && !self.can_change(None, &path.to_string_lossy())
        })
    }

    pub fn owns(&self, name: &str) -> bool {
        self.program(name)
            .is_none_or(|path| path.is_absolute() && system_program(&path))
    }

    pub fn may_show(&self, path: &Path) -> bool {
        let real = path.canonicalize();
        let kept = |path: &Path| self.files.denied(path) || sensitive(path);
        !kept(path)
            && !real.is_ok_and(|real| kept(&real))
            && !walked(path).is_some_and(|real| kept(&real))
            && !secret_path(None, &path.to_string_lossy())
    }

    pub fn path_ask(&self, dir: Option<&Path>, given: &str) -> Option<&'static str> {
        path_ask(dir, given).filter(|_| self.can_change(dir, given))
    }

    fn may_remove(&self, dir: Option<&Path>, target: &str) -> bool {
        self.removable(dir, target, true)
    }

    pub fn removable(&self, dir: Option<&Path>, target: &str, confined: bool) -> bool {
        let target = self.at_home(target).unwrap_or_else(|| target.to_string());
        if target.is_empty() || target.starts_with('~') || target.contains('$') {
            return false;
        }
        let wild = target.find(['*', '?', '[', '{']);
        let fixed = match wild {
            Some(at) if target[at..].contains("..") => return false,
            Some(at) => target[..at].rfind('/').map_or("", |end| &target[..=end]),
            None => &target[..],
        };
        if dir.is_none() && !Path::new(fixed).is_absolute() {
            return false;
        }
        let places = forms(dir, fixed);
        let (Some(named), Some(real)) = (places.get(1), places.get(2)) else {
            return false;
        };
        let apart = |place: &String| {
            let place = Path::new(place);
            !self
                .open
                .iter()
                .any(|root| place.starts_with(root) || Path::new(root).starts_with(place))
        };
        let below = |root: &Path, place: &str| {
            let roots = forms(None, &root.to_string_lossy());
            roots.iter().skip(1).find_map(|root| {
                Path::new(place)
                    .strip_prefix(root)
                    .ok()
                    .filter(|rest| !rest.as_os_str().is_empty())
                    .map(Path::to_path_buf)
            })
        };
        let rebuilt = |rest: PathBuf| {
            rest.components()
                .any(|part| REBUILT.contains(&&*part.as_os_str().to_string_lossy()))
        };
        let spare = |place: &str| {
            let folder = self.folder().and_then(|folder| below(folder, place));
            folder.is_some_and(rebuilt)
                || self.temps.iter().any(|temp| below(temp, place).is_some())
        };
        confined && places.iter().skip(1).all(apart)
            || spare(real) && (spare(named) || apart(named))
    }
}

pub(crate) fn recursive(args: &[String]) -> bool {
    args.iter().any(|arg| {
        arg == "--recursive"
            || arg.starts_with('-') && !arg.starts_with("--") && arg.contains(['r', 'R'])
    })
}

fn sweeps(dir: Option<&Path>, args: &[String], place: &Place) -> bool {
    let roots: Vec<&String> = args
        .iter()
        .take_while(|arg| !arg.starts_with(['-', '(', '!']))
        .collect();
    roots.is_empty() || !roots.iter().all(|root| place.may_remove(dir, root))
}

fn may_be_an_option(cmd: &Command) -> bool {
    cmd.words.iter().enumerate().skip(1).any(|(at, word)| {
        word.starts_with('$')
            && !word.contains('/')
            && (word.starts_with(PART) || cmd.open.get(at) == Some(&true))
            && cmd.words[at + 1..]
                .iter()
                .any(|next| !next.starts_with('-'))
    })
}

fn removes(step: &Step, name: &str, args: &[String], place: &Place) -> Option<&'static str> {
    let dir = step.dir.as_deref();
    let mut targets = args.iter().filter(|arg| !arg.starts_with('-'));
    let kept = targets.clone().find_map(|target| {
        let why = place.path_ask(dir, target)?;
        (!only_a_git_lock(why, dir, target)).then_some(why)
    });
    if kept.is_some() {
        return kept;
    }
    let careful = step.many
        || recursive(args)
        || matches!(name, "shred" | "srm")
        || may_be_an_option(&step.cmd);
    let safe = !step.many && targets.all(|target| place.may_remove(dir, target));
    (careful && !safe).then_some(DELETES)
}

fn stays_offline(name: &str, args: &[String], why: &str) -> bool {
    let sub = args.first().map(String::as_str).unwrap_or("");
    NEEDS_NETWORK.contains(&why)
        && !HOLDS_LOGINS.contains(&name)
        && !(name == github::CLI && matches!(sub, "auth" | "secret"))
        && !(name == "rsync" && args.iter().any(|arg| arg.starts_with("--del")))
}

fn hidden_env(step: &Step) -> bool {
    step.cmd.env.iter().any(|set| {
        let set = set.to_ascii_uppercase();
        ["GIT_", "DYLD_", "LD_"]
            .iter()
            .any(|start| set.starts_with(start))
    })
}

pub(crate) fn notchling_reads(args: &[String]) -> bool {
    let own = args.iter().take_while(|arg| *arg != "--");
    if own.clone().any(|arg| arg == "--help" || arg == "-h") {
        return true;
    }
    let mut words = own.filter(|arg| !arg.starts_with('-'));
    let Some(family) = words.next().map(String::as_str) else {
        return true;
    };
    if NOTCHLING_READS.contains(&family) {
        return true;
    }
    let next = args
        .iter()
        .skip_while(|arg| *arg != family)
        .nth(1)
        .filter(|word| !word.starts_with('-'));
    let Some(next) = next else {
        return NOTCHLING_BARE.contains(&family) && !words.any(|word| writes_by_name(word));
    };
    let known = NOTCHLING_PARTS
        .iter()
        .any(|(name, parts)| *name == family && parts.contains(&next.as_str()));
    known && !words.any(|word| writes_by_name(word))
}

pub(crate) fn code_in(step: &Step) -> bool {
    let Some((head, args)) = step.cmd.words.split_first() else {
        return false;
    };
    let name = name_of(head);
    let name = name.as_str();
    SCRIPTS.contains(&name)
        && !tells_about_itself(name, args)
        && match program(name, args) {
            Program::Text => true,
            Program::Input => step.input.is_some(),
            _ => false,
        }
}

fn step_ask(step: &Step, place: &Place) -> Option<&'static str> {
    let cmd = &step.cmd;
    let dir = step.dir.as_deref();
    if hidden_env(step) {
        return Some(GIT_OPTION);
    }
    if named_by_input(step) {
        return Some(NOT_PLAIN);
    }
    let (head, args) = cmd.words.split_first()?;
    match head.as_str() {
        WRITES => return args.iter().find_map(|to| place.path_ask(dir, to)),
        READS => {
            let secret = args.iter().any(|from| secret_path(dir, from));
            return secret.then_some(SECRET_READ);
        }
        _ => {}
    }
    let name = name_of(head);
    let name = name.as_str();
    let defines = || args.iter().any(|arg| arg.contains(['=', '$']));
    if name.contains('$') || matches!(name, "eval" | "source" | ".") || name == "alias" && defines()
    {
        return Some(NOT_PLAIN);
    }
    if name == "notchling" {
        return (unseen_args(step) || !notchling_reads(args)).then_some(THROUGH_NOTCHLING);
    }
    if REMOVERS.contains(&name) {
        return removes(step, name, args, place);
    }
    if name == "find" && args.iter().any(|arg| arg == "-delete") && sweeps(dir, args, place) {
        return Some(DELETES);
    }
    let runs_input = program(name, args) == Program::Input;
    if SHELLS.contains(&name) && step.input.is_some() && runs_input {
        return Some(STDIN);
    }
    let check = Check::Confined(place);
    let plain = format!("{name} {}", args.join(" "));
    let found = command_ask(cmd, dir, place.folder(), &check)
        .or_else(|| started_command_ask(&plain))
        .filter(|why| !stays_offline(name, args, why));
    if !code_in(step) {
        return found
            .or_else(|| paths_ask(cmd, dir, &check).filter(|why| !stays_offline(name, args, why)));
    }
    let given = step.input.as_ref().and_then(|input| input.body.as_deref());
    let given = given.filter(|_| runs_input);
    let mut texts = args.iter().chain(&cmd.env).map(String::as_str).chain(given);
    if texts.any(|text| place.names_socket(text)) {
        return Some(THROUGH_NOTCHLING);
    }
    code_ask(dir, &args.join("\n"), place)
        .or_else(|| given.and_then(|code| code_ask(dir, code, place)))
}

pub(crate) fn ask(steps: &[Step], place: &Place) -> Option<&'static str> {
    steps.iter().find_map(|step| step_ask(step, place))
}

pub(crate) fn unnamed_ask(steps: &[Step], place: &Place) -> Option<&'static str> {
    let calls = |step: &Step| {
        let head = step.cmd.words.first();
        head.is_some_and(|head| name_of(head) == "notchling") && unseen_args(step)
    };
    let through = steps.iter().any(calls).then_some(THROUGH_NOTCHLING);
    through.or_else(|| shell_lost::ask(steps, place, false))
}

pub(crate) fn runs(steps: &[Step], folder: Option<&Path>) -> Vec<Run> {
    let mut written: Vec<String> = Vec::new();
    for step in steps {
        let dir = step.dir.as_deref();
        match step.cmd.words.split_first() {
            Some((head, to)) if head == WRITES => {
                written.extend(to.iter().flat_map(|to| forms(dir, to)));
            }
            _ => written.extend(writes_in("", &step.cmd, dir, folder)),
        }
    }
    let mut found = Vec::new();
    for step in steps {
        placed(&step.cmd, step.dir.as_deref(), &mut found);
    }
    found
        .into_iter()
        .map(|(path, sure)| {
            let fresh = forms(None, &path.to_string_lossy())
                .iter()
                .any(|form| written.iter().any(|to| covers(to, form)));
            Run { path, sure, fresh }
        })
        .collect()
}

#[cfg(all(test, unix))]
#[path = "shell_confined_tests.rs"]
mod tests;
