#[derive(Clone, Copy)]
struct Fence {
    mark: char,
    length: usize,
    in_quote: bool,
}

impl Fence {
    fn is_span(self) -> bool {
        self.length < 3
    }
}

enum Place {
    Outside,
    Quoted(Option<Fence>),
    Unknown,
}

#[derive(Clone, Default)]
pub(super) struct Quoting {
    fence: Option<Fence>,
    line: String,
}

impl Quoting {
    pub(super) fn read(&mut self, text: &str) {
        for part in text.split_inclusive('\n') {
            let Some(end) = part.strip_suffix('\n') else {
                self.line.push_str(part);
                continue;
            };
            self.line.push_str(end);
            self.fence = match self.place(&self.line, self.line.len(), true) {
                Place::Quoted(fence) => fence,
                Place::Outside | Place::Unknown => None,
            };
            self.line.clear();
        }
    }

    pub(super) fn mid_line(&self) -> bool {
        !self.line.trim().is_empty()
    }

    pub(super) fn quoted(&self, rest: &str, last: bool) -> Option<bool> {
        let (rest, complete) = match rest.split_once('\n') {
            Some((rest, _)) => (rest, true),
            None => (rest, last),
        };
        let line = format!("{}{rest}", self.line);
        match self.place(&line, self.line.len(), complete) {
            Place::Outside => Some(false),
            Place::Quoted(_) => Some(true),
            Place::Unknown => None,
        }
    }

    fn place(&self, line: &str, at: usize, complete: bool) -> Place {
        let mut from = 0;
        if let Some(fence) = self
            .fence
            .filter(|f| !f.is_span() || !line.trim().is_empty())
        {
            match closing(line, fence) {
                Some(end) if end <= at => from = end,
                _ => return Place::Quoted(Some(fence)),
            }
        }
        while let Some((start, mark, length)) = run(line, from) {
            if start >= at {
                break;
            }
            from = start + length;
            if mark == '~' && length < 3 {
                continue;
            }
            let fence = Fence {
                mark,
                length,
                in_quote: line[..start].contains('>'),
            };
            if mark == '~' && starts_line(&line[..start]) {
                return Place::Quoted(Some(fence));
            }
            let partner =
                partner(line, from, mark, length).filter(|end| complete || *end < line.len());
            match partner {
                Some(end) if end <= at => from = end,
                Some(_) if mark == '`' => return Place::Quoted(None),
                Some(_) => {}
                None if mark == '`' && length < 3 && names_a_tag(&line[from..]) => {
                    return Place::Quoted(Some(fence))
                }
                None if length >= 3 && at == line.len() && is_a_mention(line, start, from) => {}
                None if mark == '`' && length >= 3 => return Place::Quoted(Some(fence)),
                None if !complete => return Place::Unknown,
                None if length >= 3 => return Place::Quoted(Some(fence)),
                None => {}
            }
        }
        Place::Outside
    }
}

fn run(line: &str, from: usize) -> Option<(usize, char, usize)> {
    let start = from + line[from..].find(['`', '~'])?;
    let mark = if line[start..].starts_with('`') {
        '`'
    } else {
        '~'
    };
    let after = line[start..].trim_start_matches(mark);
    Some((start, mark, line.len() - start - after.len()))
}

fn partner(line: &str, mut from: usize, mark: char, length: usize) -> Option<usize> {
    while let Some((start, found, long)) = run(line, from) {
        from = start + long;
        if found == mark && long == length {
            return Some(from);
        }
    }
    None
}

fn names_a_tag(after: &str) -> bool {
    after
        .strip_prefix('<')
        .is_some_and(|tag| tag.starts_with(|c: char| c.is_alphabetic() || c == '｜'))
}

fn is_a_mention(line: &str, start: usize, end: usize) -> bool {
    !starts_line(&line[..start]) && line[end..].split_whitespace().nth(1).is_some()
}

fn closing(line: &str, fence: Fence) -> Option<usize> {
    if fence.is_span() {
        return partner(line, 0, fence.mark, fence.length);
    }
    let rest = line.trim_start_matches(|c: char| c.is_whitespace() || (fence.in_quote && c == '>'));
    let after = rest.trim_start_matches(fence.mark);
    let long_enough = rest.len() - after.len() >= fence.length;
    let opens_another = after.starts_with(char::is_alphanumeric) && !after.contains('<');
    (long_enough && !opens_another).then(|| line.len() - after.len())
}

fn starts_line(before: &str) -> bool {
    before.split_whitespace().all(|word| {
        let number = word.strip_suffix(['.', ')']);
        let numbered =
            number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        numbered || matches!(word, "-" | "*" | "+") || word.bytes().all(|b| b == b'>')
    })
}
