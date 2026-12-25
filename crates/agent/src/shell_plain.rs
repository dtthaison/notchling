#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Plain {
    pub words: Vec<String>,
    pub writes: Vec<String>,
    pub piped: bool,
}

const BLANK: [char; 2] = [' ', '\t'];
const ENDS: [char; 6] = [' ', '\t', '\n', ';', '|', '&'];
const JOINS: [&str; 5] = ["&&", "||", "|", ";", "\n"];
const BARE: &str = "-_./:=,+@%^#";
const WORDS_MOST: usize = 20;

type Var<'v> = Option<(&'v str, &'v str)>;

fn bare(c: char) -> bool {
    c.is_ascii_alphanumeric() || BARE.contains(c)
}

fn blanks(mut rest: &str) -> &str {
    loop {
        rest = rest.trim_start_matches(BLANK);
        match rest.strip_prefix("\\\n") {
            Some(next) => rest = next,
            None => return rest,
        }
    }
}

fn value<'a, 'v>(rest: &'a str, var: Var<'v>) -> Option<(&'v str, &'a str)> {
    let (name, value) = var?;
    let goes_on = |c: char| !c.is_ascii() || c.is_ascii_alphanumeric() || c == '_';
    let left = match rest.strip_prefix('{') {
        Some(inner) => inner.strip_prefix(name)?.strip_prefix('}')?,
        None => rest
            .strip_prefix(name)
            .filter(|left| !left.starts_with(goes_on))?,
    };
    Some((value, left))
}

fn quoted<'a>(mark: char, mut rest: &'a str, var: Var) -> Option<(String, &'a str)> {
    let mut text = String::new();
    loop {
        let c = rest.chars().next()?;
        rest = &rest[c.len_utf8()..];
        match c {
            _ if c == mark => return Some((text, rest)),
            '\n' | '\t' => {}
            _ if c.is_control() => return None,
            _ if mark == '\'' => {}
            '`' => return None,
            '$' => {
                let (value, left) = value(rest, var)?;
                text.push_str(value);
                rest = left;
                continue;
            }
            '\\' => match rest.chars().next()? {
                '\n' => return None,
                next if matches!(next, '"' | '\\' | '$' | '`') => {
                    text.push(next);
                    rest = &rest[1..];
                    continue;
                }
                _ => {}
            },
            _ => {}
        }
        text.push(c);
    }
}

fn joined<'a>(mut rest: &'a str, var: Var) -> Option<(String, &'a str)> {
    let mut text = String::new();
    loop {
        let left = rest.trim_start_matches(bare);
        text.push_str(&rest[..rest.len() - left.len()]);
        let Some(named) = left.strip_prefix('$') else {
            return (!text.is_empty()).then_some((text, left));
        };
        let (value, left) = value(named, var)?;
        text.push_str(value);
        rest = left;
    }
}

fn word<'a>(rest: &'a str, var: Var) -> Option<(String, &'a str)> {
    let (text, left) = match rest.chars().next()? {
        '#' => return None,
        mark @ ('\'' | '"') => quoted(mark, &rest[1..], var)?,
        _ => joined(rest, var)?,
    };
    (left.is_empty() || left.starts_with(ENDS)).then_some((text, left))
}

fn keyword<'a>(rest: &'a str, word: &str) -> Option<&'a str> {
    rest.strip_prefix(word)
        .filter(|left| left.is_empty() || left.starts_with(ENDS))
}

fn each(rest: &str) -> Option<(Vec<Plain>, &str)> {
    let rest = blanks(rest);
    let end = rest.find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))?;
    let (name, rest) = rest.split_at(end);
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        return None;
    }
    let mut rest = blanks(keyword(blanks(rest), "in")?);
    let mut words = Vec::new();
    while !rest.starts_with([';', '\n']) {
        let (text, left) = word(rest, None)?;
        if text.is_empty() || !text.chars().all(bare) || words.len() == WORDS_MOST {
            return None;
        }
        words.push(text);
        rest = blanks(left);
    }
    let mut start = blanks(&rest[1..]);
    while let Some(next) = start.strip_prefix('\n') {
        start = blanks(next);
    }
    let body = keyword(start, "do")?;
    let mut steps = Vec::new();
    let mut after = None;
    for word in &words {
        let (mut found, left) = steps_of(body, Some((name, word)))?;
        steps.append(&mut found);
        after = Some(left);
    }
    Some((steps, after?))
}

