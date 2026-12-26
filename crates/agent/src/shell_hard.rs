use crate::auto_hard_ask::{forms, path_ask, AGENT_SETTINGS, SECRET_READ};
use crate::auto_shell::{command_ask, name_of, Check, DELETES, NOT_PLAIN, THROWS};
use crate::shell_confined::{recursive, REMOVERS};
use crate::shell_loose::{read, Step};
use crate::shell_paths::{secret_path, GLOBS};
use crate::shell_programs::{may_load, PRELOAD_VARS};
use crate::shell_reads::only_prints;
use crate::shell_split::{part_of_name, Command};
use crate::shell_trees::Wild;
use regex::Regex;
use std::collections::BTreeSet;
use std::path::{Component, Path};
use std::sync::OnceLock;

const SPECIAL: &[&str] = &[
    ":", ".", "source", "eval", "exec", "export", "readonly", "set", "shift", "times", "trap",
    "unset", "break", "continue", "return", "exit",
];
const DECLARES: &[&str] = &["export", "declare", "typeset", "readonly"];
const MOVERS: &[&str] = &["ln", "mv"];
const BETWEEN: &str = ";|&()<>`{}=,:[]";
const GIT_WORDS_MOST: usize = 64;

pub(crate) fn hard(command: &str, folder: Option<&Path>) -> bool {
    let bare = bared(command);
    read(command, folder)
        .is_none_or(|read| read.loops || read.odd || disguised(&read.steps, command, &bare))
}

pub(crate) fn names_guarded(command: &str, folder: Option<&Path>) -> bool {
    guarded(&bared(command), folder).is_some()
}

pub(crate) fn ask(command: &str, folder: Option<&Path>) -> Option<&'static str> {
    let bare = bared(command);
    let Some(read) = read(command, folder) else {
        return Some(NOT_PLAIN);
    };
    if !read.odd && !disguised(&read.steps, command, &bare) {
        return None;
    }
    removes(&bare)
        .or_else(|| throws(&bare))
        .or_else(|| guarded(&bare, folder))
}

fn disguised(steps: &[Step], command: &str, bare: &str) -> bool {
    names_ifs(command)
        || steps.iter().any(|step| sets_ifs(step) || odd_step(step))
        || moved_then_removed(steps, bare)
}

fn names_ifs(command: &str) -> bool {
    static FOR_ONE_READ: OnceLock<Option<Regex>> = OnceLock::new();
    let one_read = FOR_ONE_READ.get_or_init(|| {
        Regex::new(
            r#"(^|[\s;&|()])IFS=(?:'[^']*'|"(?:[^"\\$`]|\\.)*"|\\.|[^\s'"\\$`;&|()<>{}])*[ \t]+read([\s;&|<>]|$)"#,
        )
        .ok()
    });
    let joined = command.replace("\\\n", "");
    let rest = match one_read {
        Some(one_read) => one_read.replace_all(&joined, "${1}read${2}"),
        None => joined.as_str().into(),
    };
    bared(&rest)
        .split(|c| !part_of_name(c))
        .any(|word| word == "IFS")
}

fn sets_ifs(step: &Step) -> bool {
    let sets = |word: &String| word.starts_with("IFS=") || word.starts_with("IFS+=");
    step.cmd.words.iter().any(sets)
        || step.cmd.env.iter().any(sets) && step.cmd.words.first().is_none_or(|head| head != "read")
}

fn bared(command: &str) -> String {
    command
        .replace("\\\n", "")
        .replace(['\'', '"', '\\', '$'], "")
}

fn words(bare: &str) -> impl Iterator<Item = &str> {
    bare.split(|c: char| c.is_whitespace() || BETWEEN.contains(c))
        .filter(|word| !word.is_empty())
}

fn removing(word: &str) -> bool {
    REMOVERS.contains(&name_of(word).as_str())
        || word == "-delete"
        || word.starts_with("--del") && !word.starts_with("--deli")
}

fn removes(bare: &str) -> Option<&'static str> {
    words(bare).any(removing).then_some(DELETES)
}

fn throws(bare: &str) -> Option<&'static str> {
    let thrown = bare
        .split([';', '|', '&', '\n', '(', ')', '`'])
        .any(|part| {
            let words: Vec<String> = part.split_whitespace().map(str::to_string).collect();
            words.iter().enumerate().any(|(at, word)| {
                name_of(word) == "git" && {
                    let most = (at + GIT_WORDS_MOST).min(words.len());
                    let cmd = Command {
                        words: words[at..most].to_vec(),
                        ..Command::default()
                    };
                    command_ask(&cmd, None, None, &Check::Exact) == Some(THROWS)
                }
            })
        });
    thrown.then_some(THROWS)
}

fn guarded(bare: &str, folder: Option<&Path>) -> Option<&'static str> {
    let named: BTreeSet<&str> = words(bare).collect();
    let secret = named.iter().any(|word| secret_path(folder, word));
    if secret {
        return Some(SECRET_READ);
    }
    named
        .iter()
        .any(|word| word.contains('.') && path_ask(folder, word) == Some(AGENT_SETTINGS))
        .then_some(AGENT_SETTINGS)
}

fn element(word: &str) -> bool {
    word.split_once('=')
        .and_then(|(left, _)| left.trim_end_matches('+').strip_suffix(']'))
        .and_then(|left| left.split_once('['))
        .is_some_and(|(name, _)| !name.is_empty() && name.chars().all(part_of_name))
}

fn preloads(arg: &str) -> bool {
    let (name, value) = arg
        .split_once('=')
        .map_or((arg, None), |(name, value)| (name, Some(value)));
    let name = name.trim_end_matches('+');
    PRELOAD_VARS.contains(&name) && value.is_none_or(|value| may_load(name, value))
}

