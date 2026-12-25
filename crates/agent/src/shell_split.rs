use crate::shell_reader::OWN;
use crate::shell_wraps::past_waits;
use std::path::Path;

pub(crate) struct Split<'a> {
    pub parts: Vec<&'a str>,
    pub veto: Vec<String>,
    pub analysable: bool,
    pub plain: bool,
    pub commands: Vec<Command>,
    pub joins: Vec<Join>,
    behind: Vec<usize>,
    opaque: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Join {
    End,
    And,
    Or,
    Pipe,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Command {
    pub env: Vec<String>,
    pub words: Vec<String>,
    pub glob: Vec<bool>,
    pub open: Vec<bool>,
    pub filled: Vec<bool>,
}

impl Command {
    pub(crate) fn all_filled(&self) -> Command {
        Command {
            filled: vec![true; self.words.len()],
            ..self.clone()
        }
    }

    pub(crate) fn size(&self) -> usize {
        self.words.iter().chain(&self.env).map(String::len).sum()
    }
}

pub(crate) const EDGE: char = '\u{2}';

pub(crate) fn part_of_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == OWN
}

pub(crate) fn ends_in_a_name(text: &str) -> bool {
    let rest = text.trim_end_matches(part_of_name);
    rest.len() < text.len() && rest.ends_with('$')
}

#[derive(Default)]
struct Word {
    text: String,
    whole: String,
    edge: bool,
    dynamic: bool,
    started: bool,
    closed: bool,
    glob: bool,
    open: bool,
    filled: bool,
}

impl Word {
    fn push(&mut self, c: char) {
        if std::mem::take(&mut self.edge) && part_of_name(c) && ends_in_a_name(&self.whole) {
            self.whole.push(EDGE);
        }
        self.text.push(c);
        self.whole.push(c);
    }
}

const RUNS_CODE: &[&str] = &["-exec", "-execdir", "-ok", "-okdir", "-delete"];
const UNANALYSED: &[&str] = &[
    "eval", "exec", ".", "source", "command", "builtin", "env", "time", "nice", "nohup", "xargs",
    "sudo", "!", "{", "}", "if", "then", "else", "elif", "while", "until", "for", "do", "case",
    "function",
];

fn is_shell(name: &str) -> bool {
    let shell = crate::auto_shell::version_base(name);
    matches!(shell, "sh" | "bash" | "dash" | "zsh" | "ksh")
}

pub(crate) fn read_by_its_head(words: &[String]) -> bool {
    let Some((head, args)) = words.split_first() else {
        return false;
    };
    let name = head.rsplit('/').next().unwrap_or(head);
    UNANALYSED.contains(&name)
        || name == "find" && args.iter().any(|arg| RUNS_CODE.contains(&arg.as_str()))
        || is_shell(name) && args.first().is_none_or(|first| first.starts_with('-'))
}

fn finish_word(words: &mut Vec<Word>, word: &mut Word) {
    if word.started {
        words.push(std::mem::take(word));
    }
}

pub(crate) fn split(command: &str) -> Split<'_> {
    scan(command, 0)
}

pub(crate) fn behind_as_lines(command: &str) -> String {
    let mut lines = command.to_string();
    for at in split(command).behind {
        lines.replace_range(at..=at, "\n");
    }
    lines
}

fn program_name(head: &Word) -> &str {
    Path::new(&head.text)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&head.text)
}

fn scan(command: &str, depth: usize) -> Split<'_> {
    let mut result = Split::empty();
    let mut chars = command.char_indices().peekable();
    let (mut start, mut quote, mut pending) = (0, None, false);
    let mut words = Vec::new();
    let mut word = Word::default();
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|&(_, c)| c);
        if Some(c) == quote {
            quote = None;
            word.closed = true;
            word.edge = true;
        } else if quote == Some('\'') {
            word.push(c);
        } else if c == '\\' {
            result.plain &= next == Some('\n');
            match next {
                Some('\n') => {
                    chars.next();
                }
                Some(n) if quote.is_none() || matches!(n, '$' | '`' | '"' | '\\') => {
                    chars.next();
                    word.started = true;
                    word.edge = true;
                    word.push(n);
                }
                Some(_) => word.push(c),
                None => result.analysable = false,
            }
        } else if quote.is_none() && matches!(c, '\'' | '"') {
            if word.started {
                result.plain = false;
            }
            quote = Some(c);
            word.started = true;
            word.edge = true;
        } else if quote.is_none()
            && (matches!(c, ';' | '|' | '\n') || c == '&' && next == Some('&'))
        {
            finish_word(&mut words, &mut word);
            result.part(&command[start..i], &words, depth);
            let paired = matches!(c, '|' | '&') && next == Some(c);
            result.join(match c {
                '&' => Join::And,
                '|' if paired => Join::Or,
                '|' => Join::Pipe,
                _ => Join::End,
            });
            if words.is_empty() && c != '\n' {
                result.analysable = false;
            }
            if c != '\n' || !words.is_empty() {
                pending = matches!(c, '|' | '&');
            }
            words.clear();
            if paired {
                chars.next();
            }
            start = i + 1 + usize::from(paired);
        } else if quote.is_none() && matches!(c, ' ' | '\t') {
            finish_word(&mut words, &mut word);
        } else if quote.is_none() && c == '#' && !word.started {
            while chars.peek().is_some_and(|&(_, c)| c != '\n') {
                chars.next();
            }
        } else {
            if c == '`'
                || c == '$' && matches!(next, Some('(' | '{' | '\\' | '\'' | '"'))
                || quote.is_none() && matches!(c, '<' | '>' | '(' | ')' | '&')
            {
                result.analysable = false;
            }
            if word.closed && quote.is_none() {
                result.plain = false;
            }
            if c == '&'
                && quote.is_none()
                && next != Some('>')
                && !command[..i].ends_with(['>', '<', '|'])
            {
                result.behind.push(i);
            }
            word.dynamic |= c == '$' || quote.is_none() && matches!(c, '*' | '?' | '[' | '{' | '~');
            word.glob |= quote.is_none() && matches!(c, '*' | '?' | '[' | '{');
            word.open |= quote.is_none() && c == '$';
            word.filled |= c == '$';
            word.started = true;
            word.push(c);
        }
    }
    finish_word(&mut words, &mut word);
    result.part(&command[start..], &words, depth);
    result.join(Join::End);
    result.analysable &=
        quote.is_none() && !result.parts.is_empty() && (!pending || !words.is_empty());
    result.plain &= result.analysable;
    result.analysable &= !result.opaque;
    result
}

