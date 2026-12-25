use crate::auto_hard_ask::{forms, secret_in_url, SECRET_READ, SECRET_URL};
use crate::auto_shell::{name_of, Check, NOT_PLAIN, SCRIPTS, SHELLS};
use crate::sandbox_paths::sensitive;
use crate::shell_programs::{package_words, program, run_words, Program};
use crate::shell_split::{ends_in_a_name, part_of_name, split, Command, EDGE};
use crate::shell_values::BYTES_MADE_MOST;
use crate::shell_wraps::behind_waits;
use crate::tools::paths;
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub(crate) const PRINTS_ENV: &str = "prints the environment, which may hold secrets";

pub(crate) const READERS: &[&str] = &[
    "cat", "less", "more", "head", "tail", "tac", "grep", "egrep", "fgrep", "rg", "ag", "cp",
    "base64", "xxd", "od", "hexdump", "strings", "bat", "nl", "sort", "uniq", "cut", "awk", "gawk",
    "sed", "diff", "cmp", "zip", "tar", "openssl", "gpg", "jq", "yq", "comm", "column", "paste",
    "join", "fold", "rev", "pr", "fmt", "expand", "unexpand", "vis",
];
const GIT_SHOWS: &[&str] = &[
    "show", "diff", "log", "blame", "annotate", "grep", "cat-file", "archive", "difftool",
];
const PATTERN_FIRST: &[&str] = &[
    "grep", "egrep", "fgrep", "rg", "ag", "awk", "gawk", "sed", "jq", "yq",
];
const SECRET_NAMES: &str = r"\.(pem|p12|pfx|key|keystore|jks|gpg|asc)$|(^|/)id_[^/]*$|(^|/)\.(netrc|npmrc|pypirc|pgpass|git-credentials)$|(^|/)\.(ssh|aws|gnupg)/|(^|/)\.docker/config\.json$|keychain|(^|/)credentials(\.json)?$";
const PUBLIC_ENDS: &[&str] = &[".pub", ".example", ".sample", ".template", ".dist"];

fn secret_name(form: &str) -> bool {
    static NAMES: OnceLock<Option<Regex>> = OnceLock::new();
    NAMES
        .get_or_init(|| Regex::new(SECRET_NAMES).ok())
        .as_ref()
        .is_none_or(|re| re.is_match(form))
}

pub(crate) const EXTRACTS: &str = "unpacks an archive";
pub(crate) const ECHOES_SECRET: &str = "uses a variable that may hold a secret";
pub(crate) const GLOBS: [char; 4] = ['*', '?', '[', '{'];
const WORD_MAX: usize = 16 * 1024;
const SECRET_VARS: &[&str] = &[
    "TOKEN",
    "KEY",
    "SECRET",
    "PASS",
    "PW",
    "AUTH",
    "COOKIE",
    "CREDENTIAL",
    "PAT",
    "JWT",
    "PRIVATE",
    "SESSION",
    "BEARER",
    "HMAC",
    "SIGN",
    "DSN",
    "OTP",
];
const SECRET_ENDS: &[&str] = &["_URL", "_URI", "_DSN", "CONNECTION_STRING"];

pub(crate) fn secret_var(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    if matches!(name.as_str(), "PWD" | "OLDPWD") {
        return false;
    }
    let without_author = name
        .split('_')
        .filter(|token| *token != "AUTHOR")
        .collect::<Vec<_>>()
        .join("_")
        .replace("PATH", "_");
    SECRET_VARS.iter().any(|part| without_author.contains(part))
        || SECRET_ENDS.iter().any(|end| name.ends_with(end))
}

fn starts_a_name(c: char) -> bool {
    part_of_name(c) && !c.is_ascii_digit()
}

pub(crate) fn unresolved(word: &str) -> bool {
    word.match_indices('$')
        .any(|(at, _)| word[at + 1..].starts_with(starts_a_name))
}

