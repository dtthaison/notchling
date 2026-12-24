use crate::auto_shell::{name_of, SHELLS};
use crate::shell_paths::Walk;
use crate::shell_split::{assignment, split, Command};
use crate::shell_values::Values;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 6;
const MAX_STEPS: usize = 400;
pub(crate) const WRITES: &str = "nl-writes-to";
pub(crate) const READS: &str = "nl-reads-from";
const INPUT: &str = "nl-input-";
const PART: &str = "$nl_part";
const ALARMS: &[&str] = &["alarm shift; exec @ARGV", "alarm shift @ARGV; exec @ARGV"];
const LEADS: &[&str] = &[
    "if",
    "then",
    "elif",
    "else",
    "while",
    "until",
    "do",
    "!",
    "{",
    "}",
    "fi",
    "done",
    "esac",
    "time",
    "nohup",
    "exec",
    "builtin",
    "command",
    "nice",
    "env",
    "xargs",
    "timeout",
    "gtimeout",
    "caffeinate",
    "stdbuf",
    "noglob",
    "nocorrect",
    "repeat",
    "coproc",
    "function",
];
const HARMLESS: &[&str] = &["for", "select", "case", "in"];
const SPREADS: &[&str] = &["xargs", "find", "parallel"];

pub(crate) struct Step {
    pub cmd: Command,
    pub dir: Option<PathBuf>,
    pub input: Option<Input>,
    pub many: bool,
}

#[derive(Clone)]
pub(crate) struct Input {
    pub body: Option<String>,
    word: bool,
}

#[derive(Default)]
struct Flat {
    texts: Vec<String>,
    inputs: Vec<Input>,
}

struct Heredoc {
    end: String,
    literal: bool,
    tabs: bool,
    slot: usize,
}

fn past(c: &[char], open: usize, end: char) -> Option<usize> {
    let mut i = open + 1;
    while let Some(&ch) = c.get(i) {
        if ch == end {
            return Some(i);
        }
        let next = c.get(i + 1).copied();
        i = match ch {
            '\\' => i + 2,
            '\'' if end != '"' => (i + 1..c.len()).find(|&j| c[j] == '\'')? + 1,
            '"' | '`' => past(c, i, ch)? + 1,
            '$' if next == Some('(') => past(c, i + 1, ')')? + 1,
            '$' if next == Some('{') => past(c, i + 1, '}')? + 1,
            '(' if end == ')' => past(c, i, ')')? + 1,
            _ => i + 1,
        };
    }
    None
}

fn text_of(c: &[char]) -> String {
    c.iter().collect()
}

struct Reader<'a> {
    c: Vec<char>,
    at: usize,
    text: String,
    tail: String,
    target: Option<bool>,
    double: bool,
    fresh: bool,
    heredocs: Vec<Heredoc>,
    flat: &'a mut Flat,
    depth: usize,
}