pub(crate) fn assignment(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .bytes()
                .enumerate()
                .all(|(i, c)| c.is_ascii_alphabetic() || c == b'_' || i > 0 && c.is_ascii_digit())
    })
}

impl<'a> Split<'a> {
    fn empty() -> Self {
        Split {
            parts: Vec::new(),
            veto: Vec::new(),
            analysable: true,
            plain: true,
            commands: Vec::new(),
            joins: Vec::new(),
            behind: Vec::new(),
            opaque: false,
        }
    }

    fn veto_words(&mut self, words: &[&Word]) {
        let Some((head, args)) = words.split_first() else {
            return;
        };
        let args = args
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>();
        let named = |name: &str| [&[name], args.as_slice()].concat().join(" ");
        self.veto.push(named(&head.text));
        let name = program_name(head);
        if name != head.text {
            self.veto.push(named(name));
        }
    }

    fn veto_behind_waits(&mut self, words: &[&Word], depth: usize) {
        let texts = words
            .iter()
            .map(|word| word.text.clone())
            .collect::<Vec<_>>();
        let at = past_waits(&texts);
        let Some((head, args)) = words.get(at..).and_then(<[_]>::split_first) else {
            return;
        };
        if at == 0 {
            return;
        }
        self.veto_words(&words[at..]);
        if is_shell(program_name(head)) {
            let mut inner = Split::empty();
            inner.shell_script(args, depth);
            self.veto.extend(inner.veto);
        }
    }

    fn join(&mut self, join: Join) {
        if self.joins.len() < self.commands.len() {
            self.joins.push(join);
        }
    }

    fn part(&mut self, source: &'a str, words: &[Word], depth: usize) {
        let source = source.trim_matches([' ', '\t', '\n']);
        if source.is_empty() || words.is_empty() {
            return;
        }
        self.parts.push(source);
        let env = words
            .iter()
            .take_while(|word| assignment(&word.text))
            .map(|word| word.whole.clone())
            .collect::<Vec<_>>();
        let words = words
            .iter()
            .skip_while(|word| assignment(&word.text))
            .collect::<Vec<_>>();
        let Some((head, args)) = words.split_first() else {
            self.opaque = true;
            self.commands.push(Command {
                env,
                ..Command::default()
            });
            return;
        };
        self.commands.push(Command {
            env,
            words: words.iter().map(|word| word.whole.clone()).collect(),
            glob: words.iter().map(|word| word.glob).collect(),
            open: words.iter().map(|word| word.open).collect(),
            filled: words.iter().map(|word| word.filled).collect(),
        });
        let name = program_name(head);
        self.veto_words(&words);
        self.veto_behind_waits(&words, depth);
        if head.dynamic || UNANALYSED.contains(&name) {
            self.analysable = false;
        }
        if name == "find"
            && args
                .iter()
                .any(|arg| RUNS_CODE.contains(&arg.text.as_str()))
        {
            self.plain = false;
        }
        if is_shell(name) {
            self.shell_script(args, depth);
        }
    }

    fn shell_script(&mut self, args: &[&Word], depth: usize) {
        let args = args.iter();
        let flag = args
            .clone()
            .take_while(|arg| !arg.dynamic && arg.text != "--")
            .position(|arg| {
                arg.text.starts_with('-') && !arg.text.starts_with("--") && arg.text.contains('c')
            });
        let file = args
            .clone()
            .find(|arg| !arg.text.starts_with('-'))
            .filter(|arg| !arg.dynamic);
        if flag.is_none() && file.is_some() {
            self.opaque = true;
            return;
        }
        self.plain = false;
        let Some(script) = flag
            .and_then(|flag| args.as_slice().get(flag + 1))
            .filter(|s| !s.dynamic && depth < 8)
        else {
            self.analysable = false;
            return;
        };
        let nested = scan(&script.text, depth + 1);
        self.analysable &= nested.analysable;
        self.veto
            .extend(nested.parts.into_iter().map(str::to_string));
        self.veto.extend(nested.veto);
    }
}

#[cfg(test)]
#[path = "shell_split_tests.rs"]
mod tests;