fn steps_of<'a>(text: &'a str, var: Var) -> Option<(Vec<Plain>, &'a str)> {
    let mut steps = Vec::new();
    let mut step = Plain::default();
    let (mut waits, mut closed) = (false, false);
    let mut rest = blanks(text);
    while !rest.is_empty() {
        let empty = step.words.is_empty();
        let starts = empty && step.writes.is_empty();
        let body = rest.strip_prefix(['1', '2']).unwrap_or(rest);
        if starts && rest.starts_with('#') {
            rest = rest.find('\n').map_or("", |at| &rest[at..]);
        } else if let Some(after) = keyword(rest, "done").filter(|_| starts && var.is_some()) {
            return (!waits && !steps.is_empty()).then_some((steps, after));
        } else if let Some(after) = keyword(rest, "for").filter(|_| starts) {
            if var.is_some() || step.piped {
                return None;
            }
            let (found, left) = each(after)?;
            steps.extend(found);
            step = steps.pop()?;
            closed = true;
            rest = left;
        } else if let Some(to) = body.strip_prefix(">&") {
            rest = to.strip_prefix(['1', '2'])?;
            if !rest.is_empty() && !rest.starts_with(ENDS) {
                return None;
            }
        } else if let Some(to) = body.strip_prefix(">>").or_else(|| body.strip_prefix('>')) {
            let (to, left) = word(blanks(to), var)?;
            step.writes.push(to);
            rest = left;
        } else if let Some(join) = JOINS.iter().find(|join| rest.starts_with(**join)) {
            rest = &rest[join.len()..];
            if empty && (*join != "\n" || !starts) {
                return None;
            }
            if !empty {
                let piped = *join == "|";
                let next = Plain {
                    piped,
                    ..Plain::default()
                };
                steps.push(std::mem::replace(&mut step, next));
                waits = !matches!(*join, ";" | "\n");
                closed = false;
            }
        } else {
            let (text, left) = word(rest, var).filter(|_| !closed)?;
            step.words.push(text);
            rest = left;
        }
        rest = blanks(rest);
    }
    if var.is_some() {
        return None;
    }
    if !step.words.is_empty() {
        steps.push(step);
    } else if waits || !step.writes.is_empty() {
        return None;
    }
    Some((steps, rest))
}