pub(crate) fn unclear(cmd: &Command, value: &str) -> bool {
    unresolved(value)
        || value.contains(GLOBS)
            && cmd
                .words
                .iter()
                .zip(&cmd.glob)
                .any(|(word, glob)| *glob && word.ends_with(value))
}

fn secret_vars(word: &str) -> bool {
    word.match_indices('$').any(|(at, _)| {
        let name = word[at + 1..]
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        secret_var(&name)
    })
}

pub(crate) fn extracts(name: &str, args: &[String]) -> bool {
    let first = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str);
    match name {
        "tar" | "bsdtar" | "gtar" => tar_extracts(args),
        "unzip" => !args
            .iter()
            .any(|a| matches!(a.as_str(), "-l" | "-t" | "-v" | "-Z" | "-z" | "-tq" | "-lv")),
        "7z" | "7za" | "7zz" | "7zr" => matches!(first, Some("x" | "e")),
        "cpio" => args.iter().any(|a| {
            a == "--extract" || a.starts_with('-') && !a.starts_with("--") && a.contains('i')
        }),
        "ditto" => args.iter().any(|a| a == "-x" || a == "-xk"),
        _ => false,
    }
}

pub(crate) fn secret_word(form: &str) -> bool {
    sensitive(Path::new(form))
        || !PUBLIC_ENDS.iter().any(|end| form.ends_with(end)) && secret_name(form)
}

pub(crate) fn secret_path(dir: Option<&Path>, given: &str) -> bool {
    forms(dir, given).iter().any(|form| secret_word(form))
}

pub(crate) type Given = [(String, String)];

pub(crate) struct Walk {
    dir: Option<PathBuf>,
    vars: HashMap<String, String>,
}

impl Walk {
    pub(crate) fn new(folder: Option<&Path>) -> Walk {
        Walk {
            dir: folder.map(Path::to_path_buf),
            vars: HashMap::new(),
        }
    }

    pub(crate) fn dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    fn value<'a>(&'a self, name: &str, given: &'a Given) -> Option<&'a String> {
        let set = given.iter().find(|(set, _)| set == name);
        set.map(|(_, value)| value).or_else(|| self.vars.get(name))
    }

    fn expand_word(&self, word: &str, given: &Given) -> (String, bool) {
        let mut out = String::with_capacity(word.len());
        let mut globbed = false;
        let mut rest = word;
        while let Some(at) = rest.find('$') {
            out.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let len = after
                .char_indices()
                .take_while(|(i, c)| starts_a_name(*c) || *i > 0 && part_of_name(*c))
                .count();
            let end = len + usize::from(after[len..].starts_with(EDGE));
            match self.value(&after[..len], given).filter(|_| len > 0) {
                Some(value) => {
                    globbed |= value.contains(GLOBS);
                    out.push_str(value);
                    if end > len && ends_in_a_name(value) {
                        out.push(EDGE);
                    }
                }
                None => {
                    out.push('$');
                    out.push_str(&after[..end]);
                }
            }
            rest = &after[end..];
            if out.len() > WORD_MAX {
                return (word.to_string(), false);
            }
        }
        out.push_str(rest);
        (out, globbed)
    }

    pub(crate) fn expand(&self, cmd: &Command) -> Command {
        self.expand_with(cmd, &[])
    }

    pub(crate) fn expand_with(&self, cmd: &Command, given: &Given) -> Command {
        let mut made = 0;
        let mut expand = |word: &String| {
            if made > BYTES_MADE_MOST {
                return (word.clone(), false);
            }
            let out = self.expand_word(word, given);
            made += out.0.len();
            out
        };
        let words = cmd.words.iter().map(&mut expand).collect::<Vec<_>>();
        let env = cmd.env.iter().map(|set| expand(set).0).collect();
        Command {
            env,
            glob: words
                .iter()
                .enumerate()
                .map(|(i, (_, globbed))| *globbed || cmd.glob.get(i).copied().unwrap_or(false))
                .collect(),
            words: words.into_iter().map(|(word, _)| word).collect(),
            open: cmd.open.clone(),
            filled: cmd.filled.clone(),
        }
    }

