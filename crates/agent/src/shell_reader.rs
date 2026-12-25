use crate::shell_braces;
use crate::shell_known::makes_temp;
use crate::shell_split::EDGE;

pub(crate) const MAX_DEPTH: usize = 6;
const NESTED_MOST: usize = 64;
const ARGS_MOST: usize = 64;
const CHOSEN_MOST: usize = 1024;
pub(crate) const VALUES_MOST: usize = 24;
pub(crate) const MAX_STEPS: usize = 400;
pub(crate) const OWN: char = '\u{1}';
pub(crate) const WRITES: &str = "\u{1}writes-to";
pub(crate) const READS: &str = "\u{1}reads-from";
pub(crate) const OPEN: &str = "\u{1}open";
pub(crate) const CLOSE: &str = "\u{1}close";
pub(crate) const BEHIND: &str = "\u{1}behind";
pub(crate) const DEFINES: &str = "\u{1}defines";
pub(crate) const NOTHING: &str = "\u{1}nothing";
pub(crate) const PART: &str = "$\u{1}part";
pub(crate) const TEMP: &str = "$\u{1}parttemp";
pub(crate) const INPUT: &str = "\u{1}input-";
const CHOICE: &str = "\u{1}choice";
const BLANKS: [char; 3] = [' ', '\t', '\n'];

#[derive(Clone)]
pub(crate) struct Input {
    pub body: Option<String>,
    pub word: bool,
    pub live: bool,
}

impl Input {
    pub fn hidden(&self) -> bool {
        let open = |body: &String| self.live && body.contains(['$', '`']);
        self.body.as_ref().is_none_or(open)
    }
}

#[derive(Default)]
pub(crate) struct Flat {
    pub texts: Vec<String>,
    pub inputs: Vec<Input>,
    pub choices: Vec<(String, Vec<String>)>,
    pub args: Vec<String>,
    pub odd: bool,
    pub sums: Vec<String>,
    pub temps: usize,
    made: usize,
}

impl Flat {
    pub fn with(args: &[String]) -> Flat {
        Flat {
            args: args.to_vec(),
            ..Flat::default()
        }
    }

    fn choose(&mut self, words: Vec<String>) -> Option<String> {
        self.made += words.len();
        if self.made > CHOSEN_MOST {
            return None;
        }
        let name = format!("{CHOICE}{}", self.choices.len());
        self.choices.push((name.clone(), words));
        Some(format!("${name}"))
    }

    fn mark_of(&mut self, body: &str) -> &'static str {
        let temp = makes_temp(body);
        self.temps += usize::from(temp);
        if temp {
            TEMP
        } else {
            PART
        }
    }

    fn note_braces(&mut self, inner: &str) {
        let name = inner.trim_start_matches(['!', '#']);
        let at = name.find(|c| !named(c)).unwrap_or(name.len());
        let (name, rest) = name.split_at(at);
        let counts = |rest: &str| !rest.starts_with(['-', '+', '?', '=']);
        if rest.starts_with('=') || rest.starts_with(":=") {
            self.sums.push(format!("{name}="));
        } else if rest.starts_with('[') || rest.strip_prefix(':').is_some_and(counts) {
            self.sums.push(inner.to_string());
        }
    }

    fn argument(&mut self) -> Option<String> {
        if self.args.len() > ARGS_MOST {
            return None;
        }
        let mut words: Vec<String> = Vec::new();
        let others = [String::new(), PART.to_string()];
        for word in self.args.iter().cloned().chain(others) {
            if !words.contains(&word) {
                words.push(word);
            }
        }
        if words.len() > VALUES_MOST {
            return None;
        }
        self.choose(words)
    }
}

struct Heredoc {
    end: String,
    literal: bool,
    tabs: bool,
    slot: usize,
}

fn past(c: &[char], open: usize, end: char) -> Option<usize> {
    closing(c, open, end, 0)
}

fn closing(c: &[char], open: usize, end: char, depth: usize) -> Option<usize> {
    if depth > NESTED_MOST {
        return None;
    }
    let inside = |open: usize, end: char| closing(c, open, end, depth + 1).map(|at| at + 1);
    let mut i = open + 1;
    while let Some(&ch) = c.get(i) {
        if ch == end {
            return Some(i);
        }
        let next = c.get(i + 1).copied();
        i = match ch {
            '\\' => i + 2,
            '$' if next == Some('\'') && end != '"' => dollar_quoted(c, i + 1)? + 1,
            '\'' if end != '"' => (i + 1..c.len()).find(|&j| c[j] == '\'')? + 1,
            '"' | '`' => inside(i, ch)?,
            '$' if next == Some('(') => inside(i + 1, ')')?,
            '$' if next == Some('{') => inside(i + 1, '}')?,
            '(' if end == ')' => inside(i, ')')?,
            _ => i + 1,
        };
    }
    None
}