fn odd_printf(args: &[String]) -> bool {
    let format = args.iter().find(|arg| *arg != "--");
    format.is_some_and(|format| format.starts_with("-v") || !only_prints(format))
}

fn removal(step: &Step) -> bool {
    let Some((head, args)) = step.cmd.words.split_first() else {
        return false;
    };
    match name_of(head).as_str() {
        "find" => args.iter().any(|arg| arg == "-delete"),
        "git" => args.first().is_some_and(|arg| arg == "clean"),
        name => REMOVERS.contains(&name),
    }
}

fn reaches_past_a_wildcard(step: &Step) -> bool {
    let finds = step
        .cmd
        .words
        .first()
        .is_some_and(|head| name_of(head) == "find");
    step.cmd
        .words
        .iter()
        .enumerate()
        .skip(1)
        .take_while(|(_, word)| !finds || !word.starts_with(['-', '(', '!']))
        .any(|(at, word)| {
            step.cmd.glob.get(at) == Some(&true)
                && word
                    .find(['*', '?', '['])
                    .is_some_and(|wild| word[wild..].contains('/'))
        })
}

fn odd_step(step: &Step) -> bool {
    let Some((head, args)) = step.cmd.words.split_first() else {
        return false;
    };
    let name = name_of(head);
    let name = name.as_str();
    let special = |word: &str| SPECIAL.contains(&word);
    let declares = DECLARES.contains(&name);
    element(head)
        || declares && args.iter().any(|arg| element(arg) || preloads(arg))
        || !step.cmd.env.is_empty()
            && (special(name) || step.before.iter().any(|word| special(word)))
        || name == "alias" && !args.is_empty()
        || name == "printf" && odd_printf(args)
        || removal(step) && reaches_past_a_wildcard(step)
}

fn moves(step: &Step) -> bool {
    let head = step.cmd.words.first();
    head.is_some_and(|head| MOVERS.contains(&name_of(head).as_str()))
}

fn operands(step: &Step) -> Vec<(usize, &str)> {
    let end = step.cmd.words.iter().position(|word| word == "--");
    step.cmd
        .words
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(at, word)| end.is_some_and(|end| *at > end) || !word.starts_with('-'))
        .map(|(at, word)| (at, word.as_str()))
        .collect()
}

fn places(step: &Step, word: &str) -> Option<Vec<String>> {
    let unknown = word.contains('$') || word.starts_with('~');
    let rooted = step.dir.is_some() || Path::new(word).is_absolute();
    (!unknown && rooted).then(|| forms(step.dir.as_deref(), word).split_off(1))
}

pub(crate) fn names_the_folder_first(option: &str) -> bool {
    option.starts_with("--t")
        || option.starts_with('-') && !option.starts_with("--") && option.contains('t')
}

fn moved_to(step: &Step) -> Option<Vec<String>> {
    if step.many
        || step
            .cmd
            .words
            .iter()
            .any(|word| names_the_folder_first(word))
    {
        return None;
    }
    let (at, last) = match operands(step)[..] {
        [] => return None,
        [_] => (0, "."),
        [.., last] => last,
    };
    let wild = step.cmd.glob.get(at) == Some(&true) && last.contains(GLOBS);
    places(step, last).filter(|_| !wild)
}

fn lies_below(target: &str, glob: bool, place: &str) -> bool {
    let named = |part: Component| part.as_os_str().to_string_lossy().into_owned();
    let mut parts = Path::new(target).components().map(named);
    for into in Path::new(place).components().map(named) {
        let Some(part) = parts.next() else {
            return false;
        };
        if glob && part == "**" {
            return true;
        }
        let matches = glob && part.contains(GLOBS) && Wild::of(&part).may_name(&into);
        if part != into && !matches {
            return false;
        }
    }
    true
}

fn reaches_moved(removed: &Step, movers: &[&Step]) -> bool {
    let moved: Vec<Option<Vec<String>>> = movers.iter().map(|step| moved_to(step)).collect();
    operands(removed).into_iter().any(|(at, word)| {
        let glob = removed.cmd.glob.get(at) == Some(&true);
        let dotted = Path::new(word)
            .components()
            .any(|part| part == Component::ParentDir);
        let Some(targets) = places(removed, word).filter(|_| !dotted) else {
            return true;
        };
        moved.iter().any(|into| {
            into.as_ref().is_none_or(|into| {
                into.iter()
                    .any(|place| targets.iter().any(|target| lies_below(target, glob, place)))
            })
        })
    })
}

pub(crate) fn takes_whole_folders(words: &[String]) -> bool {
    words
        .split_first()
        .is_some_and(|(head, args)| !REMOVERS.contains(&name_of(head).as_str()) || recursive(args))
}

fn moved_then_removed(steps: &[Step], bare: &str) -> bool {
    let movers: Vec<&Step> = steps.iter().filter(|step| moves(step)).collect();
    let loses = |removed: &Step| {
        removed.many || takes_whole_folders(&removed.cmd.words) || reaches_moved(removed, &movers)
    };
    if movers.is_empty() || !steps.iter().filter(|step| removal(step)).any(loses) {
        return false;
    }
    let named: Vec<&str> = words(bare).collect();
    let moved = named
        .iter()
        .position(|word| MOVERS.contains(&name_of(word).as_str()));
    let removed = named
        .iter()
        .rposition(|word| removing(word) || *word == "clean");
    moved
        .zip(removed)
        .is_some_and(|(moved, removed)| moved < removed)
}
