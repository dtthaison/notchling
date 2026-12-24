const MOST: usize = 64;
pub(crate) const MARKS_MOST: usize = 512;

pub(crate) type Marked = Vec<(char, bool)>;

fn letters(inner: &[(char, bool)]) -> Option<Vec<Marked>> {
    let [(first, _), ('.', _), ('.', _), (last, _)] = inner else {
        return None;
    };
    if !first.is_ascii_alphabetic() || !last.is_ascii_alphabetic() {
        return None;
    }
    let each = *first.min(last)..=*first.max(last);
    Some(each.map(|c| vec![(c, false)]).collect())
}

fn choices(word: &[(char, bool)], open: usize) -> Option<(Vec<Marked>, usize)> {
    let (mut depth, mut from) = (0, open + 1);
    let mut found = Vec::new();
    for (at, mark) in word.iter().enumerate().skip(open) {
        match mark {
            ('{', true) => depth += 1,
            ('}', true) => {
                depth -= 1;
                if depth == 0 {
                    found.push(word[from..at].to_vec());
                    if found.len() == 1 {
                        return letters(&word[from..at]).map(|each| (each, at));
                    }
                    return Some((found, at));
                }
            }
            (',', true) if depth == 1 => {
                found.push(word[from..at].to_vec());
                from = at + 1;
            }
            _ => {}
        }
    }
    None
}

fn spread(word: Marked, out: &mut Vec<String>, depth: usize) -> Option<()> {
    if depth > MOST {
        return None;
    }
    let braces = (0..word.len()).filter(|at| word[*at] == ('{', true));
    let found = braces
        .map(|open| (open, choices(&word, open)))
        .find_map(|(open, found)| found.map(|(list, close)| (open, list, close)));
    let Some((open, list, close)) = found else {
        out.push(word.iter().map(|(c, _)| c).collect());
        return (out.len() <= MOST).then_some(());
    };
    for choice in list {
        let whole = [&word[..open], &choice, &word[close + 1..]].concat();
        spread(whole, out, depth + 1)?;
    }
    Some(())
}

pub(crate) fn expand(word: Marked) -> Option<Vec<String>> {
    if word.iter().filter(|(_, mark)| *mark).count() > MARKS_MOST {
        return None;
    }
    let mut out = Vec::new();
    spread(word, &mut out, 0)?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(word: &str) -> Option<Vec<String>> {
        expand(word.chars().map(|c| (c, "{,}".contains(c))).collect())
    }

    #[test]
    fn braces_become_the_words_the_shell_makes_of_them() {
        for (word, made) in [
            ("a", vec!["a"]),
            ("{a,b}", vec!["a", "b"]),
            ("x{a,b}y", vec!["xay", "xby"]),
            ("{a,b}{c,d}", vec!["ac", "ad", "bc", "bd"]),
            ("{a,{b,c}d}", vec!["a", "bd", "cd"]),
            ("{-delete,}", vec!["-delete", ""]),
            ("{a{b,c}}", vec!["{ab}", "{ac}"]),
            ("{}", vec!["{}"]),
            ("{a}", vec!["{a}"]),
            ("{1..3}", vec!["{1..3}"]),
            ("{a..c}x", vec!["ax", "bx", "cx"]),
            ("{c..a}", vec!["a", "b", "c"]),
            ("{a..}", vec!["{a..}"]),
            ("{a..c,d}", vec!["a..c", "d"]),
            ("{a,b", vec!["{a,b"]),
            ("a,b}", vec!["a,b}"]),
            ("{{a,b}", vec!["{a", "{b"]),
        ] {
            assert_eq!(all(word).unwrap(), made, "{word}");
        }
        assert_eq!(all(&"{a,b}".repeat(6)).unwrap().len(), 64);
        assert!(all(&"{a,b}".repeat(7)).is_none());
        assert!(all(&"{a,b}".repeat(100)).is_none());
        assert!(all(&"{a,b}".repeat(5000)).is_none());
        assert!(all(&"{".repeat(100_000)).is_none());
    }

    #[test]
    fn quoted_braces_stay() {
        let word = [('{', false), ('a', false), (',', false), ('}', false)];
        assert_eq!(expand(word.to_vec()).unwrap(), ["{a,}"]);
    }
}
