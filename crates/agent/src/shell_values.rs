use crate::auto_shell::name_of;
use crate::shell_dirs::Dirs;
use crate::shell_paths::{Walk, GLOBS};
use crate::shell_reader::Flat;
use crate::shell_split::{part_of_name, split, Command};
use crate::shell_wraps::bare;
use std::collections::BTreeMap;
use std::path::PathBuf;

const MAX_VALUES: usize = 24;
const ROUNDS: usize = 4;
const DECLARES: &[&str] = &["export", "declare", "typeset", "local", "readonly"];

#[derive(Default)]
pub(crate) struct Values(BTreeMap<String, Vec<String>>);

fn mentions(word: &str, name: &str) -> bool {
    word.match_indices('$').any(|(at, _)| {
        word[at + 1..]
            .strip_prefix(name)
            .is_some_and(|rest| !rest.starts_with(part_of_name))
    })
}

fn uses(cmd: &Command, name: &str) -> bool {
    cmd.words
        .iter()
        .chain(&cmd.env)
        .any(|word| mentions(word, name))
}

fn filled<'a>(cmd: &'a Command, head: &str) -> Vec<&'a str> {
    let args = cmd.words.iter().skip(1).map(String::as_str);
    let plain = args.clone().filter(|arg| !arg.starts_with('-'));
    match head {
        "read" | "mapfile" | "readarray" | "getopts" | "let" => plain
            .map(|arg| arg.split(|c| !part_of_name(c)).next().unwrap_or(arg))
            .filter(|name| !name.is_empty())
            .collect(),
        "printf" => args
            .skip_while(|arg| *arg != "-v")
            .skip(1)
            .take(1)
            .collect(),
        _ if head.contains("+=") => head_name(cmd).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn head_name(cmd: &Command) -> Option<&str> {
    cmd.words.first()?.split("+=").next()
}

fn as_the_shell_splits(cmd: &Command, whole: &Command) -> Option<Command> {
    let opens = |at: usize| cmd.open.get(at).copied().unwrap_or(false);
    let splits = |(at, word): (usize, &String)| {
        opens(at) && *word != cmd.words[at] && (word.is_empty() || word.contains([' ', '\t', '\n']))
    };
    if !whole.words.iter().enumerate().any(splits) {
        return None;
    }
    let mut out = Command {
        env: whole.env.clone(),
        ..Command::default()
    };
    for (at, word) in whole.words.iter().enumerate() {
        let glob = whole.glob.get(at).copied().unwrap_or(false);
        let changed = opens(at) && *word != cmd.words[at];
        let parts: Vec<&str> = if changed {
            word.split_whitespace().collect()
        } else {
            vec![word]
        };
        for part in parts {
            out.words.push(part.to_string());
            out.glob.push(glob && part.contains(GLOBS));
            out.open.push(opens(at));
        }
    }
    Some(out)
}

impl Values {
    pub fn of(flat: &Flat) -> Values {
        let mut values = Values::default();
        for cmd in flat.texts.iter().flat_map(|text| split(text).commands) {
            values.learn(&bare(&cmd));
        }
        for (name, words) in &flat.choices {
            words.iter().for_each(|word| values.put(name, word));
        }
        for _ in 0..ROUNDS {
            values.settle();
        }
        values
    }

    fn put(&mut self, name: &str, value: &str) {
        let known = self.0.entry(name.to_string()).or_default();
        if !known.iter().any(|old| old == value) {
            known.push(value.to_string());
        }
    }

    fn learn(&mut self, cmd: &Command) {
        let head = cmd.words.first().map(String::as_str).unwrap_or("");
        let name = name_of(head);
        let set = match cmd.words.get(1..) {
            None => &cmd.env[..],
            Some(args) if DECLARES.contains(&name.as_str()) => args,
            Some(_) => &[],
        };
        for (name, value) in set.iter().filter_map(|set| set.split_once('=')) {
            match name.strip_suffix('+') {
                Some(name) => self.put(name, &format!("${name}")),
                None => self.put(name, value),
            }
        }
        for name in filled(cmd, if head.contains("+=") { head } else { &name }) {
            self.put(name, &format!("${name}"));
        }
        if let ("for" | "select", Some(each)) = (name.as_str(), cmd.words.get(1)) {
            if cmd.words.get(2).is_none_or(|word| word != "in") {
                self.put(each, &format!("${each}"));
            }
            for word in cmd.words.iter().skip(3) {
                self.put(each, word);
            }
        }
    }

    fn settle(&mut self) {
        let before = self.0.clone();
        for (name, list) in &mut self.0 {
            let mut next: Vec<String> = Vec::new();
            for value in list.iter() {
                let other = before
                    .iter()
                    .find(|(other, _)| *other != name && mentions(value, other));
                let Some((other, known)) = other else {
                    next.push(value.clone());
                    continue;
                };
                let word = Command {
                    words: vec![value.clone()],
                    ..Command::default()
                };
                for value in known {
                    let given = [(other.clone(), value.clone())];
                    next.extend(Walk::new(None).expand_with(&word, &given).words);
                }
            }
            next.sort();
            next.dedup();
            if next.len() > MAX_VALUES {
                next = vec![format!("${name}")];
            }
            *list = next;
        }
    }

    pub fn readings(&self, cmd: &Command, here: &Dirs) -> Vec<Command> {
        let mut given: Vec<Vec<(String, String)>> = vec![Vec::new()];
        let asks = uses(cmd, "PWD") && !self.0.contains_key("PWD");
        let here: Option<Vec<_>> = here.each().iter().cloned().collect();
        if let Some(here) = here.filter(|here| asks && !here.is_empty()) {
            let named = |dir: &PathBuf| ("PWD".to_string(), dir.to_string_lossy().into_owned());
            given = here.iter().map(|dir| vec![named(dir)]).collect();
        }
        for (name, known) in self.0.iter().filter(|(name, _)| uses(cmd, name)) {
            given = given
                .iter()
                .flat_map(|set| {
                    known.iter().map(|value| {
                        let one = (name.clone(), value.clone());
                        set.iter().cloned().chain([one]).collect()
                    })
                })
                .collect();
            if given.len() > MAX_VALUES {
                let unknown = |(name, _): &(String, String)| (name.clone(), format!("${name}"));
                let first = given.first().into_iter().flatten().map(unknown).collect();
                given = vec![first];
            }
        }
        let walk = Walk::new(None);
        let mut out = Vec::new();
        for set in &given {
            let whole = walk.expand_with(cmd, set);
            out.extend(as_the_shell_splits(cmd, &whole));
            out.push(whole);
        }
        out
    }
}

#[cfg(all(test, unix))]
#[path = "shell_values_tests.rs"]
mod tests;
