use crate::auto_hard_ask::{only_a_git_lock, path_ask, raw_command_ask, GIT_SETTINGS};
use crate::auto_review::INPUT_MAX;
use crate::shell_confined::Place;
use crate::shell_hard;
pub(crate) use crate::shell_paths::runs_files;
use crate::shell_paths::{paths_ask, runs_of, unclear, Walk};
use crate::shell_programs::{program, Program};
use crate::shell_sed::{sed_reads, sed_writes};
use crate::shell_split::{split, Command};
use crate::shell_wraps::{behind_waits, without};
use crate::shell_writes::{covers, writes_in};
use crate::tools::paths;
use std::path::Path;

pub(crate) const NOT_PLAIN: &str = "isn't plain enough to check";
const AS_USER: &str = "runs as another user";
pub(crate) const PUSHES: &str = "pushes to a remote";
pub(crate) const SENDS_GIT: &str = "sends Git history out";
pub(crate) const THROWS: &str = "throws away Git history or work";
pub(crate) const GIT_OPTION: &str = "uses a Git option that changes what runs";
pub(crate) const DELETES: &str = "deletes files recursively or by force";
pub(crate) const SENDS: &str = "sends data out";
pub(crate) const REMOTE: &str = "reaches another machine";
pub(crate) const INLINE: &str = "runs code given on the command line";
pub(crate) const STDIN: &str = "runs a script from its input";
pub(crate) const INSTALLS: &str = "installs software system-wide";
const PERMS: &str = "changes file owners or permissions";
const DISK: &str = "writes to a disk";
const STOPS: &str = "stops the machine";
const SYSTEM: &str = "changes how the system starts or runs";
const WRAPS: &str = "runs another command";
pub(crate) const RUNS_NEW: &str = "runs a file it wrote or fetched itself";

pub(crate) const SHELLS: &[&str] = &["sh", "bash", "dash", "zsh", "ksh", "fish", "csh", "tcsh"];
pub(crate) const SCRIPTS: &[&str] = &[
    "python",
    "python2",
    "python3",
    "node",
    "deno",
    "bun",
    "ruby",
    "perl",
    "php",
    "lua",
    "tsx",
    "ts-node",
    "rscript",
    "pwsh",
    "osascript",
];
const WRAPPERS: &[&str] = &[
    "timeout",
    "gtimeout",
    "caffeinate",
    "arch",
    "stdbuf",
    "watch",
    "script",
    "unbuffer",
    "flock",
    "ionice",
    "chroot",
    "parallel",
    "su",
    "pkexec",
    "runuser",
    "setsid",
    "taskpolicy",
];
const REMOTES: &[&str] = &[
    "nc",
    "ncat",
    "netcat",
    "socat",
    "telnet",
    "ftp",
    "tftp",
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "mosh",
    "rclone",
    "s3cmd",
    "aws",
    "gcloud",
    "gsutil",
    "az",
    "lftp",
    "smbclient",
    "mail",
    "sendmail",
    "xh",
    "xhs",
    "http",
    "https",
    "httpie",
];
const WRITERS: &[&str] = &[
    "cp", "mv", "ln", "tee", "install", "touch", "truncate", "ditto", "unlink", "rm", "sed",
    "rsync", "chmod", "chown",
];
const SYSTEM_TOOLS: &[&str] = &[
    "launchctl",
    "crontab",
    "systemctl",
    "pmset",
    "nvram",
    "csrutil",
    "spctl",
    "tccutil",
    "kextload",
    "networksetup",
    "scutil",
    "sysctl",
    "dscl",
    "profiles",
];
const PACKAGE_SWITCHES: &[&str] = &[
    "-g",
    "--global",
    "--global=true",
    "-a",
    "--all",
    "-l",
    "--long",
    "-p",
    "--parseable",
    "-r",
    "--recursive",
    "-s",
    "--silent",
    "-q",
    "--quiet",
    "--json",
];
const PACKAGE_OPTIONS: &[&str] = &[
    "--prefix",
    "--location",
    "--depth",
    "--loglevel",
    "--registry",
    "--cache",
    "--userconfig",
    "--globalconfig",
    "--workspace",
    "--filter",
    "-F",
    "--dir",
    "-C",
    "--cwd",
];
const PACKAGE_READS: &[&str] = &[
    "list", "ls", "la", "ll", "outdated", "view", "info", "show", "root", "prefix", "bin",
    "search", "why", "explain", "help",
];
const PACKAGERS: &[&str] = &[
    "apt",
    "apt-get",
    "yum",
    "dnf",
    "pacman",
    "zypper",
    "apk",
    "port",
    "snap",
    "flatpak",
    "mas",
    "softwareupdate",
    "installer",
    "pipx",
];