fn dollar_quoted(c: &[char], open: usize) -> Option<usize> {
    let mut end = open + 1;
    while *c.get(end)? != '\'' {
        end += if c[end] == '\\' { 2 } else { 1 };
    }
    Some(end)
}

fn numbered(c: &[char], from: usize, most: usize, radix: u32) -> Option<(char, usize)> {
    let digits = c.get(from..)?.iter().take(most);
    let digits: String = digits.take_while(|digit| digit.is_digit(radix)).collect();
    let value = u8::from_str_radix(&digits, radix).ok()?;
    value
        .is_ascii()
        .then_some((char::from(value), from + digits.len()))
}

fn decoded(c: &[char]) -> Option<String> {
    let mut out = String::with_capacity(c.len());
    let mut i = 0;
    while let Some(&ch) = c.get(i) {
        i += 1;
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let mark = *c.get(i)?;
        i += 1;
        let made = match mark {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'a' => '\u{7}',
            'b' => '\u{8}',
            'e' => '\u{1b}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            '\\' | '\'' | '"' | '?' => mark,
            '0'..='7' => {
                let (made, next) = numbered(c, i - 1, 3, 8)?;
                i = next;
                made
            }
            'x' => {
                let (made, next) = numbered(c, i, 2, 16)?;
                i = next;
                made
            }
            'c' => {
                let letter = *c.get(i)?;
                i += 1;
                let code = u8::try_from(letter).ok().filter(u8::is_ascii_alphabetic)?;
                char::from(code & 0x1f)
            }
            _ => return None,
        };
        out.push(made);
    }
    (!out.contains(['\0', OWN, EDGE])).then_some(out)
}

fn unescaped(c: &[char], double: bool) -> String {
    let mut out = String::with_capacity(c.len());
    let mut i = 0;
    while let Some(&ch) = c.get(i) {
        i += 1;
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let next = c.get(i).copied();
        let taken =
            next.is_some_and(|next| matches!(next, '`' | '$' | '\\') || double && next == '"');
        if !taken {
            out.push(ch);
        }
        out.extend(next);
        i += 1;
    }
    out
}

fn sum(c: &[char], open: usize) -> Option<(usize, usize)> {
    if c.get(open + 1) != Some(&'(') {
        return None;
    }
    let inner = past(c, open + 1, ')')?;
    (past(c, open, ')')? == inner + 1).then_some((open + 2, inner))
}

fn quotes(c: &[char]) -> bool {
    c.iter().any(|c| matches!(c, '\'' | '"'))
}

fn text_of(c: &[char]) -> String {
    c.iter().collect()
}