impl Reader<'_> {
    fn next(&self) -> Option<char> {
        self.c.get(self.at + 1).copied()
    }

    fn push(&mut self, text: &str) {
        self.fresh = false;
        if self.target.is_some() {
            self.target = Some(true);
            self.tail.push_str(text);
        } else {
            self.text.push_str(text);
        }
    }

    fn close_target(&mut self) {
        if self.target.take().is_some() {
            self.tail.push(';');
        }
    }

    fn separate(&mut self, mark: &str) {
        self.close_target();
        if !self.tail.is_empty() {
            self.text.push_str(" ;");
            self.text.push_str(&std::mem::take(&mut self.tail));
        }
        self.text.push_str(mark);
        self.fresh = true;
    }

    fn part(&mut self, from: usize, to: usize) -> Option<()> {
        let body = text_of(&self.c[from..to]);
        flatten(&body, self.flat, self.depth + 1)?;
        self.push(PART);
        self.at = to + 1;
        Some(())
    }

    fn dollar(&mut self) -> Option<()> {
        match self.next() {
            Some('(') => {
                let end = past(&self.c, self.at + 1, ')')?;
                self.part(self.at + 2, end)
            }
            Some('{') => {
                let end = past(&self.c, self.at + 1, '}')?;
                let inner = text_of(&self.c[self.at + 2..end]);
                let name = !inner.is_empty()
                    && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                let joined = self
                    .c
                    .get(end + 1)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_');
                if name && !joined {
                    self.push(&format!("${inner}"));
                } else {
                    values(&inner, self.flat, self.depth + 1)?;
                    self.push(PART);
                }
                self.at = end + 1;
                Some(())
            }
            Some('\'') if !self.double => {
                let mut end = self.at + 2;
                while *self.c.get(end)? != '\'' {
                    end += if self.c[end] == '\\' { 2 } else { 1 };
                }
                self.push(PART);
                self.at = end + 1;
                Some(())
            }
            _ => {
                self.push("$");
                self.at += 1;
                Some(())
            }
        }
    }

    fn drop_number(&mut self) {
        if self.target.is_some() {
            return;
        }
        let kept = self
            .text
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .len();
        let whole = self.text[..kept]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || ";|&".contains(c));
        if whole {
            self.text.truncate(kept);
        }
    }

    fn blanks(&mut self) {
        while matches!(self.c.get(self.at), Some(' ' | '\t')) {
            self.at += 1;
        }
    }

    fn redirect(&mut self, writes: bool) -> Option<()> {
        self.drop_number();
        self.close_target();
        self.at += 1;
        match self.c.get(self.at) {
            Some('(') => {
                let end = past(&self.c, self.at, ')')?;
                return self.part(self.at + 1, end);
            }
            Some('<') if !writes => return self.input(),
            Some('>' | '|') => self.at += 1,
            Some('&') => {
                self.at += 1;
                let rest = &self.c[self.at..];
                let used = rest
                    .iter()
                    .take_while(|c| c.is_ascii_digit() || **c == '-')
                    .count();
                if used > 0 {
                    self.at += used;
                    return Some(());
                }
            }
            _ => {}
        }
        self.blanks();
        self.tail.push_str(if writes { WRITES } else { READS });
        self.tail.push(' ');
        self.target = Some(false);
        Some(())
    }

    fn input(&mut self) -> Option<()> {
        self.at += 1;
        let slot = self.flat.inputs.len();
        self.flat.inputs.push(Input {
            body: None,
            word: false,
        });
        let marker = format!(" {INPUT}{slot} ");
        if self.c.get(self.at) == Some(&'<') {
            self.at += 1;
            self.flat.inputs[slot].word = true;
            self.push(&marker);
            self.fresh = true;
            return Some(());
        }
        let tabs = self.c.get(self.at) == Some(&'-');
        self.at += usize::from(tabs);
        self.blanks();
        let (mut end, mut literal) = (String::new(), false);
        while let Some(&ch) = self.c.get(self.at) {
            match ch {
                '\'' | '"' => {
                    let close = (self.at + 1..self.c.len()).find(|&j| self.c[j] == ch)?;
                    end.push_str(&text_of(&self.c[self.at + 1..close]));
                    literal = true;
                    self.at = close + 1;
                }
                '\\' => {
                    literal = true;
                    self.at += 1;
                }
                c if c.is_whitespace() || ";|&<>()".contains(c) => break,
                c => {
                    end.push(c);
                    self.at += 1;
                }
            }
        }
        if end.is_empty() {
            return None;
        }
        self.push(&marker);
        self.fresh = true;
        self.heredocs.push(Heredoc {
            end,
            literal,
            tabs,
            slot,
        });
        Some(())
    }

    fn bodies(&mut self) -> Option<()> {
        for heredoc in std::mem::take(&mut self.heredocs) {
            let mut body = String::new();
            loop {
                if self.at >= self.c.len() {
                    return None;
                }
                let stop = (self.at..self.c.len())
                    .find(|&j| self.c[j] == '\n')
                    .unwrap_or(self.c.len());
                let line = text_of(&self.c[self.at..stop]);
                self.at = stop + 1;
                let shown = if heredoc.tabs {
                    line.trim_start_matches('\t')
                } else {
                    &line
                };
                if shown == heredoc.end {
                    break;
                }
                body.push_str(shown);
                body.push('\n');
            }
            if !heredoc.literal {
                values(&body, self.flat, self.depth + 1)?;
            }
            self.flat.inputs[heredoc.slot].body = Some(body);
        }
        self.at = self.at.min(self.c.len());
        Some(())
    }

    fn read(&mut self) -> Option<()> {
        while let Some(&ch) = self.c.get(self.at) {
            let next = self.next();
            match ch {
                '\\' => {
                    let mut pair = String::from(ch);
                    pair.extend(next);
                    self.push(&pair);
                    self.at += 2;
                }
                '\'' if !self.double => {
                    let end = (self.at + 1..self.c.len()).find(|&j| self.c[j] == '\'')?;
                    let quoted = text_of(&self.c[self.at..=end]);
                    self.push(&quoted);
                    self.at = end + 1;
                }
                '"' => {
                    self.double = !self.double;
                    self.push("\"");
                    self.at += 1;
                }
                '`' => {
                    let end = past(&self.c, self.at, '`')?;
                    self.part(self.at + 1, end)?;
                }
                '$' => self.dollar()?,
                _ if self.double => {
                    self.push(&ch.to_string());
                    self.at += 1;
                }
                '#' if self.fresh => {
                    while self.c.get(self.at).is_some_and(|c| *c != '\n') {
                        self.at += 1;
                    }
                }
                '\n' => {
                    self.separate("\n");
                    self.at += 1;
                    self.bodies()?;
                }
                '&' if next == Some('>') => {
                    self.at += 1;
                    self.redirect(true)?;
                }
                '<' | '>' => self.redirect(ch == '>')?,
                '&' | '|' if next == Some(ch) => {
                    self.separate(if ch == '&' { "&&" } else { "||" });
                    self.at += 2;
                }
                ';' | '|' | '&' | '(' | ')' => {
                    self.separate(if ch == '|' { "|" } else { ";" });
                    self.at += 1;
                }
                ' ' | '\t' | '\r' => {
                    if self.target == Some(true) {
                        self.close_target();
                    }
                    if self.target.is_none() {
                        self.text.push(' ');
                    }
                    self.fresh = true;
                    self.at += 1;
                }
                _ => {
                    self.push(&ch.to_string());
                    self.at += 1;
                }
            }
        }
        self.separate("");
        (!self.double && self.heredocs.is_empty()).then_some(())
    }
}