pub(crate) fn name_of(word: &str) -> String {
    let name = Path::new(word)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(word)
        .to_ascii_lowercase();
    let base = version_base(&name);
    if base != name && (SCRIPTS.contains(&base) || SHELLS.contains(&base)) {
        base.to_string()
    } else {
        name
    }
}

pub(crate) fn version_base(name: &str) -> &str {
    let mut chars = name.chars().rev();
    let letter = matches!(
        (chars.next(), chars.next()),
        (Some(last), Some(before)) if last.is_ascii_alphabetic() && before.is_ascii_digit()
    );
    let name = if letter {
        &name[..name.len() - 1]
    } else {
        name
    };
    name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-' || c == '_')
}

fn short_flag(arg: &str) -> Option<&str> {
    arg.strip_prefix('-')
        .filter(|rest| !rest.starts_with('-') && !rest.is_empty())
}

fn has_short(args: &[String], letters: &[char]) -> bool {
    args.iter()
        .filter_map(|arg| short_flag(arg))
        .any(|flags| flags.chars().any(|c| letters.contains(&c)))
}

fn has(args: &[String], words: &[&str]) -> bool {
    args.iter().any(|arg| words.contains(&arg.as_str()))
}

fn has_prefix(args: &[String], prefixes: &[&str]) -> bool {
    args.iter()
        .any(|arg| prefixes.iter().any(|prefix| arg.starts_with(prefix)))
}

pub(crate) fn ask(command: &str, folder: Option<&Path>) -> Option<&'static str> {
    ask_but(command, folder, None)
}

pub(crate) fn ask_but(
    command: &str,
    folder: Option<&Path>,
    skipped: Option<&str>,
) -> Option<&'static str> {
    if let Some(why) = raw_command_ask(command) {
        return Some(why);
    }
    if command.chars().count() > INPUT_MAX {
        return Some(NOT_PLAIN);
    }
    let parsed = split(command);
    if !parsed.plain {
        return Some(NOT_PLAIN);
    }
    let after_fetch = |i: usize| {
        parsed.commands[..i].iter().any(|c| {
            behind_waits(c)
                .words
                .first()
                .is_some_and(|w| matches!(name_of(w).as_str(), "curl" | "wget"))
        })
    };
    let mut walk = Walk::new(folder);
    let mut written: Vec<String> = Vec::new();
    for (i, raw) in parsed.commands.iter().enumerate() {
        let whole = walk.expand(raw);
        let waits = raw.words.len() - behind_waits(raw).words.len();
        let cmd = without(&whole, waits);
        let dir = walk.dir();
        let dir = dir.as_deref();
        let name = cmd.words.first().map(|w| name_of(w)).unwrap_or_default();
        let reads_input = SHELLS.contains(&name.as_str()) || SCRIPTS.contains(&name.as_str());
        let runs_new = || {
            runs_of(&cmd, dir)
                .iter()
                .any(|file| written.iter().any(|w| covers(w, file)))
        };
        let why = command_ask(&cmd, dir, folder, &Check::Exact)
            .filter(|why| Some(*why) != skipped)
            .or_else(|| paths_ask(&cmd, dir, &Check::Exact))
            .or_else(|| (reads_input && after_fetch(i)).then_some(STDIN))
            .or_else(|| runs_new().then_some(RUNS_NEW));
        if why.is_some() {
            return why;
        }
        let part = parsed.parts.get(i).map(|part| &part[..]).unwrap_or("");
        written.extend(writes_in(part, &cmd, dir, folder));
        if !walk.step(&whole) {
            return Some(NOT_PLAIN);
        }
    }
    shell_hard::ask(command, folder)
}

pub(crate) enum Check<'a> {
    Exact,
    Confined(&'a Place),
}

impl Check<'_> {
    pub fn exact(&self) -> bool {
        matches!(self, Check::Exact)
    }

    pub fn path_ask(&self, dir: Option<&Path>, given: &str) -> Option<&'static str> {
        match self {
            Check::Confined(place) => place.path_ask(dir, given),
            Check::Exact => path_ask(dir, given),
        }
    }
}

