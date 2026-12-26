use crate::auto_shell::tells_about_itself;
use crate::forge::github;
use crate::shell_confined::Place;
use crate::shell_git::git_looks;
use crate::shell_hard::hard;
use crate::shell_literal::literal;
use crate::shell_loose::{Step, READS, WRITES};
use crate::shell_options::{tool, Options, Tool};
use crate::shell_paths::GLOBS;
use crate::shell_sed::sed_reads;
use crate::shell_trees::Printed;
use std::path::{Path, PathBuf};

const TALKS: &[&str] = &[
    "echo", ":", "true", "false", "seq", "sleep", "tr", "basename", "dirname", "which", "type",
    "whoami", "id", "uname", "sw_vers", "nproc",
];
const AWK_ACTS: &[&str] = &[
    "system", "getline", "close", "ENVIRON", "ARG", "SYMTAB", "FUNCTAB", "PROCINFO", "@", "|", ">",
];
pub(crate) const JQ_ACTS: &[&str] = &["env", "ENV", "import", "include", "modulemeta"];
const TESTS: &[&str] = &[
    "-a", "-b", "-c", "-d", "-e", "-f", "-g", "-h", "-k", "-n", "-p", "-r", "-s", "-t", "-u", "-w",
    "-x", "-z", "-G", "-L", "-N", "-O", "-S", "-o", "-eq", "-ne", "-lt", "-le", "-gt", "-ge",
    "-nt", "-ot", "-ef",
];
const FIND_ALONE: &[&str] = &[
    "(", ")", "!", "-a", "-and", "-o", "-or", "-not", "-print", "-print0", "-ls", "-prune",
    "-quit", "-empty", "-xdev", "-mount", "-depth", "-true", "-false",
];
const FIND_TEXTS: &[&str] = &[
    "-name",
    "-iname",
    "-path",
    "-ipath",
    "-regex",
    "-iregex",
    "-type",
    "-maxdepth",
    "-mindepth",
    "-size",
    "-mtime",
    "-mmin",
    "-atime",
    "-amin",
    "-ctime",
    "-cmin",
    "-perm",
    "-user",
    "-group",
    "-links",
    "-inum",
    "-printf",
];
const NAMES_UP: &[char] = &['.', '*', '?', '['];
pub(crate) const VERSIONS: &[&str] = &[
    "awk",
    "bash",
    "brew",
    "cc",
    "clang",
    "cmake",
    "curl",
    "docker",
    "gcc",
    github::CLI,
    "git",
    "grep",
    "helm",
    "java",
    "jq",
    "kubectl",
    "make",
    "node",
    "npm",
    "perl",
    "php",
    "pip3",
    "python3",
    "rg",
    "ruby",
    "sed",
    "sh",
    "sqlite3",
    "swift",
    "tmux",
    "xcodebuild",
    "zsh",
];
const DF: Tool = Tool::new("df", "hkmHiPlag", "tTB", "", "human-readable total");

pub(crate) struct Words<'a> {
    pub dir: Option<&'a Path>,
    pub args: &'a [String],
    pub globs: &'a [bool],
    pub place: &'a Place,
}