fn flatten(command: &str, flat: &mut Flat, depth: usize) -> Option<()> {
    if depth > MAX_DEPTH || flat.texts.len() > MAX_STEPS {
        return None;
    }
    let slot = flat.texts.len();
    flat.texts.push(String::new());
    let mut reader = Reader {
        c: command.chars().collect(),
        at: 0,
        text: String::new(),
        tail: String::new(),
        target: None,
        double: false,
        fresh: true,
        heredocs: Vec::new(),
        flat,
        depth,
    };
    reader.read()?;
    let text = std::mem::take(&mut reader.text);
    flat.texts[slot] = text;
    Some(())
}

fn values(text: &str, flat: &mut Flat, depth: usize) -> Option<()> {
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while let Some(&ch) = c.get(i) {
        let next = c.get(i + 1).copied();
        let (from, end) = match ch {
            '\\' => {
                i += 2;
                continue;
            }
            '$' if next == Some('(') => (i + 2, past(&c, i + 1, ')')?),
            '`' => (i + 1, past(&c, i, '`')?),
            _ => {
                i += 1;
                continue;
            }
        };
        flatten(&text_of(&c[from..end]), flat, depth)?;
        i = end + 1;
    }
    Some(())
}

fn without(cmd: &Command, first: usize) -> Command {
    Command {
        env: cmd.env.clone(),
        words: cmd.words.iter().skip(first).cloned().collect(),
        glob: cmd.glob.iter().skip(first).copied().collect(),
    }
}

fn options(words: &[String], valued: &[&str]) -> usize {
    let mut i = 0;
    while let Some(word) = words.get(i) {
        if !word.starts_with('-') || word == "-" {
            break;
        }
        i += if valued.contains(&word.as_str()) {
            2
        } else {
            1
        };
        if word == "--" {
            break;
        }
    }
    i.min(words.len())
}

pub(crate) fn bare(cmd: &Command) -> Command {
    let mut cmd = cmd.clone();
    while let Some((head, args)) = cmd.words.split_first() {
        let name = name_of(head);
        let skip = match name.as_str() {
            "perl"
                if args.first().is_some_and(|a| a == "-e")
                    && args.get(1).is_some_and(|a| ALARMS.contains(&a.trim())) =>
            {
                3
            }
            n if !LEADS.contains(&n) => break,
            "nice" => options(args, &["-n"]),
            "xargs" => options(
                args,
                &[
                    "-n", "-I", "-P", "-L", "-s", "-E", "-d", "-a", "-R", "-J", "-S",
                ],
            ),
            "timeout" | "gtimeout" => options(args, &["-k", "-s"]) + 1,
            "caffeinate" => options(args, &["-t", "-w"]),
            "stdbuf" => options(args, &["-i", "-o", "-e"]),
            "env" => {
                let from = options(args, &["-u", "-C", "-S"]);
                let set = args[from.min(args.len())..]
                    .iter()
                    .take_while(|a| assignment(a))
                    .count();
                let named = args[from.min(args.len())..][..set].to_vec();
                cmd.env.extend(named);
                if from + set >= args.len() {
                    break;
                }
                from + set
            }
            "command" if args.first().is_some_and(|a| a == "-v" || a == "-V") => args.len(),
            "time" | "exec" | "builtin" | "command" => options(args, &["-a"]),
            "repeat" | "function" => 1,
            "coproc" => usize::from(args.get(1).is_some_and(|word| word == "{")),
            _ => 0,
        };
        let env = std::mem::take(&mut cmd.env);
        cmd = without(&cmd, 1 + skip);
        cmd.env = env;
        let leading = cmd.words.iter().take_while(|w| assignment(w)).count();
        cmd.env.extend(cmd.words.drain(..leading));
        cmd.glob.drain(..leading.min(cmd.glob.len()));
    }
    cmd
}