pub(crate) fn command_ask(
    cmd: &Command,
    folder: Option<&Path>,
    root: Option<&Path>,
    check: &Check,
) -> Option<&'static str> {
    let (head, args) = cmd.words.split_first()?;
    let name = name_of(head);
    if name.contains('$') {
        return Some(NOT_PLAIN);
    }
    if name == "git"
        && cmd
            .env
            .iter()
            .any(|e| e.to_ascii_uppercase().starts_with("GIT_"))
    {
        return Some(GIT_OPTION);
    }
    if WRITERS.contains(&name.as_str()) && !(name == "sed" && sed_reads(args)) {
        if check.exact() && args.iter().any(|arg| unclear(cmd, arg)) {
            return Some(NOT_PLAIN);
        }
        let target = match check {
            Check::Confined(place) if name == "sed" => sed_writes(args)
                .iter()
                .find_map(|to| place.path_ask(folder, to)),
            _ => args
                .iter()
                .filter(|arg| !arg.starts_with('-'))
                .find_map(|arg| {
                    let why = check.path_ask(folder, arg)?;
                    let removes = matches!(name.as_str(), "rm" | "unlink");
                    (!(removes && only_a_git_lock(why, folder, arg))).then_some(why)
                }),
        };
        if target.is_some() {
            return target;
        }
    }
    let name = name.as_str();
    match name {
        "sudo" | "doas" => Some(AS_USER),
        "git" => git_ask(args),
        "rm" => (has_short(args, &['r', 'R', 'f']) || has(args, &["--recursive", "--force"]))
            .then_some(DELETES),
        "shred" | "srm" => Some(DELETES),
        "curl" => curl_ask(args),
        "wget" => has_prefix(args, &["--post", "--body", "--method"]).then_some(SENDS),
        "chown" | "chgrp" | "chflags" | "chattr" | "setfacl" => Some(PERMS),
        "chmod" => chmod_ask(args),
        "dd" | "diskutil" | "hdiutil" | "fdisk" | "gpt" | "asr" => Some(DISK),
        "shutdown" | "reboot" | "halt" | "poweroff" => Some(STOPS),
        "defaults" => has(args, &["write", "delete", "import", "rename"]).then_some(SYSTEM),
        "brew" => args
            .iter()
            .find(|arg| !arg.starts_with('-'))
            .is_some_and(|sub| {
                !matches!(
                    sub.as_str(),
                    "list"
                        | "info"
                        | "search"
                        | "doctor"
                        | "config"
                        | "--version"
                        | "outdated"
                        | "deps"
                        | "desc"
                        | "home"
                        | "leaves"
                        | "uses"
                        | "commands"
                        | "help"
                )
            })
            .then_some(INSTALLS),
        "bun" if check.exact() && matches!(program(name, args), Program::Text) => Some(INLINE),
        "npm" | "pnpm" | "yarn" | "bun" => package_ask(name, cmd, folder, root, check),
        "pip" | "pip3" | "uv" => pip_ask(args),
        "cargo" | "go" | "gem" | "rustup" => {
            (args.first().map(String::as_str) == Some("install")).then_some(INSTALLS)
        }
        _ if name.starts_with("mkfs") || name.starts_with("newfs") => Some(DISK),
        _ if tells_about_itself(name, args) => None,
        _ if SHELLS.contains(&name) => shell_ask(name, cmd, check),
        _ if SCRIPTS.contains(&name) => script_ask(name, args),
        _ if WRAPPERS.contains(&name) => Some(WRAPS),
        _ if remote(name, args) => Some(REMOTE),
        _ if PACKAGERS.contains(&name) => Some(INSTALLS),
        _ if SYSTEM_TOOLS.contains(&name) => Some(SYSTEM),
        _ => None,
    }
}

pub(crate) fn remote(name: &str, args: &[String]) -> bool {
    let talks = |arg: &String| arg.starts_with("s_");
    REMOTES.contains(&name) || name == "openssl" && (args.is_empty() || args.iter().any(talks))
}

fn shell_ask(name: &str, cmd: &Command, check: &Check) -> Option<&'static str> {
    let args = cmd.words.get(1..)?;
    match program(name, args) {
        Program::Input => Some(STDIN),
        Program::Text if check.exact() => Some(NOT_PLAIN),
        Program::File(at) if check.exact() => args
            .iter()
            .take(at + 1)
            .any(|arg| unclear(cmd, arg))
            .then_some(NOT_PLAIN),
        _ => None,
    }
}

fn package_ask(
    name: &str,
    cmd: &Command,
    dir: Option<&Path>,
    root: Option<&Path>,
    check: &Check,
) -> Option<&'static str> {
    let args = cmd.words.get(1..)?;
    if reads_packages(name, args) {
        return None;
    }
    if has(args, &["-g", "--global", "--global=true", "global"])
        || has_prefix(args, &["--location=global"])
    {
        return Some(INSTALLS);
    }
    args.iter()
        .enumerate()
        .filter_map(|(i, arg)| {
            if arg == "--prefix" {
                Some(args.get(i + 1).map(String::as_str).unwrap_or(""))
            } else {
                arg.strip_prefix("--prefix=")
            }
        })
        .find_map(|given| {
            check
                .path_ask(dir, given)
                .or_else(|| (!within(cmd, dir, root, given)).then_some(INSTALLS))
        })
}

