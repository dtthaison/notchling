use super::read::numbered;
use std::collections::HashSet;

#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Replaced {
        text: String,
        count: usize,
        tier: &'static str,
    },
    Many(usize),
    Miss,
}

type Tier = fn(&str, &str, &str, bool) -> Option<Found>;

pub fn apply(view: &str, old: &str, new: &str, all: bool) -> Found {
    let tiers: [(&'static str, Tier); 4] = [
        ("exact", exact),
        ("normalized quotes and dashes", unicode),
        ("whitespace-normalized lines", whitespace_lines),
        ("indentation-flexible lines", indented_lines),
    ];
    for (name, tier) in tiers {
        if let Some(found) = tier(view, old, new, all) {
            return match found {
                Found::Replaced { text, count, .. } => Found::Replaced {
                    text,
                    count,
                    tier: name,
                },
                other => other,
            };
        }
    }
    Found::Miss
}

fn done(text: String, count: usize) -> Option<Found> {
    Some(Found::Replaced {
        text,
        count,
        tier: "",
    })
}

fn exact(view: &str, old: &str, new: &str, all: bool) -> Option<Found> {
    let count = view.matches(old).count();
    match count {
        0 => None,
        1 => done(view.replacen(old, new, 1), 1),
        n if all => done(view.replace(old, new), n),
        n => Some(Found::Many(n)),
    }
}

fn fold(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{00A0}' | '\u{2002}'..='\u{200A}' | '\u{202F}' | '\u{3000}' => ' ',
        other => other,
    }
}

fn folded(text: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len() + 1);
    for (i, c) in text.char_indices() {
        let f = fold(c);
        out.push(f);
        for _ in 0..f.len_utf8() {
            map.push(i);
        }
    }
    map.push(text.len());
    (out, map)
}

fn fold_str(text: &str) -> String {
    text.chars().map(fold).collect()
}

fn unicode(view: &str, old: &str, new: &str, all: bool) -> Option<Found> {
    let (fv, map) = folded(view);
    let fo = fold_str(old);
    let hits: Vec<usize> = fv.match_indices(&fo).map(|(i, _)| i).collect();
    match hits.len() {
        0 => None,
        n if n > 1 && !all => Some(Found::Many(n)),
        n => {
            let mut text = view.to_string();
            for start in hits.iter().rev() {
                text.replace_range(map[*start]..map[start + fo.len()], new);
            }
            done(text, n)
        }
    }
}

fn squash(line: &str, keep_indent: bool) -> String {
    let folded = fold_str(line);
    let body = folded.trim_start();
    let indent = &folded[..folded.len() - body.len()];
    let words: Vec<&str> = body.split_whitespace().collect();
    let joined = words.join(" ");
    if keep_indent {
        format!("{indent}{joined}")
    } else {
        joined
    }
}

fn whitespace_lines(view: &str, old: &str, new: &str, all: bool) -> Option<Found> {
    by_lines(view, old, new, all, |l| squash(l, true), false)
}

fn indented_lines(view: &str, old: &str, new: &str, all: bool) -> Option<Found> {
    by_lines(view, old, new, all, |l| squash(l, false), true)
}

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

fn by_lines(
    view: &str,
    old: &str,
    new: &str,
    all: bool,
    key: fn(&str) -> String,
    reindent: bool,
) -> Option<Found> {
    let lines: Vec<&str> = view.split('\n').collect();
    let whole = old.ends_with('\n');
    let old_lines: Vec<&str> = old.trim_end_matches('\n').split('\n').collect();
    let n = old_lines.len();
    if n > lines.len() {
        return None;
    }
    let wanted: Vec<String> = old_lines.iter().map(|l| key(l)).collect();
    let mut starts = Vec::new();
    let mut i = 0;
    while i + n <= lines.len() {
        if (0..n).all(|j| key(lines[i + j]) == wanted[j]) {
            starts.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    match starts.len() {
        0 => return None,
        c if c > 1 && !all => return Some(Found::Many(c)),
        _ => {}
    }
    let old_indent = old_lines
        .iter()
        .find(|l| !l.trim().is_empty())
        .map(|l| indent_of(l))
        .unwrap_or("");
    let replacement = if new.is_empty() && whole {
        Vec::new()
    } else {
        new.strip_suffix('\n')
            .unwrap_or(new)
            .split('\n')
            .collect::<Vec<_>>()
    };
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    for start in &starts {
        out.extend(lines[at..*start].iter().map(|l| l.to_string()));
        let file_indent = (0..n)
            .map(|j| lines[start + j])
            .find(|l| !l.trim().is_empty())
            .map(indent_of)
            .unwrap_or("");
        for line in &replacement {
            if reindent && file_indent != old_indent {
                match line.strip_prefix(old_indent) {
                    Some(rest) if !line.trim().is_empty() => {
                        out.push(format!("{file_indent}{rest}"))
                    }
                    _ => out.push(line.to_string()),
                }
            } else {
                out.push(line.to_string());
            }
        }
        at = start + n;
    }
    out.extend(lines[at..].iter().map(|l| l.to_string()));
    done(out.join("\n"), starts.len())
}

fn grams(text: &str) -> HashSet<(char, char)> {
    let chars: Vec<char> = text.trim().chars().collect();
    chars.windows(2).map(|w| (w[0], w[1])).collect()
}

fn similarity(a: &str, b: &str) -> f64 {
    let (ga, gb) = (grams(a), grams(b));
    if ga.is_empty() || gb.is_empty() {
        return if a.trim() == b.trim() { 1.0 } else { 0.0 };
    }
    let shared = ga.intersection(&gb).count() as f64;
    2.0 * shared / (ga.len() + gb.len()) as f64
}

pub const WINDOW: usize = 12;
const SCAN_MAX: usize = 20_000;

pub fn closest(view: &str, old: &str) -> Option<String> {
    let lines: Vec<&str> = view.split('\n').collect();
    if lines.len() > SCAN_MAX {
        return None;
    }
    let old_lines: Vec<&str> = old
        .trim_end_matches('\n')
        .split('\n')
        .take(WINDOW)
        .collect();
    let n = old_lines.len().min(lines.len());
    if n == 0 {
        return None;
    }
    let mut best: Option<(f64, usize)> = None;
    for i in 0..=(lines.len() - n) {
        let score: f64 = (0..n)
            .map(|j| similarity(lines[i + j], old_lines[j]))
            .sum::<f64>()
            / n as f64;
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, i));
        }
    }
    let (score, at) = best?;
    if score < 0.4 {
        return None;
    }
    Some(
        (at..at + n)
            .map(|i| numbered(i + 1, lines[i]))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}
