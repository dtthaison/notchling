use crate::auto_shell::name_of;
use crate::shell_dirs::Dirs;
use crate::shell_paths::{Walk, GLOBS};
use crate::shell_reader::{Flat, PART, TEMP, VALUES_MOST};
use crate::shell_split::{part_of_name, split, Command};
use crate::shell_wraps::bare;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub(crate) const WORDS_MADE_MOST: usize = 20_000;
pub(crate) const BYTES_MADE_MOST: usize = 512 * 1024;
const ROUNDS: usize = 4;
const DECLARES: &[&str] = &["export", "declare", "typeset", "local", "readonly"];

#[derive(Default)]
pub(crate) struct Values {
    held: BTreeMap<String, Vec<String>>,
    looped: BTreeSet<String>,
    blanks: BTreeSet<char>,
    capped: Cell<bool>,
}

fn unknown(name: &str) -> String {
    match name {
        "IFS" => PART.to_string(),
        _ => format!("${name}"),
    }
}

pub(crate) fn named_in(word: &str) -> impl Iterator<Item = &str> {
    word.match_indices('$').map(|(at, _)| {
        let rest = &word[at + 1..];
        &rest[..rest.find(|c| !part_of_name(c)).unwrap_or(rest.len())]
    })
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

fn is_blank(c: char, blanks: &BTreeSet<char>) -> bool {
    matches!(c, ' ' | '\t' | '\n') || blanks.contains(&c)
}

fn pieces<'a>(word: &'a str, blanks: &'a BTreeSet<char>) -> impl Iterator<Item = &'a str> {
    let parts = word.split(|c| is_blank(c, blanks));
    parts.filter(|part| !part.is_empty())
}

fn as_the_shell_splits(cmd: &Command, whole: &Command, blanks: &BTreeSet<char>) -> Option<Command> {
    let opens = |at: usize| cmd.open.get(at).copied().unwrap_or(false);
    let splits = |(at, word): (usize, &String)| {
        opens(at)
            && *word != cmd.words[at]
            && (word.is_empty() || word.contains(|c| is_blank(c, blanks)))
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
            let most = WORDS_MADE_MOST + 1;
            pieces(word, blanks).take(most).collect()
        } else {
            vec![word]
        };
        if out.words.len() > WORDS_MADE_MOST {
            break;
        }
        for part in parts {
            out.words.push(part.to_string());
            out.glob.push(glob && part.contains(GLOBS));
            out.open.push(opens(at));
            out.filled.push(whole.filled.get(at) == Some(&true));
        }
    }
    Some(out)
}

fn settle_marks(whole: &mut Command, sure: &[bool]) {
    let hide = |word: &mut String| {
        if word.contains(TEMP) {
            *word = word.replace(TEMP, PART);
        }
    };
    whole.env.iter_mut().for_each(hide);
    for (at, word) in whole.words.iter_mut().enumerate() {
        if sure.get(at) != Some(&true) {
            hide(word);
        } else if let Some(filled) = whole.filled.get_mut(at) {
            *filled &= word.contains('$');
        }
    }
}

impl Values {
    pub fn of(flat: &Flat) -> Option<Values> {
        let mut values = Values::default();
        for cmd in flat.texts.iter().flat_map(|text| split(text).commands) {
            values.learn(&bare(&cmd));
        }
        for (name, words) in &flat.choices {
            words.iter().for_each(|word| values.put(name, word));
        }
        for _ in 0..ROUNDS {
            values.settle()?;
        }
        values.split_by_ifs()?;
        values.split_loops();
        let mut commands = flat.texts.iter().flat_map(|text| split(text).commands);
        if commands.any(|cmd| values.printf_sets_unseen(&bare(&cmd))) {
            let names: Vec<String> = values.held.keys().cloned().collect();
            names.iter().for_each(|name| values.lose(name));
        }
        Some(values)
    }

    pub fn printf_sets_unseen(&self, cmd: &Command) -> bool {
        let is_printf = |cmd: &Command| cmd.words.first().is_some_and(|w| name_of(w) == "printf");
        let unseen_head = cmd.words.first().is_some_and(|head| head.contains('$'));
        if !is_printf(cmd) && !unseen_head {
            return false;
        }
        let sets = |read: &Command| {
            let read = bare(read);
            let first = read.words.get(1);
            let odd = first.is_some_and(|word| word.starts_with(['-', '$']));
            is_printf(&read) && (odd || read.glob.get(1) == Some(&true))
        };
        let readings = self.readings(cmd, &Dirs::unknown(), &[]);
        readings.iter().any(sets)
    }

    fn split_by_ifs(&mut self) -> Option<()> {
        for value in self.held.get("IFS").into_iter().flatten() {
            if value == "$IFS" {
                continue;
            }
            if value.contains('$') {
                return None;
            }
            self.blanks.extend(value.chars());
        }
        Some(())
    }

