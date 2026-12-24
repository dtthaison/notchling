use crate::auto_shell::{name_of, tells_about_itself};
use crate::git_index::names_in_git;
use crate::shell_confined::{notchling_reads, recursive as removes_folders, REMOVERS};
use crate::shell_hard::hard;
use crate::shell_loose::{read, Step, READS, WRITES};
use crate::shell_options::tool;
use crate::shell_paths::{option_values, read_words, system_program, GLOBS};
use crate::shell_programs::PRELOAD_VARS;
use crate::shell_reads::VERSIONS;
use crate::shell_sed::{sed_files, sed_writes};
use crate::shell_split::EDGE;
use crate::shell_trees::{follows, git_prints, recursion, Reach};
use crate::shell_writes::{recursive as copies_folders, sources, targets_of};
use crate::tools::paths::taken;
use globset::GlobBuilder;
use std::path::{Path, PathBuf};

const MATCHES_MOST: usize = 2_000;
const SILENT: &[&str] = &[
    "echo",
    "printf",
    "true",
    "false",
    ":",
    "seq",
    "sleep",
    "basename",
    "dirname",
    "which",
    "type",
    "whoami",
    "id",
    "uname",
    "sw_vers",
    "nproc",
    "pwd",
    "arch",
    "hostname",
    "expr",
    "ls",
    "tree",
    "stat",
    "du",
    "df",
    "realpath",
    "readlink",
    "test",
    "[",
    "[[",
    "exit",
    "return",
    "shift",
    "wait",
    "break",
    "continue",
    "cd",
    "chdir",
    "pushd",
    "popd",
    "export",
    "declare",
    "typeset",
    "local",
    "readonly",
    "unset",
    "set",
    "read",
    "mapfile",
    "readarray",
    "tr",
    "date",
    "yes",
    "clear",
];
const CONTENT: &[&str] = &[
    "cat",
    "less",
    "more",
    "head",
    "tail",
    "tac",
    "nl",
    "base64",
    "xxd",
    "od",
    "hexdump",
    "strings",
    "bat",
    "wc",
    "sort",
    "uniq",
    "cut",
    "paste",
    "join",
    "comm",
    "fold",
    "rev",
    "pr",
    "fmt",
    "expand",
    "unexpand",
    "vis",
    "column",
    "cmp",
    "diff",
    "md5",
    "md5sum",
    "shasum",
    "sha1sum",
    "sha256sum",
    "sha512sum",
    "cksum",
    "sum",
    "file",
    "zcat",
    "gzcat",
    "bzcat",
    "xzcat",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "ag",
    "awk",
    "gawk",
    "jq",
    "yq",
];
const ONLY_LOOK: &[&str] = &[
    "cat",
    "head",
    "tail",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "wc",
    "ls",
    "echo",
    "printf",
    "file",
    "stat",
    "du",
    "md5",
    "md5sum",
    "shasum",
    "sha256sum",
    "basename",
    "dirname",
    "test",
    "[",
];
const RUNNERS: &[&str] = &[
    "npx", "pnpx", "bunx", "direnv", "asdf", "rbenv", "pyenv", "nodenv", "bundle", "yarn", "npm",
    "pnpm", "mise", "poetry", "pipenv", "pdm", "rye", "hatch", "uv",
];
const STEERS: &[&str] = &[
    "PATH",
    "IFS",
    "CDPATH",
    "HOME",
    "RIPGREP_CONFIG_PATH",
    "GREP_OPTIONS",
];
const PACKERS: &[&str] = &[
    "gzip", "gunzip", "xz", "unxz", "bzip2", "bunzip2", "zstd", "unzstd", "lzma", "unlzma", "lz4",
    "pigz", "compress",
];
const AWK_ACTS: &[&str] = &[
    "system", "getline", "ENVIRON", "ARG", "SYMTAB", "PROCINFO", "@", "|", ">",
];
const JQ_ACTS: &[&str] = &["import", "include", "modulemeta"];
const EACH: &[&str] = &["-exec", "-execdir", "-ok", "-okdir"];
const GIT_NAMES: &[&str] = &[
    "status",
    "log",
    "show",
    "diff",
    "branch",
    "rev-parse",
    "rev-list",
    "ls-files",
    "ls-tree",
    "remote",
    "tag",
    "describe",
    "merge-base",
    "shortlog",
    "check-ignore",
    "for-each-ref",
    "reflog",
    "show-ref",
    "symbolic-ref",
    "name-rev",
    "count-objects",
    "commit",
    "init",
    "version",
    "help",
];
const GIT_CHANGES: &[&str] = &[
    "checkout",
    "switch",
    "restore",
    "reset",
    "revert",
    "merge",
    "rebase",
    "cherry-pick",
    "clean",
    "rm",
    "mv",
    "stash",
];