fn reads_packages(name: &str, args: &[String]) -> bool {
    let mut words = Vec::new();
    let mut rest = args.iter().map(String::as_str);
    while let Some(arg) = rest.next() {
        if !arg.starts_with('-') {
            words.push(arg);
        } else if PACKAGE_OPTIONS.contains(&arg) {
            rest.next();
        } else if !PACKAGE_SWITCHES.contains(&arg) && !arg.contains('=') {
            break;
        }
    }
    match (name, words.as_slice()) {
        ("yarn", ["global", sub, ..]) => matches!(*sub, "list" | "bin" | "dir"),
        ("bun", ["pm", sub, ..]) => matches!(*sub, "ls" | "bin"),
        (_, [sub, ..]) => PACKAGE_READS.contains(sub),
        _ => false,
    }
}

fn within(cmd: &Command, dir: Option<&Path>, root: Option<&Path>, given: &str) -> bool {
    let (Some(dir), Some(root)) = (dir, root) else {
        return false;
    };
    if given.is_empty() || given.starts_with('~') || unclear(cmd, given) {
        return false;
    }
    let at = paths::lexical(&dir.join(given));
    let walked = paths::walked(&dir.join(given));
    match (paths::real(&at), walked, paths::real(root)) {
        (Ok(at), Some(walked), Ok(root)) => at.starts_with(&root) && walked.starts_with(&root),
        _ => false,
    }
}

pub(crate) fn tells_about_itself(name: &str, args: &[String]) -> bool {
    let [only] = args else {
        return false;
    };
    match only.as_str() {
        "--version" | "--help" | "-V" | "-VV" => true,
        "-v" => name == "node",
        _ => false,
    }
}

fn script_ask(name: &str, args: &[String]) -> Option<&'static str> {
    match program(name, args) {
        Program::Text => Some(INLINE),
        Program::Input => Some(STDIN),
        Program::Module(module) => module_ask(&module, args),
        Program::File(_) | Program::Nothing => None,
    }
}

fn module_ask(module: &str, args: &[String]) -> Option<&'static str> {
    match module {
        "pip" => pip_ask(args),
        "http.server" | "smtpd" | "ftplib" | "smtplib" => Some(REMOTE),
        _ => None,
    }
}

fn pip_ask(args: &[String]) -> Option<&'static str> {
    let installing = args
        .iter()
        .any(|arg| matches!(arg.as_str(), "install" | "uninstall"));
    let system = has(
        args,
        &["--user", "--break-system-packages", "--system", "tool"],
    ) || has_prefix(args, &["--prefix", "--root", "--target"]);
    (installing && system).then_some(INSTALLS)
}

fn chmod_ask(args: &[String]) -> Option<&'static str> {
    if has_short(args, &['R']) || has(args, &["--recursive"]) {
        return Some(PERMS);
    }
    let mode = args.iter().find(|arg| !arg.starts_with('-'))?;
    let symbolic = mode.contains('s')
        || mode.contains('t')
        || mode.contains("o+w")
        || mode.contains("a+w")
        || mode.starts_with("+w");
    let numeric = mode.bytes().all(|b| b.is_ascii_digit())
        && (mode.len() > 3 && !mode.starts_with('0')
            || mode
                .bytes()
                .last()
                .is_some_and(|b| matches!(b, b'2' | b'3' | b'6' | b'7')));
    (symbolic || numeric).then_some(PERMS)
}

fn curl_ask(args: &[String]) -> Option<&'static str> {
    let long = has_prefix(
        args,
        &[
            "--data",
            "--form",
            "--upload-file",
            "--json",
            "--post",
            "--config",
            "--mail-rcpt",
            "--ftp-",
            "--url-",
            "--variable",
        ],
    );
    let short = has_short(args, &['d', 'F', 'T', 'K']);
    let method = args.iter().enumerate().any(|(i, arg)| {
        let value = if arg == "-X" || arg == "--request" {
            args.get(i + 1).map(String::as_str)
        } else {
            arg.strip_prefix("--request=")
                .or_else(|| arg.strip_prefix("-X"))
        };
        value.is_some_and(|m| {
            !m.is_empty() && !m.eq_ignore_ascii_case("GET") && !m.eq_ignore_ascii_case("HEAD")
        })
    });
    (long || short || method || header_from_file(args)).then_some(SENDS)
}

