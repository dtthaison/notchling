use crate::auto_shell::name_of;
use crate::shell_dirs::Dirs;
use crate::shell_known::{is_for, MAKES_TEMP};
use crate::shell_reader::Flat;
use crate::shell_split::{part_of_name, split, Command};
use crate::shell_values::Values;
use crate::shell_wraps::bare;
use std::collections::{BTreeMap, BTreeSet};

const RUNS_ANYTHING: &[&str] = &["eval", "source", ".", "enable"];
const KEEPS_SCRIPTS: &[&str] = &["trap", "alias"];
const FILLS: &[&str] = &[
    "coproc",
    "declare",
    "exec",
    "export",
    "getopts",
    "hash",
    "local",
    "mapfile",
    "read",
    "readarray",
    "readonly",
    "typeset",
    "unset",
    "wait",
];
const DECLARES: &[&str] = &["declare", "typeset", "local"];
const COMPARES: &[&str] = &["-eq", "-ne", "-lt", "-le", "-gt", "-ge"];

pub(crate) struct Token<'a> {
    pub name: &'a str,
    before: &'a str,
    after: &'a str,
}

impl Token<'_> {
    fn is_set(&self) -> bool {
        let to = self.after.trim_start_matches(|c| "+-*/%&|^<>:".contains(c));
        to.starts_with('=') && !to.starts_with("==") || self.after.starts_with('[')
    }

    fn is_counted(&self) -> bool {
        let steps = ["++", "--"].iter();
        self.is_set()
            || steps
                .clone()
                .any(|step| self.after.starts_with(step) || self.before.ends_with(step))
    }

    pub fn starts_a_part(&self) -> bool {
        let before = self.before.trim_end();
        let before = before.strip_suffix("/usr/bin/").unwrap_or(before);
        let before = before.trim_end();
        let opens = before.ends_with("$(") || before.ends_with('`');
        opens && !self.after.trim_start().starts_with('(')
    }

    fn is_a_word(&self) -> bool {
        let before = self.before.chars().next_back();
        before.is_none_or(|c| c.is_whitespace() || "{;(&|!'\"".contains(c))
    }
}

pub(crate) fn tokens(text: &str) -> impl Iterator<Item = Token<'_>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + text[at..].find(part_of_name)?;
        let rest = &text[start..];
        let end = start + rest.find(|c| !part_of_name(c)).unwrap_or(rest.len());
        at = end;
        Some(Token {
            name: &text[start..end],
            before: &text[..start],
            after: &text[end..],
        })
    })
}

fn sets_something(text: &str) -> bool {
    let bytes = text.as_bytes();
    let alone = |(at, _): (usize, &str)| {
        let before = at.checked_sub(1).and_then(|at| bytes.get(at));
        let compares = before.is_some_and(|c| b"=!<>".contains(c));
        !compares && bytes.get(at + 1) != Some(&b'=')
    };
    text.match_indices('=').any(alone)
        || ["++", "--", "<<=", ">>="]
            .iter()
            .any(|step| text.contains(step))
}

#[derive(Default)]
pub(crate) struct Changes {
    sets: BTreeMap<String, usize>,
    changed: BTreeSet<String>,
    anything: bool,
}

impl Changes {
    pub fn of(flat: &Flat, values: &Values) -> Changes {
        let mut found = Changes::default();
        flat.sums.iter().for_each(|sum| found.count(sum));
        for (name, _) in &flat.choices {
            found.changed.insert(name.clone());
        }
        for cmd in flat.texts.iter().flat_map(|text| split(text).commands) {
            found.learn(&cmd, values);
        }
        found
    }

    pub fn once(&self, name: &str) -> bool {
        !self.anything && self.sets.get(name) == Some(&1) && !self.changed.contains(name)
    }

    pub fn never(&self, name: &str) -> bool {
        !self.anything && !self.sets.contains_key(name) && !self.changed.contains(name)
    }

    fn change<'a>(&mut self, tokens: impl Iterator<Item = Token<'a>>) {
        self.changed
            .extend(tokens.map(|token| token.name.to_string()));
    }

    fn count(&mut self, sum: &str) {
        let kept = |c: &char| !c.is_whitespace() && !"'\"\\".contains(*c);
        let sum: String = sum.chars().filter(kept).collect();
        self.anything |= sum.contains('$') && sets_something(&sum);
        self.change(tokens(&sum).filter(Token::is_counted));
    }

    fn learn(&mut self, cmd: &Command, values: &Values) {
        let own = bare(cmd);
        self.anything |= values.printf_sets_unseen(&own);
        let names = own.env.iter().filter_map(|set| set.split_once('='));
        let each = own.words.get(1).filter(|_| is_for(&own));
        for name in names.map(|(name, _)| name).chain(each.map(String::as_str)) {
            *self.sets.entry(name.to_string()).or_default() += 1;
        }
        if own.words.first().is_some_and(|head| head.contains('$')) {
            for read in values.readings(&own, &Dirs::unknown(), &[]) {
                self.look(&bare(&read));
            }
        } else {
            self.look(&own);
        }
        if own.words != cmd.words {
            self.look(cmd);
        }
    }

    fn look(&mut self, cmd: &Command) {
        let given = cmd.env.iter().filter_map(|set| set.split_once('='));
        let words = cmd.words.iter().map(String::as_str);
        for word in words.chain(given.map(|(_, value)| value)) {
            self.anything |= word.contains("$[");
            self.change(
                tokens(word).filter(|token| token.is_set() && !token.before.ends_with('$')),
            );
        }
        let opened = |word: &String| Some(word.strip_prefix('{')?.strip_suffix('}')?.to_string());
        self.changed.extend(cmd.words.iter().filter_map(opened));
        let Some((head, args)) = cmd.words.split_first() else {
            return;
        };
        let name = name_of(head);
        let name = name.as_str();
        self.anything |= head.contains('$') || RUNS_ANYTHING.contains(&name);
        let compares = || args.iter().any(|arg| COMPARES.contains(&arg.as_str()));
        if name == "let" || name == "[[" && compares() {
            args.iter().for_each(|arg| self.count(arg));
        }
        if KEEPS_SCRIPTS.contains(&name) {
            args.iter().for_each(|arg| self.script(arg));
        }
        if FILLS.contains(&name) {
            self.fill(name, args);
        }
    }

    fn script(&mut self, script: &str) {
        let odd = |(at, _): (usize, &str)| {
            let inner = script[at + 2..].split('}').next().unwrap_or("");
            !inner.chars().all(part_of_name)
        };
        let counts = script.contains("((") || script.contains("let ");
        self.anything |= counts || script.match_indices("${").any(odd);
        let runs = |token: &Token| token.name == MAKES_TEMP && token.starts_a_part();
        self.change(tokens(script).filter(|token| token.is_a_word() && !runs(token)));
    }

    fn fill(&mut self, name: &str, args: &[String]) {
        let kept =
            |arg: &&String| matches!(name, "export" | "readonly") && !arg.contains(['-', '=', '$']);
        for arg in args.iter().filter(|arg| !kept(arg)) {
            if let Some(letters) = arg.strip_prefix('-') {
                self.anything |= DECLARES.contains(&name) && letters.contains('n');
                let ends = letters.char_indices().map(|(at, _)| &letters[at..]);
                self.changed.extend(ends.take(64).map(str::to_string));
            }
            let to = arg.split('=').next().unwrap_or("");
            self.anything |= to.contains('$') && name != "exec";
            self.change(tokens(arg).filter(Token::is_a_word));
        }
    }
}