#[derive(Clone, Copy, Default)]
pub(crate) struct Walked {
    pub shown: bool,
    pub ignores: bool,
    pub links: bool,
}

pub(crate) enum Touch {
    Read(PathBuf),
    Write(PathBuf),
    ReadTree(PathBuf, Walked),
    WriteTree(PathBuf),
    Printed(PathBuf),
}

#[derive(Default)]
pub(crate) struct Touched {
    pub found: Vec<Touch>,
    pub unread: bool,
}

struct Finder<'a> {
    home: Option<&'a Path>,
    staged: bool,
    out: Touched,
}

fn steers(set: &str) -> bool {
    let name = set.split(['=', '+']).next().unwrap_or(set);
    STEERS.contains(&name)
        || PRELOAD_VARS.contains(&name)
        || ["GIT_", "DYLD_", "LD_"]
            .iter()
            .any(|start| name.starts_with(start))
}

fn expand(pattern: &Path) -> Option<Vec<PathBuf>> {
    let mut found = vec![PathBuf::new()];
    for part in pattern.components() {
        let text = part.as_os_str().to_str()?;
        if !text.contains(GLOBS) {
            found.iter_mut().for_each(|path| path.push(part));
            continue;
        }
        if text.contains("**") {
            return None;
        }
        let names = GlobBuilder::new(text)
            .literal_separator(true)
            .backslash_escape(true)
            .build()
            .ok()?
            .compile_matcher();
        let hidden = text.starts_with('.');
        let mut next = Vec::new();
        for dir in &found {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.filter_map(Result::ok) {
                let name = entry.file_name();
                let shown = hidden || !name.to_string_lossy().starts_with('.');
                if shown && names.is_match(Path::new(&name)) {
                    next.push(dir.join(name));
                }
            }
            if next.len() > MATCHES_MOST {
                return None;
            }
        }
        found = next;
    }
    found.retain(|path| path.symlink_metadata().is_ok());
    Some(found)
}

fn globbed(args: &[String], globs: &[bool], word: &str) -> bool {
    args.iter()
        .position(|arg| arg == word)
        .and_then(|at| globs.get(at).copied())
        .unwrap_or_else(|| word.contains(GLOBS))
}