fn named(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct Choice {
    name: String,
    words: Vec<String>,
    sets: bool,
}

fn choice(inner: &str) -> Option<Choice> {
    let (name, rest) = inner.split_at(inner.find(|c| !named(c))?);
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let (how, word) = rest.split_at_checked(1)?;
    let odd = |c: char| c.is_whitespace() || "$`'\"\\{}*?[".contains(c);
    let same = if name.starts_with(|c: char| c.is_ascii_digit()) {
        PART.to_string()
    } else {
        format!("${name}")
    };
    let words = match how {
        "?" if !name.is_empty() && !word.contains(['$', '`']) => vec![same],
        _ if name.is_empty() || word.contains(odd) => return None,
        "-" | "=" => vec![word.to_string(), same],
        "+" => vec![word.to_string(), String::new()],
        _ => return None,
    };
    Some(Choice {
        name: name.to_string(),
        words,
        sets: how == "=",
    })
}

fn goes_on(line: &str) -> bool {
    let kept = line.trim_end_matches('\\').len();
    (line.len() - kept) % 2 == 1
}

struct Reader<'a> {
    c: Vec<char>,
    at: usize,
    text: String,
    tail: String,
    begin: usize,
    word: usize,
    braces: Vec<usize>,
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
        if self.target.is_some() {
            self.fresh = false;
            self.target = Some(true);
            self.tail.push_str(text);
            return;
        }
        if std::mem::replace(&mut self.fresh, false) {
            self.word = self.text.len();
        }
        self.text.push_str(text);
    }

    fn close_target(&mut self) {
        if self.target.take().is_some() {
            self.tail.push(';');
        }
    }

    fn close_word(&mut self) -> Option<()> {
        let marks = std::mem::take(&mut self.braces);
        if marks.len() < 2 {
            return Some(());
        }
        if marks.len() > shell_braces::MARKS_MOST {
            return None;
        }
        let word = self.text[self.word..].char_indices();
        let word = word.map(|(at, c)| (c, marks.binary_search(&(self.word + at)).is_ok()));
        let words = shell_braces::expand(word.collect())?;
        if words.len() > 1 || words.iter().any(|word| *word != self.text[self.word..]) {
            let whole = |word: String| match word.strip_prefix('#') {
                Some(rest) => format!("\\#{rest}"),
                None => word,
            };
            let words: Vec<String> = words.into_iter().map(whole).collect();
            self.text.truncate(self.word);
            self.text.push_str(&words.join(" "));
        }
        Some(())
    }

    fn separate(&mut self, mark: &str) -> Option<()> {
        self.close_word()?;
        self.close_target();
        let tail = std::mem::take(&mut self.tail);
        if !tail.is_empty() {
            if self.text[self.begin..].trim_matches(BLANKS).is_empty() {
                self.text.push_str(NOTHING);
            }
            self.text.insert_str(self.begin, &tail);
        }
        self.text.push_str(mark);
        self.begin = self.text.len();
        self.fresh = true;
        Some(())
    }

    fn mark(&mut self, name: &str) -> Option<()> {
        self.text.push_str(name);
        self.separate(";")
    }

    fn part(&mut self, from: usize, to: usize) -> Option<()> {
        let body = text_of(&self.c[from..to]);
        flatten(&body, self.flat, self.depth + 1)?;
        let mark = self.flat.mark_of(&body);
        self.push(mark);
        self.at = to + 1;
        Some(())
    }

    fn counted(&mut self, from: usize, to: usize) -> Option<()> {
        let body = text_of(&self.c[from..to]);
        if body.contains("IFS") {
            return None;
        }
        self.at = to + 2;
        self.flat.sums.push(body.clone());
        values(&body, self.flat, self.depth + 1, self.double)
    }

    fn backticks(&mut self) -> Option<()> {
        let end = past(&self.c, self.at, '`')?;
        self.flat.odd |= quotes(&self.c[self.at + 1..end]);
        let body = unescaped(&self.c[self.at + 1..end], self.double);
        flatten(&body, self.flat, self.depth + 1)?;
        let mark = self.flat.mark_of(&body);
        self.push(mark);
        self.at = end + 1;
        Some(())
    }

    fn braced(&mut self) -> Option<()> {
        let end = past(&self.c, self.at + 1, '}')?;
        let inner = text_of(&self.c[self.at + 2..end]);
        let joined = self.c.get(end + 1).is_some_and(|c| named(*c));
        self.at = end + 1;
        let argument = matches!(inner.as_str(), "@" | "*")
            || !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit());
        let word = if argument {
            self.flat.argument()?
        } else if !inner.is_empty() && inner.chars().all(named) {
            format!("${inner}")
        } else if let Some(choice) = choice(&inner) {
            if choice.sets {
                let value = choice.words[..1].to_vec();
                self.flat.choices.push((choice.name, value));
            }
            self.flat.choose(choice.words)?
        } else {
            self.flat.note_braces(&inner);
            values(&inner, self.flat, self.depth + 1, self.double)?;
            PART.to_string()
        };
        self.push(&word);
        if joined {
            self.push(EDGE.encode_utf8(&mut [0; 4]));
        }
        Some(())
    }

    fn dollar(&mut self) -> Option<()> {
        match self.next() {
            Some('(') => {
                if let Some((from, to)) = sum(&self.c, self.at + 1) {
                    self.counted(from, to)?;
                    self.push(PART);
                    return Some(());
                }
                let end = past(&self.c, self.at + 1, ')')?;
                self.part(self.at + 2, end)
            }
            Some('{') => self.braced(),
            Some('"') if !self.double => {
                self.flat.odd = true;
                self.push("$");
                self.at += 1;
                Some(())
            }
            Some('\'') if !self.double => {
                self.flat.odd = true;
                let end = dollar_quoted(&self.c, self.at + 1)?;
                let word = match decoded(&self.c[self.at + 2..end]) {
                    Some(text) => format!("'{}'", text.replace('\'', "'\\''")),
                    None => PART.to_string(),
                };
                self.push(&word);
                self.at = end + 1;
                Some(())
            }
            Some(c @ ('0'..='9' | '@' | '*')) => {
                let joined = self.c.get(self.at + 2).is_some_and(|c| named(*c));
                let word = match c {
                    '0' => PART.to_string(),
                    _ => self.flat.argument()?,
                };
                self.push(&word);
                if joined {
                    self.push(EDGE.encode_utf8(&mut [0; 4]));
                }
                self.at += 2;
                Some(())
            }
            Some('$' | '?' | '#' | '!') => {
                self.push("0");
                self.at += 2;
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
            .is_none_or(|c| BLANKS.contains(&c) || ";|&".contains(c));
        if whole {
            self.text.truncate(kept);
        }
    }

    fn after_blanks(&self, from: usize) -> usize {
        let blank = |at: &usize| matches!(self.c.get(*at), Some(' ' | '\t'));
        from + (from..).take_while(blank).count()
    }

    fn redirect(&mut self, writes: bool) -> Option<()> {
        self.drop_number();
        if self.target.is_none() {
            self.close_word()?;
        }
        self.close_target();
        self.at += 1;
        let mut writes = writes;
        match self.c.get(self.at) {
            Some('(') => {
                let end = past(&self.c, self.at, ')')?;
                return self.part(self.at + 1, end);
            }
            Some('<') if !writes => return self.input(),
            Some('>' | '|') => {
                writes = true;
                self.at += 1;
            }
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
        self.at = self.after_blanks(self.at);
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
            live: false,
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
        self.at = self.after_blanks(self.at + usize::from(tabs));
        let (mut end, mut literal) = (String::new(), false);
        while let Some(&ch) = self.c.get(self.at) {
            match ch {
                '\'' => {
                    let close = (self.at + 1..self.c.len()).find(|&j| self.c[j] == ch)?;
                    end.push_str(&text_of(&self.c[self.at + 1..close]));
                    literal = true;
                    self.at = close + 1;
                }
                '"' => {
                    self.quoted_end(&mut end)?;
                    literal = true;
                }
                '\\' => {
                    let next = self.next();
                    self.at += 2;
                    if let Some(next) = next.filter(|next| *next != '\n') {
                        end.push(next);
                        literal = true;
                    }
                }
                c if BLANKS.contains(&c) || ";|&<>()".contains(c) => break,
                c => {
                    end.push(c);
                    self.at += 1;
                }
            }
        }
        if end.is_empty() {
            return None;
        }
        self.flat.odd |= end.contains('$');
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

    fn quoted_end(&mut self, end: &mut String) -> Option<()> {
        self.at += 1;
        loop {
            let c = *self.c.get(self.at)?;
            self.at += 1;
            match (c, self.c.get(self.at)) {
                ('"', _) => return Some(()),
                ('\\', Some(&next)) if "\"\\$`".contains(next) => {
                    end.push(next);
                    self.at += 1;
                }
                _ => end.push(c),
            }
        }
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
                let mut line = text_of(&self.c[self.at..stop]);
                self.at = stop + 1;
                while !heredoc.literal && goes_on(&line) && self.at < self.c.len() {
                    let stop = (self.at..self.c.len())
                        .find(|&j| self.c[j] == '\n')
                        .unwrap_or(self.c.len());
                    line.pop();
                    line.push_str(&text_of(&self.c[self.at..stop]));
                    self.at = stop + 1;
                }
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
                values(&body, self.flat, self.depth + 1, false)?;
            }
            self.flat.inputs[heredoc.slot].body = Some(body);
            self.flat.inputs[heredoc.slot].live = !heredoc.literal;
        }
        self.at = self.at.min(self.c.len());
        Some(())
    }

    fn open(&mut self) -> Option<()> {
        if !self.fresh && self.target.is_none() && self.text.ends_with('=') {
            let end = past(&self.c, self.at, ')')?;
            let list = text_of(&self.c[self.at + 1..end]);
            values(&list, self.flat, self.depth + 1, self.double)?;
            self.push(PART);
            self.at = end + 1;
            return Some(());
        }
        let next = self.after_blanks(self.at + 1);
        if self.c.get(next) == Some(&')') {
            self.close_word()?;
            self.at = next + 1;
            self.text.insert_str(self.begin, &format!("{DEFINES} "));
            return self.separate(";");
        }
        if let Some((from, to)) = sum(&self.c, self.at) {
            self.counted(from, to)?;
            self.push(NOTHING);
            return Some(());
        }
        if !self.text[self.begin..].trim_matches(BLANKS).is_empty() || !self.tail.is_empty() {
            self.separate(";")?;
        }
        self.at += 1;
        self.mark(OPEN)
    }

    fn close(&mut self) -> Option<()> {
        self.separate(";")?;
        self.at += 1;
        let next = self.after_blanks(self.at);
        let digits = (next..)
            .take_while(|at| self.c.get(*at).is_some_and(char::is_ascii_digit))
            .count();
        let goes_on = match self.c.get(next + digits) {
            None | Some('<' | '>') => true,
            Some(c) => digits == 0 && ";|&\n)".contains(*c),
        };
        if goes_on {
            self.text.push_str(CLOSE);
            self.text.push(' ');
            return Some(());
        }
        self.mark(CLOSE)
    }

    fn read(&mut self) -> Option<()> {
        while let Some(&ch) = self.c.get(self.at) {
            let next = self.next();
            match ch {
                '\\' if next == Some('\n') => self.at += 2,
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
                '`' => self.backticks()?,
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
                    self.separate("\n")?;
                    self.at += 1;
                    self.bodies()?;
                }
                '&' if next == Some('>') => {
                    self.at += 1;
                    self.redirect(true)?;
                }
                '<' | '>' => self.redirect(ch == '>')?,
                '&' | '|' if next == Some(ch) => {
                    self.separate(if ch == '&' { "&&" } else { "||" })?;
                    self.at += 2;
                }
                '|' => {
                    self.separate("|")?;
                    self.at += 1 + usize::from(next == Some('&'));
                }
                '&' => {
                    self.separate(";")?;
                    self.mark(BEHIND)?;
                    self.at += 1;
                }
                ';' => {
                    self.separate(";")?;
                    self.at += 1;
                }
                '(' => self.open()?,
                ')' => self.close()?,
                ' ' | '\t' => {
                    if self.target == Some(true) {
                        self.close_target();
                    }
                    if self.target.is_none() {
                        self.close_word()?;
                        self.text.push(' ');
                    }
                    self.fresh = true;
                    self.at += 1;
                }
                _ => {
                    self.push(&ch.to_string());
                    if self.target.is_none() && matches!(ch, '{' | ',' | '}') {
                        self.braces.push(self.text.len() - 1);
                    }
                    self.at += 1;
                }
            }
        }
        self.separate("")?;
        (!self.double && self.heredocs.is_empty()).then_some(())
    }
}