fn found_commands(cmd: &Command) -> Vec<Command> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < cmd.words.len() {
        if matches!(
            cmd.words[i].as_str(),
            "-exec" | "-execdir" | "-ok" | "-okdir"
        ) {
            let end = (i + 1..cmd.words.len())
                .find(|&j| matches!(cmd.words[j].as_str(), ";" | "+"))
                .unwrap_or(cmd.words.len());
            let mut inner = without(cmd, i + 1);
            inner.words.truncate(end - i - 1);
            inner.glob.truncate(end - i - 1);
            out.push(inner);
            i = end;
        }
        i += 1;
    }
    out
}

fn shell_script(args: &[String]) -> Option<&String> {
    let flag = args
        .iter()
        .position(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains('c'))?;
    let before = args[..flag].iter().all(|arg| arg.starts_with('-'));
    args.get(flag + 1).filter(|_| before)
}

fn kept_scripts(cmd: &Command) -> Vec<&str> {
    let Some((head, args)) = cmd.words.split_first() else {
        return Vec::new();
    };
    match name_of(head).as_str() {
        "trap" => args
            .iter()
            .find(|arg| *arg != "--")
            .filter(|arg| !arg.starts_with('-'))
            .map(String::as_str)
            .into_iter()
            .collect(),
        "alias" => args
            .iter()
            .filter_map(|arg| arg.split_once('=').map(|(_, script)| script))
            .collect(),
        _ => Vec::new(),
    }
}

fn take_input(cmd: &mut Command, flat: &Flat) -> Option<Input> {
    let at = cmd.words.iter().position(|w| w.starts_with(INPUT))?;
    let slot = cmd.words[at][INPUT.len()..].parse::<usize>().ok()?;
    let drop_word = |cmd: &mut Command| {
        if at < cmd.glob.len() {
            cmd.glob.remove(at);
        }
        (at < cmd.words.len()).then(|| cmd.words.remove(at))
    };
    drop_word(cmd);
    let mut input = flat.inputs.get(slot).cloned()?;
    if input.word {
        input.body = drop_word(cmd);
    }
    Some(input)
}

struct Look<'a> {
    flat: &'a Flat,
    dir: Option<PathBuf>,
    depth: usize,
}

fn add(mut cmd: Command, look: &Look, out: &mut Vec<Step>) -> Option<()> {
    if out.len() >= MAX_STEPS {
        return None;
    }
    let input = take_input(&mut cmd, look.flat);
    let many = cmd
        .words
        .iter()
        .any(|word| SPREADS.contains(&name_of(word).as_str()));
    let cmd = bare(&cmd);
    let head = cmd.words.first().map(String::as_str).unwrap_or("");
    let (dir, depth) = (look.dir.as_deref(), look.depth + 1);
    if HARMLESS.contains(&head) {
        return Some(());
    }
    for script in kept_scripts(&cmd) {
        collect(script, dir, out, depth)?;
    }
    if SHELLS.contains(&name_of(head).as_str()) {
        let script = shell_script(cmd.words.get(1..).unwrap_or(&[]));
        if script
            .is_some_and(|script| script.starts_with('$') && !script.contains(char::is_whitespace))
        {
            return None;
        }
        let given = input.as_ref().and_then(|input| input.body.as_ref());
        if let Some(script) = script.or(given) {
            return collect(script, dir, out, depth);
        }
    }
    out.extend(found_commands(&cmd).into_iter().map(|cmd| Step {
        cmd: bare(&cmd),
        dir: look.dir.clone(),
        input: None,
        many: true,
    }));
    out.push(Step {
        cmd,
        dir: look.dir.clone(),
        input,
        many,
    });
    Some(())
}

fn collect(command: &str, folder: Option<&Path>, out: &mut Vec<Step>, depth: usize) -> Option<()> {
    let mut flat = Flat::default();
    flatten(command, &mut flat, depth)?;
    let values = Values::of(&flat.texts);
    let mut known = Walk::new(folder);
    for (i, text) in flat.texts.iter().enumerate() {
        let mut walk = known.from(folder);
        for raw in &split(text).commands {
            let look = Look {
                flat: &flat,
                dir: walk.dir(),
                depth,
            };
            for cmd in values.readings(raw, &walk) {
                add(cmd, &look, out)?;
            }
            if !walk.step(&bare(&walk.expand(raw))) {
                walk.lose();
            }
        }
        if i == 0 {
            known = walk;
        }
    }
    Some(())
}

pub(crate) fn steps(command: &str, folder: Option<&Path>) -> Option<Vec<Step>> {
    let mut out = Vec::new();
    collect(command, folder, &mut out, 0)?;
    Some(out)
}

#[cfg(all(test, unix))]
#[path = "shell_loose_tests.rs"]
mod tests;