impl Words<'_> {
    pub fn glob(&self, at: usize) -> bool {
        self.globs.get(at).copied().unwrap_or(true)
    }

    pub fn at(&self, word: &str) -> Option<PathBuf> {
        self.dir.map(|dir| dir.join(word))
    }

    fn shown(&self, word: &str) -> bool {
        word == "-" || self.place.shows(self.dir, word)
    }

    fn tame(&self, word: &str) -> bool {
        let Some(at) = word.find(GLOBS) else {
            return false;
        };
        let up = |part: &str| part.starts_with('.') && part[1..].starts_with(NAMES_UP);
        if word[at..].contains("..") || word.split('/').any(up) {
            return false;
        }
        let dash = |dir: PathBuf| {
            std::fs::read_dir(dir).is_ok_and(|names| {
                names
                    .filter_map(Result::ok)
                    .any(|entry| entry.file_name().to_string_lossy().starts_with('-'))
            })
        };
        at > 0 || self.at(".").is_some_and(|dir| !dash(dir))
    }

    pub fn operand(&self, at: usize) -> bool {
        self.args
            .get(at)
            .is_some_and(|word| self.shown(word) && (!self.glob(at) || self.tame(word)))
    }

    fn globs_are_tame(&self) -> bool {
        (0..self.args.len()).all(|at| !self.glob(at) || self.operand(at))
    }

    fn all_shown(&self, options: &Options) -> bool {
        options.paths.iter().all(|at| self.operand(*at))
            && options.checked.iter().all(|word| self.shown(word))
    }

    fn text<'t>(&'t self, options: &Options) -> &'t str {
        options.text.map_or("", |at| &self.args[at])
    }

    fn has(&self, word: &str, parts: &[&str]) -> bool {
        parts.iter().any(|part| word.contains(part))
    }
}

fn finds(words: &Words) -> bool {
    let options = |word: &&String| {
        let letters = word.strip_prefix('-').unwrap_or("");
        !letters.is_empty() && letters.chars().all(|c| "EsxdP".contains(c))
    };
    let mut at = words.args.iter().take_while(options).count();
    while words
        .args
        .get(at)
        .is_some_and(|word| !word.starts_with(['-', '(', '!']))
    {
        if !words.operand(at) {
            return false;
        }
        at += 1;
    }
    while let Some(word) = words.args.get(at) {
        let word = word.as_str();
        if words.glob(at) {
            return false;
        }
        at += 1;
        let digits = |word: &String| word.chars().all(|c| c.is_ascii_digit());
        if FIND_ALONE.contains(&word) {
            at += usize::from(word == "-depth" && words.args.get(at).is_some_and(digits));
            continue;
        }
        let file = word == "-newer";
        if !file && !FIND_TEXTS.contains(&word) || at >= words.args.len() || words.glob(at) {
            return false;
        }
        if file && !words.operand(at) {
            return false;
        }
        at += 1;
    }
    true
}

fn tests(name: &str, words: &Words) -> bool {
    let mut args = words.args;
    if name == "[" {
        match args.split_last() {
            Some((last, rest)) if last == "]" => args = rest,
            _ => return false,
        }
    }
    args.iter().enumerate().all(|(at, word)| {
        let known = !word.starts_with('-') || TESTS.contains(&word.as_str());
        let path = word.contains('/') || word.starts_with('~') || words.glob(at);
        known && !word.contains(['$', '`']) && (!path || words.operand(at))
    })
}

fn dates(words: &Words) -> bool {
    words.globs_are_tame()
        && words.args.iter().all(|word| {
            word.starts_with(['+'])
                || word.starts_with("-I")
                || matches!(word.as_str(), "-u" | "-R")
        })
}

pub(crate) fn only_prints(format: &str) -> bool {
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        let mut next = chars.next();
        if next == Some('%') {
            continue;
        }
        while next.is_some_and(|c| c.is_ascii_digit() || "-+ #'.".contains(c)) {
            next = chars.next();
        }
        if !next.is_some_and(|c| "sdiufxXocbqeg".contains(c)) {
            return false;
        }
    }
    true
}

fn acts_alone(name: &str, words: &Words) -> Option<bool> {
    Some(match name {
        "find" => finds(words),
        "git" => git_looks(Words { ..*words }),
        "test" | "[" => tests(name, words),
        "date" => dates(words),
        "arch" => words.args.is_empty(),
        "exit" => words.args.len() < 2 && words.args.iter().all(|word| word.parse::<u8>().is_ok()),
        "cd" => words.args.len() == 1 && !words.glob(0) && words.args[0] != "-" && words.operand(0),
        "printf" => {
            let format =
                |word: &String| !word.starts_with('-') && !words.glob(0) && only_prints(word);
            words.args.first().is_some_and(format) && words.globs_are_tame()
        }
        "df" => DF.read(words.args, words.globs).is_some() && words.globs_are_tame(),
        _ if TALKS.contains(&name) => words.globs_are_tame(),
        _ => return None,
    })
}