    fn set(&mut self, assignment: &str) {
        if let Some((name, value)) = assignment.split_once('=') {
            if value.starts_with('~') {
                self.vars.remove(name);
            } else {
                self.vars.insert(name.to_string(), value.to_string());
            }
        }
    }

    pub(crate) fn step(&mut self, cmd: &Command) -> bool {
        let Some((head, args)) = cmd.words.split_first() else {
            cmd.env.iter().for_each(|e| self.set(e));
            return true;
        };
        match name_of(head).as_str() {
            "export" | "declare" | "typeset" | "local" | "readonly" => {
                args.iter()
                    .filter(|a| a.contains('=') && !a.starts_with('-'))
                    .for_each(|a| self.set(a));
                true
            }
            "unset" => {
                args.iter().for_each(|a| {
                    self.vars.remove(a.as_str());
                });
                true
            }
            "cd" | "pushd" => {
                let target = args
                    .iter()
                    .find(|a| !a.starts_with('-') || a.as_str() == "-");
                match target {
                    Some(t) if t != "-" && !unclear(cmd, t) && !t.starts_with('~') => {
                        let path = Path::new(t);
                        let joined = match &self.dir {
                            Some(dir) if !path.is_absolute() => dir.join(path),
                            _ => path.to_path_buf(),
                        };
                        self.dir = Some(paths::lexical(&joined));
                        true
                    }
                    _ => false,
                }
            }
            "popd" => false,
            _ => true,
        }
    }
}

pub(crate) fn option_values(args: &[String], shorts: &[char], longs: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        let next = || args.get(i + 1).cloned();
        let value = if arg.starts_with("--") {
            longs.iter().find_map(|long| {
                if arg == long {
                    next()
                } else {
                    arg.strip_prefix(*long)
                        .and_then(|rest| rest.strip_prefix('='))
                        .map(str::to_string)
                }
            })
        } else if let Some(body) = arg.strip_prefix('-').filter(|b| !b.is_empty()) {
            body.char_indices()
                .find(|(_, c)| shorts.contains(c))
                .and_then(|(at, c)| {
                    let attached = &body[at + c.len_utf8()..];
                    if attached.is_empty() {
                        next()
                    } else {
                        Some(attached.to_string())
                    }
                })
        } else {
            None
        };
        out.extend(value.filter(|v| v != "-"));
    }
    out
}

fn tar_extracts(args: &[String]) -> bool {
    args.first()
        .is_some_and(|a| !a.starts_with('-') && a.contains('x'))
        || args.iter().any(|a| {
            a == "--extract"
                || a == "--get"
                || a.starts_with('-') && !a.starts_with("--") && a.contains('x')
        })
}

fn awk_inplace(args: &[String]) -> Vec<String> {
    let inplace = args.windows(2).any(|w| w[0] == "-i" && w[1] == "inplace")
        || args
            .iter()
            .any(|a| matches!(a.as_str(), "-iinplace" | "--include=inplace"));
    if !inplace {
        return Vec::new();
    }
    let mut program = !args.iter().any(|a| a == "-f" || a.starts_with("--file"));
    let mut files = Vec::new();
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        if matches!(
            arg.as_str(),
            "-i" | "-f" | "-v" | "-F" | "--include" | "--file" | "--assign" | "--field-separator"
        ) {
            i += 2;
            continue;
        }
        if !arg.starts_with('-') {
            if program {
                program = false;
            } else if !arg.contains('=') {
                files.push(arg.clone());
            }
        }
        i += 1;
    }
    files
}

