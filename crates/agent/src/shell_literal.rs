use crate::inline_code::quiet_redirect;

fn quoted(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    let (_, mark) = chars.next()?;
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|(_, next)| *next);
        match c {
            _ if c == mark => return Some(at + 1),
            '\n' | '\t' => {}
            _ if c.is_control() => return None,
            _ if mark == '\'' => {}
            '`' => return None,
            '\\' if next.is_none_or(char::is_control) => return None,
            '\\' => {
                chars.next();
            }
            '$' if next.is_some_and(|next| !matches!(next, '"' | ' ' | '|' | ')')) => return None,
            _ => {}
        }
    }
    None
}

fn after_open(rest: &str, fresh: bool) -> Option<(usize, bool)> {
    let mut chars = rest.chars();
    let c = chars.next()?;
    let next = chars.next();
    if fresh {
        if let Some(len) = quiet_redirect(rest) {
            return Some((len, false));
        }
        match c {
            '#' => return Some((rest.find('\n').unwrap_or(rest.len()), true)),
            '<' if !matches!(next, Some('<' | '>' | '(' | '&')) => return Some((1, true)),
            '\'' | '"' | '\\' if next == Some('~') => return None,
            _ => {}
        }
    }
    let twice = next == Some(c);
    match c {
        ' ' | '\t' | '\n' => Some((1, true)),
        '\'' | '"' => Some((quoted(rest)?, false)),
        '\\' if next == Some('\n') => Some((2, fresh)),
        '\\' if next.is_some_and(|c| c == ' ' || c.is_ascii_punctuation()) => Some((2, false)),
        ';' if !twice => Some((1, true)),
        '|' if next != Some('&') => Some((1 + usize::from(twice), true)),
        '&' if twice => Some((2, true)),
        '$' if next.is_none_or(|next| matches!(next, ' ' | '\t' | '\n')) => Some((1, false)),
        '\\' | ';' | '|' | '&' | '$' | '`' | '<' | '>' | '(' | ')' | '{' | '}' => None,
        c if c.is_ascii_graphic() => Some((1, false)),
        _ => None,
    }
}

pub(crate) fn literal(command: &str) -> bool {
    let (mut at, mut fresh) = (0, true);
    while at < command.len() {
        let Some((len, next)) = after_open(&command[at..], fresh) else {
            return false;
        };
        at += len;
        fresh = next;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(commands: &[&str], is: bool) {
        for command in commands {
            assert_eq!(literal(command), is, "{command:?}");
        }
    }

    #[test]
    fn a_command_whose_every_character_has_one_meaning_is_literal() {
        all(
            &[
                "",
                "ls -la src",
                "cd src && ls; pwd | head -3 || true",
                "ls\nls # it's $(here) & there\nls",
                "grep -E '^(a|b)$' a.txt",
                "grep \"a|b$\" a.txt",
                "grep \"foo\\$x\" a.txt",
                "grep foo$ a.txt",
                "grep 'Tiếng Việt' a.txt",
                "find . \\( -name '*.rs' -o -name \"*.md\" \\)",
                "cat a\\ b.txt",
                "cat a \\\n b",
                "cat < a.txt",
                "cat a 2>/dev/null",
                "cat a > /dev/null 2>&1",
                "cat ~/x a~b *.txt [a-c]? a#b",
                "awk '{print $1}' a.txt",
                "echo \"a\tb\nc\" 'x\ny'",
                "if [ -f a ]; then cat a; fi",
            ],
            true,
        );
    }

    #[test]
    fn anything_a_shell_may_change_or_run_is_not_literal() {
        all(
            &[
                "echo $HOME",
                "echo ${HOME}",
                "echo \"$HOME\"",
                "echo $(ls)",
                "echo \"$(ls)\"",
                "echo `ls`",
                "echo \"`ls`\"",
                "echo $'a'",
                "echo $\"a\"",
                "echo $@",
                "echo \"$1\"",
                "echo \"$-\"",
                "ls &",
                "ls & ls",
                "ls |& cat",
                "ls &> a",
                "ls > a",
                "ls >a",
                "ls>/dev/null",
                "ls 2>/dev/nullx",
                "ls 2> /dev/null/../../a",
                "ls >| a",
                "cat <<EOF\na\nEOF",
                "cat <<< a",
                "cat <> a",
                "cat <(ls)",
                "cat <&3",
                "cat<a",
                "(ls)",
                "{ ls; }",
                "ls {a,b}",
                "ls a{1..3}",
                "case a in a) ls;; esac",
                "f() { ls; }",
                "ls ;; ls",
                "ls '~/x'",
                "ls \"~/x\"",
                "ls \\~/x",
                "ls 'open",
                "ls \"open",
                "ls \\",
                "ls \\n",
                "ls \"a\\\nb\"",
                "ls a\r",
                "ls 'a\u{1}b'",
                "ls a\u{0}b",
                "ls a\u{a0}b",
                "ls à",
            ],
            false,
        );
    }
}