fn tool_looks(name: &str, tool: &Tool, words: &Words) -> bool {
    let Some(options) = tool.read(words.args, words.globs) else {
        return false;
    };
    let text = words.text(&options);
    let own = match name {
        "uniq" => {
            let only = |at: &usize| at + 1 == words.args.len() && !words.glob(*at);
            options.paths.first().is_none_or(only)
        }
        "awk" => !words.has(text, AWK_ACTS),
        "jq" => !words.has(text, JQ_ACTS),
        "sed" => options.has("n", &[]) && sed_reads(words.args),
        _ => true,
    };
    own && words.all_shown(&options)
}

fn starts_plainly(before: &[String], place: &Place) -> bool {
    let mut words = before.iter().map(String::as_str).peekable();
    while let Some(word) = words.next() {
        if !place.trusts(word) {
            return false;
        }
        let known = match word {
            "if" | "then" | "elif" | "else" | "fi" | "!" => true,
            "time" => {
                words.next_if_eq(&"-p");
                true
            }
            "timeout" | "gtimeout" => {
                let wait = words.next().unwrap_or("").trim_end_matches(['s', 'm']);
                !wait.is_empty() && wait.bytes().all(|b| b.is_ascii_digit())
            }
            _ => false,
        };
        if !known {
            return false;
        }
    }
    true
}

fn asks_what_it_is(step: &Step, place: &Place) -> bool {
    let asks = step.before.iter().rposition(|word| word == "command");
    let own = |at: usize| {
        let flag = step.before.get(at + 1).map(String::as_str);
        let names = step.before.get(at + 2..).unwrap_or(&[]);
        matches!(flag, Some("-v" | "-V"))
            && !names
                .iter()
                .any(|name| name.contains(['/', '~', '*', '?', '[']))
            && starts_plainly(&step.before[..at], place)
    };
    step.cmd.words.is_empty() && asks.is_some_and(own)
}

fn looks(step: &Step, place: &Place) -> bool {
    let dir = step.dir.as_deref();
    let plain = step.cmd.env.is_empty() && step.input.is_none() && !step.nested;
    if !plain || !place.shows(dir, ".") {
        return false;
    }
    if asks_what_it_is(step, place) {
        return true;
    }
    let Some((head, args)) = step.cmd.words.split_first() else {
        return false;
    };
    let name = head.as_str();
    let words = Words {
        dir,
        args,
        globs: step.cmd.glob.get(1..).unwrap_or(&[]),
        place,
    };
    match name {
        WRITES => return args.iter().all(|to| to == "/dev/null"),
        READS => return (0..args.len()).all(|at| !words.glob(at) && words.operand(at)),
        _ => {}
    }
    if !starts_plainly(&step.before, place)
        || step.many && name != "find"
        || step.cmd.glob.first().copied().unwrap_or(true) && name != "["
        || name.contains('/')
        || !place.trusts(name)
    {
        return false;
    }
    if tells_about_itself(name, args) {
        return VERSIONS.contains(&name) && place.owns(name);
    }
    match (acts_alone(name, &words), tool(name)) {
        (Some(looks), _) => looks,
        (None, Some(tool)) => tool_looks(name, tool, &words),
        _ => false,
    }
}

pub(crate) fn only_looks(command: &str, steps: &[Step], place: &Place, printed: &Printed) -> bool {
    literal(command)
        && printed.no_secret()
        && !steps.is_empty()
        && steps.iter().all(|step| looks(step, place))
        && !hard(command, place.folder())
}

#[cfg(all(test, unix))]
#[path = "shell_reads_tests.rs"]
mod tests;