pub(crate) fn write_targets(name: &str, args: &[String]) -> Vec<String> {
    match name {
        "curl" => option_values(args, &['o'], &["--output", "--output-dir"]),
        "wget" => option_values(
            args,
            &['O', 'P', 'o', 'a'],
            &[
                "--output-document",
                "--directory-prefix",
                "--output-file",
                "--append-output",
            ],
        ),
        "tar" | "bsdtar" | "gtar" => {
            let mut out = option_values(args, &['C'], &["--directory"]);
            if out.is_empty() && tar_extracts(args) {
                out.push(".".into());
            }
            out
        }
        "unzip" | "ditto" => {
            let mut out = option_values(args, &['d'], &[]);
            if out.is_empty() && name == "unzip" {
                out.push(".".into());
            }
            out
        }
        "awk" | "gawk" => awk_inplace(args),
        "dd" => args
            .iter()
            .filter_map(|a| a.strip_prefix("of="))
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

fn flag_value(arg: &str) -> Option<&str> {
    if arg.starts_with('-') {
        arg.split_once('=').map(|(_, value)| value)
    } else {
        Some(arg)
    }
}

fn attached_path(arg: &str) -> Option<&str> {
    let body = arg
        .strip_prefix('-')
        .filter(|body| !body.starts_with('-'))?;
    let (at, _) = body.char_indices().skip(1).find(|(at, _)| {
        let tail = &body[*at..];
        tail.starts_with(['.', '/', '~']) || tail.starts_with("id_")
    })?;
    (!body[..at].ends_with('e')).then_some(&body[at..])
}

fn list_files(name: &str, args: &[String]) -> Vec<String> {
    match name {
        "file" => option_values(args, &['f', 'm'], &["--files-from", "--magic-file"]),
        "wc" | "du" => option_values(args, &[], &["--files0-from"]),
        "xargs" => option_values(args, &['a'], &["--arg-file"]),
        _ => Vec::new(),
    }
}

pub(crate) fn read_words<'a>(name: &str, args: &'a [String]) -> Vec<&'a str> {
    let ends = |arg: &str, letter: char, longs: &[&str]| {
        longs.contains(&arg)
            || arg.starts_with('-') && !arg.starts_with("--") && arg.ends_with(letter)
    };
    let patterns = ["--regexp", "--expression"];
    let files = ["--file", "--from-file"];
    let mut first = PATTERN_FIRST.contains(&name);
    let mut out = Vec::new();
    let mut words = args.iter().map(String::as_str);
    while let Some(arg) = words.next() {
        let takes = PATTERN_FIRST.contains(&name);
        if takes && ends(arg, 'e', &patterns) {
            first = false;
            words.next();
        } else if takes && ends(arg, 'f', &files) {
            first = false;
            out.extend(words.next());
        } else if arg.starts_with('-') {
            let named = |long: &&str| arg.starts_with(&format!("{long}="));
            let short =
                !arg.starts_with("--") && matches!(arg.as_bytes().get(1), Some(b'e' | b'f'));
            first &= !(takes && (short || patterns.iter().chain(&files).any(named)));
            out.extend(flag_value(arg).or_else(|| attached_path(arg)));
        } else if !std::mem::take(&mut first) {
            out.push(arg);
        }
    }
    out
}

pub(crate) fn git_shows_secret(dir: Option<&Path>, args: &[String]) -> bool {
    let Some(at) = args
        .iter()
        .position(|arg| GIT_SHOWS.contains(&arg.as_str()))
    else {
        return false;
    };
    let rest = &args[at + 1..];
    let end = rest.iter().position(|arg| arg == "--");
    rest.iter().enumerate().any(|(i, arg)| {
        let named = end.is_some_and(|end| i > end);
        if arg.starts_with('-') && !named {
            return false;
        }
        let path = match arg.split_once(':') {
            Some((_, path)) if !named => path,
            _ => arg.as_str(),
        };
        let there = || dir.is_some_and(|dir| dir.join(path).exists());
        (named || path != arg || there()) && secret_path(dir, path)
    })
}

