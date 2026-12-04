use std::path::Path;

pub(crate) struct Split<'a> {
    pub parts: Vec<&'a str>,
    pub veto: Vec<String>,
    pub analysable: bool,
}

#[derive(Default)]
struct Word {
    text: String,
    dynamic: bool,
    started: bool,
}

fn finish_word(words: &mut Vec<Word>, word: &mut Word) {
    if word.started {
        words.push(std::mem::take(word));
    }
}

pub(crate) fn split(command: &str) -> Split<'_> {
    scan(command, 0)
}

fn scan(command: &str, depth: usize) -> Split<'_> {
    let mut result = Split {
        parts: Vec::new(),
        veto: Vec::new(),
        analysable: true,
    };
    let mut chars = command.char_indices().peekable();
    let (mut start, mut quote, mut pending) = (0, None, false);
    let mut words = Vec::new();
    let mut word = Word::default();
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|&(_, c)| c);
        if Some(c) == quote {
            quote = None;
        } else if quote == Some('\'') {
            word.text.push(c);
        } else if c == '\\' {
            match next {
                Some('\n') => {
                    chars.next();
                }
                Some(n) if quote.is_none() || matches!(n, '$' | '`' | '"' | '\\') => {
                    chars.next();
                    word.started = true;
                    word.text.push(n);
                }
                Some(_) => word.text.push(c),
                None => result.analysable = false,
            }
        } else if quote.is_none() && matches!(c, '\'' | '"') {
            quote = Some(c);
            word.started = true;
        } else if quote.is_none()
            && (matches!(c, ';' | '|' | '\n') || c == '&' && next == Some('&'))
        {
            finish_word(&mut words, &mut word);
            result.part(&command[start..i], &words, depth);
            if words.is_empty() && c != '\n' {
                result.analysable = false;
            }
            if c != '\n' || !words.is_empty() {
                pending = matches!(c, '|' | '&');
            }
            words.clear();
            let paired = matches!(c, '|' | '&') && next == Some(c);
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
            word.dynamic |= c == '$' || quote.is_none() && matches!(c, '*' | '?' | '[' | '{' | '~');
            word.started = true;
            word.text.push(c);
        }
    }
    finish_word(&mut words, &mut word);
    result.part(&command[start..], &words, depth);
    result.analysable &=
        quote.is_none() && !result.parts.is_empty() && (!pending || !words.is_empty());
    result
}

impl<'a> Split<'a> {
    fn part(&mut self, source: &'a str, words: &[Word], depth: usize) {
        let source = source.trim_matches([' ', '\t', '\n']);
        if source.is_empty() || words.is_empty() {
            return;
        }
        self.parts.push(source);
        let words = words
            .iter()
            .skip_while(|word| {
                word.text.split_once('=').is_some_and(|(name, _)| {
                    !name.is_empty()
                        && name.bytes().enumerate().all(|(i, c)| {
                            c.is_ascii_alphabetic() || c == b'_' || i > 0 && c.is_ascii_digit()
                        })
                })
            })
            .collect::<Vec<_>>();
        let Some((head, args)) = words.split_first() else {
            self.analysable = false;
            return;
        };
        let name = Path::new(&head.text)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&head.text);
        let suffix = args
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>();
        self.veto.push(
            words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
        if name != head.text {
            self.veto
                .push([&[name], suffix.as_slice()].concat().join(" "));
        }
        if head.dynamic
            || matches!(
                name,
                "eval"
                    | "exec"
                    | "."
                    | "source"
                    | "command"
                    | "builtin"
                    | "env"
                    | "time"
                    | "nice"
                    | "nohup"
                    | "xargs"
                    | "sudo"
                    | "!"
                    | "{"
                    | "}"
                    | "if"
                    | "then"
                    | "else"
                    | "elif"
                    | "while"
                    | "until"
                    | "for"
                    | "do"
                    | "case"
                    | "function"
            )
        {
            self.analysable = false;
        }
        if matches!(name, "sh" | "bash" | "dash" | "zsh" | "ksh") {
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
