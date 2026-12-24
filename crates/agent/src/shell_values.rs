use crate::auto_shell::name_of;
use crate::shell_loose::bare;
use crate::shell_paths::Walk;
use crate::shell_split::{split, Command};
use std::collections::BTreeMap;

const MAX_VALUES: usize = 24;
const ROUNDS: usize = 4;
const DECLARES: &[&str] = &["export", "declare", "typeset", "local", "readonly"];

#[derive(Default)]
pub(crate) struct Values(BTreeMap<String, Vec<String>>);

fn part_of_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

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

impl Values {
    pub fn of(texts: &[String]) -> Values {
        let mut values = Values::default();
        for cmd in texts.iter().flat_map(|text| split(text).commands) {
            values.learn(&bare(&cmd));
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
                    env: Vec::new(),
                    words: vec![value.clone()],
                    glob: vec![false],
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

    pub fn readings(&self, cmd: &Command, walk: &Walk) -> Vec<Command> {
        let mut given: Vec<Vec<(String, String)>> = vec![Vec::new()];
        let here = walk.dir().filter(|_| uses(cmd, "PWD"));
        if let Some(here) = here {
            given[0].push(("PWD".to_string(), here.to_string_lossy().into_owned()));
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
        given.iter().map(|set| walk.expand_with(cmd, set)).collect()
    }
}

#[cfg(all(test, unix))]
#[path = "shell_values_tests.rs"]
mod tests;