pub(crate) fn paths_ask(cmd: &Command, dir: Option<&Path>, check: &Check) -> Option<&'static str> {
    let exact = check.exact();
    let (head, args) = cmd.words.split_first()?;
    let name = name_of(head);
    let name = name.as_str();
    if args
        .iter()
        .any(|arg| arg.contains("://") && secret_in_url(arg))
    {
        return Some(SECRET_URL);
    }
    let only_flags = args.iter().all(|a| a.starts_with('-'));
    if name == "printenv"
        || matches!(name, "export" | "declare" | "typeset" | "env") && only_flags
        || name == "set" && args.is_empty()
    {
        return Some(PRINTS_ENV);
    }
    if args.iter().any(|a| secret_vars(a)) {
        return Some(ECHOES_SECRET);
    }
    if extracts(name, args) {
        return Some(EXTRACTS);
    }
    if name == "git" && git_shows_secret(dir, args) {
        return Some(SECRET_READ);
    }
    let lists = list_files(name, args);
    if lists.iter().any(|list| secret_path(dir, list)) {
        return Some(SECRET_READ);
    }
    if READERS.contains(&name) {
        for value in read_words(name, args) {
            if exact && unclear(cmd, value) {
                return Some(NOT_PLAIN);
            }
            if secret_path(dir, value) {
                return Some(SECRET_READ);
            }
        }
    }
    if SHELLS.contains(&name) || SCRIPTS.contains(&name) {
        let file = match program(name, args) {
            Program::File(at) => args.get(at),
            _ => None,
        };
        if exact && file.is_some_and(|file| unclear(cmd, file)) {
            return Some(NOT_PLAIN);
        }
    }
    for target in write_targets(name, args) {
        if exact && unclear(cmd, &target) {
            return Some(NOT_PLAIN);
        }
        if let Some(why) = check.path_ask(dir, &target) {
            return Some(why);
        }
    }
    None
}

pub(crate) fn runs_files(command: &str, folder: Option<&Path>) -> Vec<String> {
    let parsed = split(command);
    let mut walk = Walk::new(folder);
    let mut out = Vec::new();
    for raw in &parsed.commands {
        let cmd = walk.expand(raw);
        let dir = walk.dir();
        out.extend(runs_of(&cmd, dir.as_deref()));
        if !walk.step(&cmd) {
            break;
        }
    }
    out
}

pub(crate) fn runs_of(cmd: &Command, dir: Option<&Path>) -> Vec<String> {
    run_words(cmd)
        .iter()
        .flat_map(|(file, _)| forms(dir, file))
        .collect()
}

pub(crate) const SYSTEM_BINS: &[&str] = &[
    "/bin/",
    "/sbin/",
    "/usr/",
    "/opt/homebrew/",
    "/system/",
    "/nix/",
];

const SYSTEM_APPS: &[&str] = &[
    "/applications/",
    "/library/developer/",
    "/library/frameworks/",
];

pub(crate) fn system_program(path: &Path) -> bool {
    path.canonicalize().is_ok_and(|real| {
        let real = real.to_string_lossy().to_ascii_lowercase();
        SYSTEM_BINS
            .iter()
            .chain(SYSTEM_APPS)
            .any(|bin| real.starts_with(bin))
    })
}

pub(crate) fn placed(cmd: &Command, dir: Option<&Path>, out: &mut Vec<(PathBuf, bool)>) {
    let cmd = &behind_waits(cmd);
    for (file, sure) in run_words(cmd).into_iter().chain(package_words(cmd, dir)) {
        let lower = file.to_ascii_lowercase();
        if SYSTEM_BINS.iter().any(|bin| lower.starts_with(bin)) {
            continue;
        }
        let path = Path::new(&file);
        let joined = match dir {
            Some(dir) if !path.is_absolute() => dir.join(path),
            _ => path.to_path_buf(),
        };
        out.push((paths::taken(&joined), sure));
    }
}

pub(crate) fn run_paths(command: &str, folder: Option<&Path>) -> Vec<(PathBuf, bool)> {
    let parsed = split(command);
    let mut walk = Walk::new(folder);
    let mut out = Vec::new();
    for raw in &parsed.commands {
        let cmd = walk.expand(raw);
        placed(&cmd, walk.dir().as_deref(), &mut out);
        if !walk.step(&cmd) {
            break;
        }
    }
    out
}

#[cfg(all(test, unix))]
#[path = "shell_paths_tests.rs"]
mod tests;