pub(crate) fn flatten(command: &str, flat: &mut Flat, depth: usize) -> Option<()> {
    let odd = |c: char| c.is_control() && !matches!(c, '\n' | '\t' | '\r');
    if depth > MAX_DEPTH || flat.texts.len() > MAX_STEPS || command.contains(odd) {
        return None;
    }
    let slot = flat.texts.len();
    flat.texts.push(String::new());
    let mut reader = Reader {
        c: command.chars().collect(),
        at: 0,
        text: String::new(),
        tail: String::new(),
        begin: 0,
        word: 0,
        braces: Vec::new(),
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

fn values(text: &str, flat: &mut Flat, depth: usize, double: bool) -> Option<()> {
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while let Some(&ch) = c.get(i) {
        let next = c.get(i + 1).copied();
        let (body, end) = match ch {
            '\\' => {
                i += 2;
                continue;
            }
            '$' if next == Some('{') => {
                if let Some(end) = past(&c, i + 1, '}') {
                    flat.note_braces(&text_of(&c[i + 2..end]));
                }
                i += 2;
                continue;
            }
            '$' if next == Some('(') => {
                if let Some((from, to)) = sum(&c, i + 1) {
                    flat.sums.push(text_of(&c[from..to]));
                }
                let end = past(&c, i + 1, ')')?;
                (text_of(&c[i + 2..end]), end)
            }
            '`' => {
                let end = past(&c, i, '`')?;
                flat.odd |= quotes(&c[i + 1..end]);
                (unescaped(&c[i + 1..end], double), end)
            }
            _ => {
                i += 1;
                continue;
            }
        };
        flatten(&body, flat, depth)?;
        i = end + 1;
    }
    Some(())
}