    fn split_loops(&mut self) {
        for name in std::mem::take(&mut self.looped) {
            let known = self.held.get(&name).into_iter().flatten();
            let parts: Vec<String> = known
                .flat_map(|value| pieces(value, &self.blanks))
                .take(VALUES_MOST + 1)
                .map(str::to_string)
                .collect();
            parts.iter().for_each(|part| self.put(&name, part));
        }
    }

    pub fn capped(&self) -> bool {
        self.capped.get()
    }

    fn put(&mut self, name: &str, value: &str) {
        let known = self.held.entry(name.to_string()).or_default();
        if known.iter().any(|old| old == value) {
            return;
        }
        if known.len() <= VALUES_MOST {
            known.push(value.to_string());
        } else {
            self.capped.set(true);
        }
    }

    fn lose(&mut self, name: &str) {
        self.put(name, &unknown(name));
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
                Some(name) => self.lose(name),
                None => self.put(name, value),
            }
        }
        if !cmd.words.is_empty() && name != "read" {
            let given = cmd.env.iter().filter_map(|set| set.strip_prefix("IFS="));
            given.for_each(|value| self.put("IFS", value));
        }
        for name in filled(cmd, if head.contains("+=") { head } else { &name }) {
            self.lose(name);
        }
        if let ("for" | "select", Some(each)) = (name.as_str(), cmd.words.get(1)) {
            if cmd.words.get(2).is_none_or(|word| word != "in") {
                self.lose(each);
            }
            for (at, word) in cmd.words.iter().enumerate().skip(3) {
                self.put(each, word);
                if cmd.open.get(at) == Some(&true) {
                    self.looped.insert(each.clone());
                }
            }
        }
    }

    fn settle(&mut self) -> Option<()> {
        let before = self.held.clone();
        let mut made = 0;
        for (name, list) in &mut self.held {
            if list.len() > VALUES_MOST {
                self.capped.set(true);
                *list = vec![unknown(name)];
                continue;
            }
            let mut next: Vec<String> = Vec::new();
            for value in list.iter() {
                let others = named_in(value).filter_map(|found| before.get_key_value(found));
                let others = others.filter(|(other, _)| *other != name);
                let Some((other, known)) = others.min_by_key(|(other, _)| *other) else {
                    next.push(value.clone());
                    continue;
                };
                let word = Command {
                    words: vec![value.clone()],
                    ..Command::default()
                };
                for value in known {
                    let given = [(other.clone(), value.clone())];
                    let words = Walk::new(None).expand_with(&word, &given).words;
                    made += words.iter().map(String::len).sum::<usize>();
                    next.extend(words);
                }
                if made > BYTES_MADE_MOST {
                    return None;
                }
            }
            next.sort();
            next.dedup();
            if next.len() > VALUES_MOST {
                self.capped.set(true);
                next = vec![unknown(name)];
            }
            *list = next;
        }
        Some(())
    }

    pub fn readings(&self, cmd: &Command, here: &Dirs, sure: &[bool]) -> Vec<Command> {
        let words = cmd.words.iter().chain(&cmd.env);
        let used: BTreeSet<&str> = words.flat_map(|word| named_in(word)).collect();
        let mut given: Vec<Vec<(String, String)>> = vec![Vec::new()];
        let asks = used.contains("PWD") && !self.held.contains_key("PWD");
        let here: Option<Vec<_>> = here.each().iter().cloned().collect();
        if let Some(here) = here.filter(|here| asks && !here.is_empty()) {
            let named = |dir: &PathBuf| ("PWD".to_string(), dir.to_string_lossy().into_owned());
            given = here.iter().map(|dir| vec![named(dir)]).collect();
        }
        let known = used
            .iter()
            .filter_map(|name| self.held.get_key_value(*name));
        for (name, known) in known {
            if let [only] = &known[..] {
                for set in &mut given {
                    set.push((name.clone(), only.clone()));
                }
                continue;
            }
            if given.len() * known.len() > VALUES_MOST {
                self.capped.set(true);
                given = vec![Vec::new()];
                continue;
            }
            given = given
                .iter()
                .flat_map(|set| {
                    known.iter().map(|value| {
                        let one = (name.clone(), value.clone());
                        set.iter().cloned().chain([one]).collect()
                    })
                })
                .collect();
        }
        let walk = Walk::new(None);
        let mut out = Vec::new();
        for set in &given {
            let mut whole = walk.expand_with(cmd, set);
            settle_marks(&mut whole, sure);
            out.extend(as_the_shell_splits(cmd, &whole, &self.blanks));
            out.push(whole);
            if out.iter().map(|cmd| cmd.words.len()).sum::<usize>() > WORDS_MADE_MOST
                || out.iter().map(Command::size).sum::<usize>() > BYTES_MADE_MOST
            {
                break;
            }
        }
        out
    }
}

#[cfg(all(test, unix))]
#[path = "shell_values_tests.rs"]
mod tests;