impl Finder<'_> {
    fn unread(&mut self) {
        self.out.unread = true;
    }

    fn at_home(&self, word: &str) -> Option<String> {
        let rest = word
            .strip_prefix('~')
            .or_else(|| word.strip_prefix("$HOME"))
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))?;
        Some(format!("{}{rest}", self.home?.display()))
    }

    fn paths(&mut self, dir: Option<&Path>, word: &str, glob: bool) -> Vec<PathBuf> {
        let word = word.replace(EDGE, "");
        if matches!(word.as_str(), "" | "-" | "{}" | "/dev/null") {
            return Vec::new();
        }
        let word = self.at_home(&word).unwrap_or(word);
        if word.contains('$') || word.starts_with('~') {
            self.unread();
            return Vec::new();
        }
        let path = Path::new(&word);
        let whole = match dir {
            _ if path.is_absolute() => path.to_path_buf(),
            Some(dir) => dir.join(path),
            None => {
                self.unread();
                return Vec::new();
            }
        };
        if !glob || !word.contains(GLOBS) {
            return vec![taken(&whole)];
        }
        match expand(&whole) {
            Some(found) if found.is_empty() => vec![taken(&whole)],
            Some(found) => found.iter().map(|path| taken(path)).collect(),
            None => {
                self.unread();
                Vec::new()
            }
        }
    }

    fn reads(&mut self, dir: Option<&Path>, word: &str, glob: bool) {
        for path in self.paths(dir, word, glob) {
            self.out.found.push(Touch::Read(path));
        }
    }

    fn writes(&mut self, dir: Option<&Path>, word: &str, glob: bool) {
        for path in self.paths(dir, word, glob) {
            self.out.found.push(Touch::Write(path));
        }
    }

    fn reads_whole(&mut self, dir: Option<&Path>, word: &str, glob: bool, walked: Option<Walked>) {
        for path in self.paths(dir, word, glob) {
            self.out.found.push(match walked {
                Some(walked) if path.is_dir() => Touch::ReadTree(path, walked),
                _ => Touch::Read(path),
            });
        }
    }

    fn changes_whole(&mut self, dir: Option<&Path>, word: &str, glob: bool, whole: bool) {
        for path in self.paths(dir, word, glob) {
            if whole && path.is_dir() {
                self.out.found.push(Touch::WriteTree(path.clone()));
            }
            self.out.found.push(Touch::Write(path));
        }
    }

    fn operands(&mut self, dir: Option<&Path>, name: &str, args: &[String], globs: &[bool]) {
        for word in read_words(name, args) {
            let glob = globbed(args, globs, word);
            let word = word.rsplit_once("=@").map_or(word, |(_, file)| file);
            self.reads(dir, word.trim_start_matches('@'), glob);
        }
    }

    fn unknown(&mut self, dir: Option<&Path>, name: &str, args: &[String], globs: &[bool]) {
        self.unread();
        self.operands(dir, name, args, globs);
    }

    fn wrappers(&mut self, step: &Step) {
        let dir = step.dir.as_deref();
        let before = &step.before;
        if before
            .iter()
            .any(|word| RUNNERS.contains(&name_of(word).as_str()))
        {
            let globs = vec![false; before.len()];
            self.unknown(dir, "", before, &globs);
        }
        for pair in before.windows(2) {
            if pair[0] == "-o" || pair[0] == "--output" {
                self.writes(dir, &pair[1], false);
            }
        }
        if before.iter().any(|word| name_of(word) == "xargs") {
            for file in option_values(before, &['a'], &["--arg-file"]) {
                self.reads(dir, &file, false);
            }
        }
    }

    fn step(&mut self, step: &Step) {
        let cmd = &step.cmd;
        let dir = step.dir.as_deref();
        if cmd.env.iter().any(|set| steers(set)) {
            self.unread();
        }
        let Some((head, args)) = cmd.words.split_first() else {
            return;
        };
        let globs: Vec<bool> = args
            .iter()
            .enumerate()
            .map(|(at, arg)| {
                let option = arg.starts_with("--") && arg.contains('=');
                !option && cmd.glob.get(at + 1).copied().unwrap_or(false)
            })
            .collect();
        match head.as_str() {
            WRITES => {
                for (at, to) in args.iter().enumerate() {
                    self.writes(dir, to, globs[at]);
                }
                return;
            }
            READS => {
                for (at, from) in args.iter().enumerate() {
                    self.reads(dir, from, globs[at]);
                }
                return;
            }
            _ => {}
        }
        self.wrappers(step);
        let name = name_of(head);
        let name = name.as_str();
        let chosen = head.contains('$') || name != "[" && cmd.glob.first() == Some(&true);
        if chosen || head.contains('/') && !system_program(Path::new(head)) {
            self.unread();
        }
        let fed = step.before.iter().any(|word| name_of(word) == "xargs");
        if fed && !SILENT.contains(&name) {
            self.unread();
        }
        self.program(step, name, args, &globs);
    }

    fn program(&mut self, step: &Step, name: &str, args: &[String], globs: &[bool]) {
        let dir = step.dir.as_deref();
        if tells_about_itself(name, args) && VERSIONS.contains(&name) {
            return;
        }
        if !matches!(name, "git" | "sed") {
            let targets = targets_of(name, args);
            for file in &targets.files {
                self.writes(dir, file, file.contains(GLOBS));
            }
            for folder in &targets.dirs {
                self.changes_whole(dir, folder, false, true);
            }
        }
        match name {
            _ if SILENT.contains(&name) => self.silent(dir, name, args),
            _ if CONTENT.contains(&name) => self.content(step, name, args, globs),
            _ if REMOVERS.contains(&name) => {
                self.each_operand(dir, args, globs, removes_folders(args));
            }
            "mkdir" | "chmod" | "chown" | "chgrp" => self.each_operand(dir, args, globs, false),
            "touch" | "tee" | "truncate" => {}
            "cp" | "mv" | "ln" | "install" | "ditto" | "rsync" | "scp" => {
                self.copies(dir, name, args, globs)
            }
            "git" => self.git(dir, args, globs),
            "find" => self.find(dir, args, globs),
            "fd" | "fdfind" => {
                let runs = ["-x", "-X", "--exec", "--exec-batch"];
                if args.iter().any(|arg| runs.contains(&arg.as_str())) {
                    self.unread();
                }
            }
            "sed" => self.sed(dir, args, globs),
            "tar" | "bsdtar" | "gtar" => self.tar(dir, args, globs),
            "zip" => self.zip(dir, args, globs),
            "unzip" => self.operands(dir, name, args, globs),
            "dd" => {
                for from in args.iter().filter_map(|arg| arg.strip_prefix("if=")) {
                    self.reads(dir, from, from.contains(GLOBS));
                }
            }
            "notchling" if notchling_reads(args) => {}
            _ if PACKERS.contains(&name) => self.packs(dir, args, globs),
            _ => self.unknown(dir, name, args, globs),
        }
    }

    fn silent(&mut self, dir: Option<&Path>, name: &str, args: &[String]) {
        let declares = matches!(
            name,
            "export" | "declare" | "typeset" | "local" | "readonly"
        );
        if declares && args.iter().any(|arg| steers(arg))
            || name == "du" && args.iter().any(|arg| arg.starts_with("--files0-from"))
        {
            self.unread();
        }
        if name == "date"
            && args
                .iter()
                .any(|arg| arg.starts_with("-f") || arg.starts_with("--file"))
        {
            let globs = vec![false; args.len()];
            self.operands(dir, name, args, &globs);
        }
        if name == "tree" {
            for to in option_values(args, &['o'], &[]) {
                self.writes(dir, &to, false);
            }
        }
    }

    fn each_operand(&mut self, dir: Option<&Path>, args: &[String], globs: &[bool], whole: bool) {
        for (at, arg) in args.iter().enumerate() {
            if !arg.starts_with('-') {
                self.changes_whole(dir, arg, globs[at], whole);
            }
        }
    }

    fn content(&mut self, step: &Step, name: &str, args: &[String], globs: &[bool]) {
        let dir = step.dir.as_deref();
        let spec = tool(name);
        let options = spec.and_then(|spec| spec.read(args, globs));
        let operands: Vec<String> = match &options {
            Some(options) => options.paths.iter().map(|at| args[*at].clone()).collect(),
            None => {
                if spec.is_some() {
                    self.unread();
                }
                let words = read_words(name, args);
                words.into_iter().map(str::to_string).collect()
            }
        };
        let text = options
            .as_ref()
            .and_then(|options| options.text)
            .map_or("", |at| &args[at]);
        let acts = match name {
            "awk" | "gawk" => AWK_ACTS.iter().any(|act| text.contains(act)),
            "jq" => JQ_ACTS.iter().any(|act| text.contains(act)),
            "less" => args.iter().any(|arg| {
                arg.starts_with("-o") || arg.starts_with("-O") || arg.starts_with("--log")
            }),
            "yq" => args
                .iter()
                .any(|arg| arg.starts_with("-i") || arg.starts_with("--inplace")),
            "ag" => args.iter().any(|arg| arg.starts_with("--pager")),
            _ => false,
        };
        if acts {
            self.unread();
        }
        match name {
            "sort" | "base64" => {
                for to in option_values(args, &['o'], &["--output"]) {
                    self.writes(dir, &to, false);
                }
            }
            "uniq" | "xxd" if operands.len() > 1 => {
                if let Some(to) = operands.last() {
                    self.writes(dir, to, globbed(args, globs, to));
                }
            }
            _ => {}
        }
        if name == "rg"
            && args
                .iter()
                .any(|arg| arg == "--files" || arg == "--type-list")
        {
            return;
        }
        let reach = recursion(name, args);
        let chooses = args.iter().any(|arg| {
            arg.starts_with("--glob")
                || arg.starts_with("--iglob")
                || arg.starts_with('-') && !arg.starts_with("--") && arg.contains('g')
        });
        let walked = (reach.is_some() || name == "diff").then(|| Walked {
            shown: reach == Some(Reach::Shown) && !chooses,
            ignores: matches!(reach, Some(Reach::Shown | Reach::Hidden)) && !chooses,
            links: follows(name, args),
        });
        for word in &operands {
            self.reads_whole(dir, word, globbed(args, globs, word), walked);
        }
        let fed = step.piped && matches!(name, "rg" | "ag");
        if let Some(walked) = walked.filter(|_| operands.is_empty() && name != "diff" && !fed) {
            self.reads_whole(dir, ".", false, Some(walked));
        }
    }

    fn copies(&mut self, dir: Option<&Path>, name: &str, args: &[String], globs: &[bool]) {
        let (from, _) = sources(name, args);
        let whole = matches!(name, "mv" | "rsync" | "ditto") || copies_folders(args);
        let walked = whole.then_some(Walked {
            shown: false,
            ignores: false,
            links: name != "mv",
        });
        for word in &from {
            let glob = globbed(args, globs, word);
            if name == "mv" {
                self.changes_whole(dir, word, glob, true);
            }
            self.reads_whole(dir, word, glob, walked);
        }
        let remote = |word: &String| word.contains(':');
        let runs = |arg: &String| {
            arg.starts_with("-e")
                || ["--rsh", "--files-from", "--del", "--rsync-path"]
                    .iter()
                    .any(|long| arg.starts_with(long))
        };
        let elsewhere = name == "rsync" && args.iter().any(|arg| remote(arg) || runs(arg));
        if matches!(name, "scp" | "ln") || elsewhere {
            self.unread();
        }
    }

    fn git(&mut self, dir: Option<&Path>, args: &[String], globs: &[bool]) {
        let Some(mut dir) = dir.map(Path::to_path_buf) else {
            self.unread();
            return;
        };
        let mut at = 0;
        loop {
            match args.get(at).map(String::as_str) {
                Some("--no-pager" | "-P") => at += 1,
                Some("-C") => {
                    let to = args.get(at + 1).map(String::as_str).unwrap_or("");
                    let Some(to) = self.paths(Some(&dir), to, false).pop() else {
                        self.unread();
                        return;
                    };
                    dir = to;
                    at += 2;
                }
                Some("--version" | "--help") => return,
                Some(word) if word.starts_with('-') => {
                    self.unread();
                    return;
                }
                _ => break,
            }
        }
        let Some(sub) = args.get(at).map(String::as_str) else {
            return;
        };
        let rest = &args[at + 1..];
        let globs = globs.get(at + 1..).unwrap_or(&[]);
        let first = rest.first().map(String::as_str);
        let lists = matches!(sub, "stash" | "worktree") && first == Some("list");
        let prints = matches!(sub, "blame" | "annotate") || git_prints(args);
        match sub {
            _ if lists && !prints => {}
            "diff" | "show" | "log" | "grep" | "blame" | "annotate" | "stash" if prints => {
                self.git_prints(&dir, rest, globs)
            }
            "add" | "stage" => {
                self.staged = true;
                for (at, word) in rest.iter().enumerate() {
                    if !word.starts_with('-') && !dir.join(word).is_dir() {
                        self.reads(Some(&dir), word, globs.get(at) == Some(&true));
                    }
                }
            }
            _ if GIT_NAMES.contains(&sub) => self.git_takes(&dir, rest),
            _ if GIT_CHANGES.contains(&sub) => self.git_changes(&dir, sub, rest, globs),
            _ => self.unknown(Some(&dir), "git", rest, globs),
        }
    }

    fn git_takes(&mut self, dir: &Path, rest: &[String]) {
        if rest
            .iter()
            .any(|word| word.starts_with("--pathspec-from-file"))
        {
            self.unread();
        }
        let files = option_values(rest, &['F', 't'], &["--file", "--template"]);
        for file in files {
            if dir.join(&file).is_file() {
                self.reads(Some(dir), &file, false);
            }
        }
    }

    fn git_prints(&mut self, dir: &Path, rest: &[String], globs: &[bool]) {
        let root = dir
            .ancestors()
            .find(|above| above.join(".git").exists())
            .unwrap_or(dir);
        let ended = rest.iter().position(|word| word == "--");
        let mut named = false;
        for (at, word) in rest.iter().enumerate() {
            let after = ended.is_some_and(|end| at > end);
            if word == "--" || word.starts_with('-') && !after {
                continue;
            }
            if let Some((_, path)) = word.split_once(':').filter(|_| !after) {
                named = true;
                self.reads(Some(root), path, false);
                self.reads(Some(dir), path, false);
            } else if after || dir.join(word).exists() {
                named = true;
                let walked = Some(Walked::default());
                self.reads_whole(Some(dir), word, globs.get(at) == Some(&true), walked);
            }
        }
        if named {
            return;
        }
        match names_in_git(dir).filter(|_| !self.staged) {
            Some(names) => {
                let printed = names.iter().map(|name| Touch::Printed(root.join(name)));
                self.out.found.extend(printed);
            }
            None => {
                let walked = Walked::default();
                self.out
                    .found
                    .push(Touch::ReadTree(root.to_path_buf(), walked));
            }
        }
    }

    fn git_changes(&mut self, dir: &Path, sub: &str, rest: &[String], globs: &[bool]) {
        self.staged = true;
        let ended = rest.iter().position(|word| word == "--");
        let mut named = false;
        for (at, word) in rest.iter().enumerate() {
            let after = ended.is_some_and(|end| at > end);
            if word == "--" || word.starts_with('-') && !after {
                continue;
            }
            if !after && !dir.join(word).exists() {
                continue;
            }
            named = true;
            let glob = globs.get(at) == Some(&true);
            self.changes_whole(Some(dir), word, glob, true);
            if sub == "mv" {
                self.reads(Some(dir), word, glob);
            }
        }
        if !named {
            let root = dir
                .ancestors()
                .find(|above| above.join(".git").exists())
                .unwrap_or(dir);
            self.out.found.push(Touch::WriteTree(root.to_path_buf()));
        }
    }

    fn find(&mut self, dir: Option<&Path>, args: &[String], globs: &[bool]) {
        let option = |arg: &&String| {
            matches!(
                arg.as_str(),
                "-H" | "-L" | "-P" | "-E" | "-X" | "-x" | "-d" | "-s"
            )
        };
        let mut at = args.iter().take_while(option).count();
        let links = args[..at].iter().any(|arg| arg == "-L") || args.iter().any(|a| a == "-follow");
        let mut roots = Vec::new();
        while let Some(word) = args
            .get(at)
            .filter(|word| !word.starts_with(['-', '(', '!']))
        {
            roots.push((word.as_str(), globs[at]));
            at += 1;
        }
        if roots.is_empty() {
            roots.push((".", false));
        }
        let expression = args.get(at..).unwrap_or(&[]);
        let runs: Vec<String> = expression
            .windows(2)
            .filter(|pair| EACH.contains(&pair[0].as_str()))
            .map(|pair| name_of(&pair[1]))
            .collect();
        let deletes = expression.iter().any(|word| word == "-delete");
        let changes = deletes || runs.iter().any(|run| !ONLY_LOOK.contains(&run.as_str()));
        for pair in expression.windows(2) {
            if pair[0].starts_with("-fprint") || pair[0] == "-fls" {
                self.writes(dir, &pair[1], false);
            }
        }
        let walked = Some(Walked {
            shown: false,
            ignores: false,
            links,
        });
        for (root, glob) in roots {
            if !runs.is_empty() {
                self.reads_whole(dir, root, glob, walked);
            }
            if changes {
                self.changes_whole(dir, root, glob, true);
            }
        }
    }

    fn sed(&mut self, dir: Option<&Path>, args: &[String], globs: &[bool]) {
        for to in sed_writes(args) {
            self.writes(dir, &to, globbed(args, globs, &to));
        }
        let Some(files) = sed_files(args) else {
            self.unknown(dir, "sed", args, globs);
            return;
        };
        for at in files {
            self.reads(dir, &args[at], globs[at]);
        }
    }

    fn tar(&mut self, dir: Option<&Path>, args: &[String], globs: &[bool]) {
        let runs = [
            "-I",
            "-T",
            "-F",
            "--use-compress-program",
            "--to-command",
            "--checkpoint-action",
            "--files-from",
            "--info-script",
            "--new-volume-script",
            "--rmt-command",
            "--rsh-command",
        ];
        if args
            .iter()
            .any(|arg| runs.iter().any(|run| arg.starts_with(run)))
        {
            self.unread();
        }
        let bundled = args.first().filter(|arg| !arg.starts_with('-'));
        let to = option_values(args, &['C'], &["--directory"]).pop();
        let base = match &to {
            Some(to) => self.paths(dir, to, false).pop(),
            None => dir.map(Path::to_path_buf),
        };
        let walked = Some(Walked::default());
        for (at, word) in args.iter().enumerate() {
            let moves = at > 0 && matches!(args[at - 1].as_str(), "-C" | "--directory");
            if at == 0 && bundled.is_some() || word.starts_with('-') || moves {
                continue;
            }
            self.reads_whole(base.as_deref(), word, globs[at], walked);
        }
        let creates = bundled.is_some_and(|flags| flags.contains('c'))
            || args.iter().any(|arg| {
                arg == "--create"
                    || arg.starts_with('-') && !arg.starts_with("--") && arg.contains('c')
            });
        if !creates {
            return;
        }
        let mut archives = option_values(args, &['f'], &["--file"]);
        if bundled.is_some_and(|flags| flags.contains('f')) {
            archives.extend(args.get(1).cloned());
        }
        for archive in archives {
            self.writes(dir, &archive, false);
        }
    }

    fn zip(&mut self, dir: Option<&Path>, args: &[String], globs: &[bool]) {
        if args.iter().any(|arg| arg.starts_with("-T")) {
            self.unread();
        }
        let short = |letter: char| {
            args.iter()
                .any(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains(letter))
        };
        let walked = short('r').then_some(Walked {
            shown: false,
            ignores: false,
            links: true,
        });
        let mut operands = args
            .iter()
            .enumerate()
            .filter(|(_, arg)| !arg.starts_with('-'));
        if let Some((_, archive)) = operands.next() {
            self.writes(dir, archive, false);
        }
        for (at, word) in operands {
            self.reads_whole(dir, word, globs[at], walked);
            if short('m') {
                self.changes_whole(dir, word, globs[at], true);
            }
        }
    }

    fn packs(&mut self, dir: Option<&Path>, args: &[String], globs: &[bool]) {
        let keeps = args.iter().any(|arg| {
            matches!(arg.as_str(), "--stdout" | "--to-stdout" | "--keep")
                || arg.starts_with('-') && !arg.starts_with("--") && arg.contains(['c', 'k'])
        });
        let walked = Some(Walked::default());
        for (at, word) in args.iter().enumerate() {
            if word.starts_with('-') {
                continue;
            }
            self.reads_whole(dir, word, globs[at], walked);
            if !keeps {
                self.changes_whole(dir, word, globs[at], true);
            }
        }
    }
}

pub(crate) fn touched(command: &str, folder: &Path, home: Option<&Path>) -> Touched {
    let mut finder = Finder {
        home,
        staged: false,
        out: Touched::default(),
    };
    match read(command, Some(folder)) {
        Some(out) => out.steps.iter().for_each(|step| finder.step(step)),
        None => finder.unread(),
    }
    if hard(command, Some(folder)) {
        finder.unread();
    }
    finder.out
}
