use crate::auto_shell::{name_of, tells_about_itself};
use crate::shell_confined::Place;
use crate::shell_loose::{Step, READS, WRITES};
use crate::shell_paths::{git_shows_secret, secret_path};
use crate::shell_sed::sed_reads;
use crate::shell_trees::Printed;
use std::path::Path;

const TALKS: &[&str] = &[
    "echo", "printf", "true", "false", "seq", "sleep", "date", "uname", "arch", "whoami", "id",
    "sw_vers", "nproc", "tr", "basename", "dirname", "which", "type",
];
const LOOKS: &[&str] = &[
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "cut",
    "pwd",
    "test",
    "[",
    "stat",
    "du",
    "df",
    "realpath",
    "readlink",
    "diff",
    "cmp",
    "comm",
    "nl",
    "column",
    "cd",
    "md5",
    "shasum",
    "sha256sum",
    "cksum",
    "od",
    "hexdump",
    "file",
];
const SEARCHES: &[&str] = &["grep", "egrep", "fgrep", "rg", "jq"];
const GIT_LOOKS: &[&str] = &[
    "status",
    "diff",
    "log",
    "show",
    "ls-files",
    "ls-tree",
    "rev-parse",
    "rev-list",
    "merge-base",
    "grep",
    "blame",
    "describe",
    "shortlog",
];
const GIT_LISTS: &[(&str, &[&str])] = &[
    (
        "branch",
        &[
            "-a",
            "-r",
            "-v",
            "-vv",
            "--all",
            "--list",
            "--remotes",
            "--verbose",
            "--show-current",
        ],
    ),
    ("remote", &["-v", "--verbose"]),
    ("tag", &["-l", "--list"]),
    ("stash", &["list"]),
    ("worktree", &["list", "--porcelain"]),
];
const GIT_STARTS: &[&str] = &["--output", "--ext-diff", "--textconv", "-O", "--open-files"];
const FIND_ACTS: &[&str] = &[
    "-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf", "-fls",
];

fn plain_words(args: &[String]) -> impl Iterator<Item = &String> {
    args.iter().filter(|arg| !arg.starts_with('-'))
}

fn starts_a_program(name: &str, args: &[String]) -> bool {
    let has = |flags: &[&str]| {
        args.iter().any(|arg| {
            let arg = arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag);
            flags.contains(&arg)
        })
    };
    let short = |letter: char| {
        args.iter()
            .any(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains(letter))
    };
    match name {
        "rg" => has(&["--pre", "--hostname-bin"]),
        "sort" => short('o') || has(&["--output", "--compress-program"]),
        "file" => short('C') || has(&["--compile"]),
        "find" => has(FIND_ACTS),
        "uniq" => plain_words(args).count() > 1,
        _ => false,
    }
}

fn held_inside(dir: Option<&Path>, args: &[String], place: &Place, skip: usize) -> bool {
    let words = plain_words(args).skip(skip).all(|word| {
        let word = word.trim_matches(['(', ')', '!']);
        word.is_empty() || place.holds(dir, word)
    });
    words
        && args
            .iter()
            .filter(|arg| arg.starts_with('-') && arg.contains(['/', '~', '$']))
            .all(|arg| {
                arg.split_once('=')
                    .is_some_and(|(_, value)| place.holds(dir, value))
            })
}

fn search_looks(name: &str, dir: Option<&Path>, args: &[String], place: &Place) -> bool {
    let named = args.iter().any(|arg| {
        let short = arg.starts_with('-') && !arg.starts_with("--");
        short && arg.contains(['e', 'f'])
            || ["--files", "--regexp", "--file", "--from-file"]
                .iter()
                .any(|flag| arg == flag || arg.starts_with(&format!("{flag}=")))
    });
    let own = |arg: &String| {
        [
            "env",
            "ENV",
            "import",
            "include",
            "--slurpfile",
            "--rawfile",
            "-L",
        ]
        .iter()
        .any(|part| arg.contains(part))
    };
    !(name == "jq" && args.iter().any(own)) && held_inside(dir, args, place, usize::from(!named))
}

