use crate::auto_hard_ask::{path_ask, AGENT_SETTINGS, SECRET_READ};
use crate::auto_shell::{command_ask, name_of, Check, DELETES, NOT_PLAIN, THROWS};
use crate::shell_confined::REMOVERS;
use crate::shell_loose::{read, Step};
use crate::shell_paths::secret_path;
use crate::shell_programs::PRELOAD_VARS;
use crate::shell_reads::only_prints;
use crate::shell_split::{part_of_name, Command};
use std::collections::BTreeSet;
use std::path::Path;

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
    read(command, folder).is_none_or(|(steps, odd)| odd || disguised(&steps, &bare))
}

pub(crate) fn ask(command: &str, folder: Option<&Path>) -> Option<&'static str> {
    let bare = bared(command);
    let Some((steps, odd)) = read(command, folder) else {
        return Some(NOT_PLAIN);
    };
    if !odd && !disguised(&steps, &bare) {
        return None;
    }
    removes(&bare)
        .or_else(|| throws(&bare))
        .or_else(|| guarded(&bare, folder))
}

fn disguised(steps: &[Step], bare: &str) -> bool {
    bare.split(|c| !part_of_name(c)).any(|word| word == "IFS")
        || steps.iter().any(odd_step)
        || moved_then_removed(steps, bare)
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
    REMOVERS.contains(&name_of(word).as_str()) || word == "-delete" || word.starts_with("--del")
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
    arg.split(['=', '+'])
        .next()
        .is_some_and(|name| PRELOAD_VARS.contains(&name))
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

fn moved_then_removed(steps: &[Step], bare: &str) -> bool {
    let moves = |step: &Step| {
        let head = step.cmd.words.first();
        head.is_some_and(|head| MOVERS.contains(&name_of(head).as_str()))
    };
    if !steps.iter().any(moves) || !steps.iter().any(removal) {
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