pub(crate) fn plain_steps(command: &str) -> Option<Vec<Plain>> {
    steps_of(command, None).map(|(steps, _)| steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(command: &str) -> Option<String> {
        let shown = |step: &Plain| {
            let mark = if step.piped { "<" } else { "" };
            let writes: String = step.writes.iter().map(|to| format!(" >{to}")).collect();
            format!("{mark}{}{writes}", step.words.join("_"))
        };
        let steps = plain_steps(command)?;
        Some(steps.iter().map(shown).collect::<Vec<_>>().join(" ; "))
    }

    #[test]
    fn plain_words_quotes_pipes_and_plain_redirects_are_read() {
        for (command, found) in [
            ("a b-c 'd e' \"f g\"", "a_b-c_d e_f g"),
            ("a | b && c; d || e\nf", "a ; <b ; c ; d ; e ; f"),
            ("a |\n b\n\n c;", "a ; <b ; c"),
            ("a \\\n  -b c", "a_-b_c"),
            ("a 2>/dev/null | b", "a >/dev/null ; <b"),
            ("a > 'x y' 2>&1 >> z 1>w >&2", "a >x y >z >w"),
            ("a '$x `y` \\d'", "a_$x `y` \\d"),
            ("a \"v\\.\\\"\\\\ \\$x\"", "a_v\\.\"\\ $x"),
            ("a x#y 21", "a_x#y_21"),
            ("a 'x\ny'", "a_x\ny"),
            ("", ""),
        ] {
            assert_eq!(read(command).as_deref(), Some(found), "{command:?}");
        }
    }

    #[test]
    fn a_line_that_is_a_comment_is_left_out() {
        for (command, found) in [
            ("# it's `x` $y\na", "a"),
            ("a\n  # b \\\nc", "a ; c"),
            ("a |\n# b\nc", "a ; <c"),
            ("a; # b", "a"),
            ("#", ""),
        ] {
            assert_eq!(read(command).as_deref(), Some(found), "{command:?}");
        }
        assert_eq!(read("a && # b"), None);
    }

    #[test]
    fn a_loop_over_plain_words_is_read_once_for_each_word() {
        for (command, found) in [
            ("for x in b c; do a $x; done", "a_b ; a_c"),
            (
                "for x in b c\ndo\n a \"-$x-\"\ndone\nd",
                "a_-b- ; a_-c- ; d",
            ),
            (
                "for x in b 'c'; do # e\n a ${x}y$x.z | d; done",
                "a_byb.z ; <d ; a_cyc.z ; <d",
            ),
            ("for x in b; do a '$x' \"\\$x\"; done", "a_$x_$x"),
            (
                "for x in b; do a > $x.t; done 2>/dev/null",
                "a >b.t >/dev/null",
            ),
            ("a; for x in b c; do a; done | d && e", "a ; a ; a ; <d ; e"),
            ("for x in '#b'; do $x a; done", "#b_a"),
        ] {
            assert_eq!(read(command).as_deref(), Some(found), "{command:?}");
        }
        let words = |most: usize| format!("for x in{}; do a; done", " b".repeat(most));
        assert!(read(&words(20)).is_some());
        assert_eq!(read(&words(21)), None);
    }

    #[test]
    fn any_other_loop_is_not_read() {
        for command in [
            "for x in *; do a $x; done",
            "for x in $y; do a $x; done",
            "for x in $(b); do a $x; done",
            "for x in {1..3}; do a $x; done",
            "for x in 'b c'; do a $x; done",
            "for x in ''; do a $x; done",
            "for x in; do a; done",
            "for x; do a; done",
            "for x in b; do a $y; done",
            "for x in b; do a $xy; done",
            "for x in b; do a ${x%c}; done",
            "for x in b; do a \"$x\u{e9}\"; done",
            "for x in b; do a; done; a $x",
            "for x in b; do for y in c; do a; done; done",
            "for PATH in b; do a; done",
            "for http_proxy in b; do a; done",
            "for x in b; do a; done c",
            "for x in b; do a",
            "for x in b; do a && done",
            "for x in b; do done",
            "for x in b; do; a; done",
            "for x in b; a; done",
            "for x in b & do a; done",
            "for ((x=1;x<3;x++)); do a; done",
            "a | for x in b; do a; done",
        ] {
            assert_eq!(read(command), None, "{command:?}");
        }
    }

    #[test]
    fn whatever_a_shell_changes_or_starts_is_not_read() {
        for command in [
            "a $x",
            "a \"$x\"",
            "a $(b)",
            "a \"$(b)\"",
            "a `b`",
            "a \"`b`\"",
            "a *",
            "a x?",
            "a [b]",
            "a {b,c}",
            "a ~/b",
            "a !b",
            "a \\b",
            "a b\\\nc",
            "a \"b\\\nc\"",
            "a 'b'c",
            "a b'c'",
            "a 'b'\"c\"",
            "a < b",
            "a <<< b",
            "a <<E\nb\nE",
            "a <(b)",
            "a >(b)",
            "a >| b",
            "a &> b",
            "a >& b",
            "a>b",
            "a 3> b",
            "a 21>b",
            "a 2>&1x",
            "a > $x",
            "a >",
            "> a",
            "a & b",
            "a &",
            "a |& b",
            "a ;; b",
            "a | | b",
            "a |",
            "a &&",
            "; a",
            "(a)",
            "{ a; }",
            "a() { b; }",
            "a # b",
            "a 'b",
            "a \"b",
            "a \\",
            "a 'b\r'",
            "a \u{a0}b",
        ] {
            assert_eq!(read(command), None, "{command:?}");
        }
    }
}