fn git_looks(dir: Option<&Path>, args: &[String], place: &Place) -> bool {
    let mut words = args.iter();
    let sub = loop {
        match words.next().map(String::as_str) {
            Some("--no-pager" | "-P") => {}
            Some("-C") if words.next().is_some_and(|to| place.holds(dir, to)) => {}
            Some(flag) if flag.starts_with('-') => return false,
            Some(sub) => break sub,
            None => return true,
        }
    };
    let rest: Vec<&String> = words.collect();
    let starts = rest
        .iter()
        .any(|arg| GIT_STARTS.iter().any(|flag| arg.starts_with(flag)));
    if starts || git_shows_secret(dir, args) {
        return false;
    }
    let listed = GIT_LISTS.iter().find(|(name, _)| *name == sub);
    if let Some((_, flags)) = listed {
        let needs_one = matches!(sub, "stash" | "worktree");
        return rest.iter().all(|arg| flags.contains(&arg.as_str()))
            && !(needs_one && rest.is_empty());
    }
    let inside = |arg: &&String| {
        let climbs = arg.contains("../") || arg.as_str() == "..";
        !climbs && (!arg.starts_with(['/', '~', '$']) || place.holds(dir, arg))
    };
    GIT_LOOKS.contains(&sub) && rest.iter().filter(|arg| !arg.starts_with('-')).all(inside)
}

fn awk_looks(dir: Option<&Path>, args: &[String], place: &Place) -> bool {
    let mut words = args.iter();
    let program = loop {
        match words.next().map(String::as_str) {
            Some("-F" | "-v") => {
                words.next();
            }
            Some(flag) if flag.starts_with("-F") => {}
            Some(flag) if flag.starts_with('-') => return false,
            Some(program) => break program,
            None => return false,
        }
    };
    let acts = ["system", "getline", "close", "ENVIRON", "@", "|", ">"];
    let files: Vec<String> = words.cloned().collect();
    !acts.iter().any(|act| program.contains(act)) && held_inside(dir, &files, place, 0)
}

fn looks(step: &Step, place: &Place) -> bool {
    let dir = step.dir.as_deref();
    let Some((head, args)) = step.cmd.words.split_first() else {
        return step.cmd.env.is_empty() && step.input.is_none();
    };
    if step.many && head != "find" || !step.cmd.env.is_empty() || !place.holds(dir, ".") {
        return false;
    }
    match head.as_str() {
        WRITES => return args.iter().all(|to| to == "/dev/null"),
        READS => return args.iter().all(|from| place.holds(dir, from)),
        _ => {}
    }
    let name = name_of(head);
    let name = name.as_str();
    if head.contains(['/', '$']) || starts_a_program(name, args) {
        return false;
    }
    if tells_about_itself(name, args) || TALKS.contains(&name) {
        return true;
    }
    let inside = if SEARCHES.contains(&name) {
        search_looks(name, dir, args, place)
    } else {
        looks_inside(name, dir, args, place)
    };
    inside && !plain_words(args).any(|word| secret_path(dir, word))
}

fn looks_inside(name: &str, dir: Option<&Path>, args: &[String], place: &Place) -> bool {
    match name {
        "git" => git_looks(dir, args, place),
        "sed" => sed_reads(args) && held_inside(dir, args, place, 1),
        "awk" => awk_looks(dir, args, place),
        "find" => {
            let roots: Vec<String> = args
                .iter()
                .take_while(|arg| !arg.starts_with(['-', '(', '!']))
                .cloned()
                .collect();
            held_inside(dir, &roots, place, 0)
        }
        "sort" | "uniq" => held_inside(dir, args, place, 0),
        _ => LOOKS.contains(&name) && held_inside(dir, args, place, 0),
    }
}

pub(crate) fn only_looks(steps: &[Step], place: &Place, printed: &Printed) -> bool {
    printed.no_secret() && !steps.is_empty() && steps.iter().all(|step| looks(step, place))
}

#[cfg(all(test, unix))]
#[path = "shell_reads_tests.rs"]
mod tests;