fn header_from_file(args: &[String]) -> bool {
    args.iter().enumerate().any(|(i, arg)| {
        let attached = match arg.strip_prefix("--") {
            Some(long) if long.starts_with("head") || long.starts_with("proxy-h") => {
                long.split_once('=').map_or("", |(_, value)| value)
            }
            Some(_) => return false,
            None => match short_flag(arg).and_then(|flags| flags.split_once('H')) {
                Some((_, value)) => value,
                None => return false,
            },
        };
        let value = match attached {
            "" => args.get(i + 1).map_or("", String::as_str),
            attached => attached,
        };
        value.starts_with('@')
    })
}

fn git_ask(args: &[String]) -> Option<&'static str> {
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        if !arg.starts_with('-') {
            break;
        }
        match arg.as_str() {
            "-C" | "--git-dir" | "--work-tree" | "--namespace" | "--super-prefix" => i += 2,
            "-p"
            | "-P"
            | "--paginate"
            | "--no-pager"
            | "--bare"
            | "--no-replace-objects"
            | "--literal-pathspecs"
            | "--glob-pathspecs"
            | "--noglob-pathspecs"
            | "--icase-pathspecs"
            | "--no-optional-locks"
            | "--no-lazy-fetch"
            | "--no-advice" => i += 1,
            "--version" | "--help" | "-v" | "-h" | "--html-path" | "--man-path" | "--info-path" => {
                return None
            }
            a if [
                "--git-dir=",
                "--work-tree=",
                "--namespace=",
                "--super-prefix=",
            ]
            .iter()
            .any(|p| a.starts_with(p)) =>
            {
                i += 1
            }
            a if a.starts_with("-C") && a.len() > 2 => i += 1,
            _ => return Some(GIT_OPTION),
        }
    }
    let sub = args.get(i)?;
    if sub.contains('$') {
        return Some(NOT_PLAIN);
    }
    let rest = &args[i + 1..];
    let sub = sub.to_ascii_lowercase();
    match sub.as_str() {
        "push" => Some(PUSHES),
        "send-pack" | "send-email" | "http-push" | "bundle" | "imap-send" => Some(SENDS_GIT),
        "svn" | "p4" => has(rest, &["dcommit", "submit", "set-tree"]).then_some(PUSHES),
        "reset" => has(rest, &["--hard", "--merge", "--keep"]).then_some(THROWS),
        "clean" => (has_short(rest, &['f']) || has(rest, &["--force"])).then_some(THROWS),
        "branch" => {
            (has(rest, &["-D", "-M", "-C", "--force"]) || has_short(rest, &['f'])).then_some(THROWS)
        }
        "filter-branch" | "filter-repo" | "replace" => Some(THROWS),
        "checkout" | "switch" => (has(
            rest,
            &[
                ".",
                "--",
                "-f",
                "--force",
                "--discard-changes",
                "--ours",
                "--theirs",
            ],
        ) || has_prefix(rest, &[":/"]))
        .then_some(THROWS),
        "restore" => {
            let staged_only = has(rest, &["--staged", "-S"]) && !has(rest, &["--worktree", "-W"]);
            (!staged_only).then_some(THROWS)
        }
        "stash" => has(rest, &["drop", "clear"]).then_some(THROWS),
        "reflog" => has(rest, &["expire", "delete"]).then_some(THROWS),
        "update-ref" => has(rest, &["-d", "--stdin"]).then_some(THROWS),
        "prune" => Some(THROWS),
        "gc" => has_prefix(rest, &["--prune"]).then_some(THROWS),
        "config" => config_writes(rest).then_some(GIT_SETTINGS),
        "remote" => {
            has(rest, &["add", "set-url", "rename", "remove", "rm"]).then_some(GIT_SETTINGS)
        }
        "worktree" => (has(rest, &["remove"])
            && (has(rest, &["--force"]) || has_short(rest, &['f'])))
        .then_some(THROWS),
        _ => None,
    }
}

fn config_writes(rest: &[String]) -> bool {
    let reads = [
        "--get",
        "--get-all",
        "--get-regexp",
        "--list",
        "-l",
        "get",
        "list",
    ];
    if has(rest, &reads) {
        return false;
    }
    has_prefix(
        rest,
        &[
            "--unset",
            "--add",
            "--replace-all",
            "--rename-section",
            "--remove-section",
            "--edit",
            "-e",
            "set",
            "unset",
        ],
    ) || rest.iter().filter(|arg| !arg.starts_with('-')).count() >= 2
}

#[cfg(all(test, unix))]
#[path = "auto_shell_tests.rs"]
mod tests;
