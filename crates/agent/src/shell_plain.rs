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

fn blanks(mut rest: &str) -> &str {
    loop {
        rest = rest.trim_start_matches(BLANK);
        match rest.strip_prefix("\\\n") {
            Some(next) => rest = next,
            None => return rest,
        }
    }
}

fn quoted(mark: char, body: &str) -> Option<(String, &str)> {
    let mut text = String::new();
    let mut chars = body.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            _ if c == mark => return Some((text, &body[at + 1..])),
            '\n' | '\t' => {}
            _ if c.is_control() => return None,
            _ if mark == '\'' => {}
            '$' | '`' => return None,
            '\\' => match chars.peek().map(|(_, next)| *next)? {
                '\n' => return None,
                next if matches!(next, '"' | '\\' | '$' | '`') => {
                    chars.next();
                    text.push(next);
                    continue;
                }
                _ => {}
            },
            _ => {}
        }
        text.push(c);
    }
    None
}

fn word(rest: &str) -> Option<(String, &str)> {
    let first = rest.chars().next()?;
    let (text, left) = if matches!(first, '\'' | '"') {
        quoted(first, &rest[1..])?
    } else {
        let bare = |c: char| c.is_ascii_alphanumeric() || BARE.contains(c);
        let left = rest.trim_start_matches(bare);
        let text = &rest[..rest.len() - left.len()];
        if text.is_empty() || first == '#' {
            return None;
        }
        (text.to_string(), left)
    };
    (left.is_empty() || left.starts_with(ENDS)).then_some((text, left))
}

pub(crate) fn plain_steps(command: &str) -> Option<Vec<Plain>> {
    let mut steps = Vec::new();
    let mut step = Plain::default();
    let mut waits = false;
    let mut rest = blanks(command);
    while !rest.is_empty() {
        let body = rest.strip_prefix(['1', '2']).unwrap_or(rest);
        if let Some(to) = body.strip_prefix(">&") {
            rest = to.strip_prefix(['1', '2'])?;
            if !rest.is_empty() && !rest.starts_with(ENDS) {
                return None;
            }
        } else if let Some(to) = body.strip_prefix(">>").or_else(|| body.strip_prefix('>')) {
            let (to, left) = word(blanks(to))?;
            step.writes.push(to);
            rest = left;
        } else if let Some(join) = JOINS.iter().find(|join| rest.starts_with(**join)) {
            rest = &rest[join.len()..];
            let empty = step.words.is_empty();
            if empty && (*join != "\n" || !step.writes.is_empty()) {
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
            }
        } else {
            let (text, left) = word(rest)?;
            step.words.push(text);
            rest = left;
        }
        rest = blanks(rest);
    }
    if !step.words.is_empty() {
        steps.push(step);
    } else if waits || !step.writes.is_empty() {
        return None;
    }
    Some(steps)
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
