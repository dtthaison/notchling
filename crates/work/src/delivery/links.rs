use crate::github::{Error, GitHub, Repo};

pub const MAX_LINKS: usize = 10;
const PHRASE: &str = "part of";
const COMMENT: (&str, &str) = ("<!--", "-->");

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    pub issues: Vec<u64>,
    pub more: bool,
}

fn fence_of(line: &str) -> Option<(char, usize)> {
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let len = line.chars().take_while(|c| *c == mark).count();
    (len >= 3).then_some((mark, len))
}

fn without_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(COMMENT.0) {
        out.push_str(before);
        out.push('\n');
        rest = after.split_once(COMMENT.1).map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

fn prose(body: &str) -> Vec<String> {
    let mut fence: Option<(char, usize)> = None;
    let mut kept = String::new();
    for line in body.lines() {
        let inner = line.trim_start();
        if let Some((mark, len)) = fence {
            let closes = fence_of(inner).is_some_and(|(m, n)| m == mark && n >= len);
            if closes && inner.trim_end().chars().all(|c| c == mark) {
                fence = None;
            }
            continue;
        }
        fence = fence_of(inner);
        let code = fence.is_some() || line.starts_with("    ") || line.starts_with('\t');
        if !code && !inner.starts_with('>') {
            kept.push_str(line);
        }
        kept.push('\n');
    }
    without_comments(&kept)
        .lines()
        .map(|line| line.split('`').step_by(2).collect::<Vec<_>>().join("\n"))
        .collect()
}

fn after_space(text: &str) -> Option<&str> {
    let rest = text.trim_start_matches([' ', '\t']);
    (rest.len() < text.len()).then_some(rest)
}

fn number_at(text: &str, repo: &str) -> Option<u64> {
    let (name, rest) = text.split_once('#')?;
    if !name.is_empty() && !name.eq_ignore_ascii_case(repo) {
        return None;
    }
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (digits, tail) = rest.split_at(end);
    if tail.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
        return None;
    }
    digits.parse().ok().filter(|n| *n > 0)
}

pub fn part_of(body: &str, repo: &str) -> Vec<u64> {
    let mut found = Vec::new();
    for line in prose(body) {
        let lower = line.to_ascii_lowercase();
        for (at, _) in lower.match_indices(PHRASE) {
            if lower[..at].ends_with(|c: char| c.is_alphanumeric()) {
                continue;
            }
            let Some(rest) = after_space(&lower[at + PHRASE.len()..]) else {
                continue;
            };
            let rest = rest
                .strip_prefix("issue")
                .and_then(after_space)
                .unwrap_or(rest);
            if let Some(number) = number_at(rest, repo) {
                if !found.contains(&number) {
                    found.push(number);
                }
            }
        }
    }
    found
}

pub fn linked_issues(
    github: &dyn GitHub,
    repo: &Repo,
    pull: u64,
    body: Option<&str>,
) -> Result<Links, Error> {
    let mut all = github.pull_closing(repo, pull)?;
    let body = match body {
        Some(body) => body.to_string(),
        None => github
            .pull(repo, pull, None)?
            .fresh()
            .ok_or(Error::Unreadable("pull request"))?
            .body
            .expose()
            .to_string(),
    };
    all.extend(part_of(&body, &repo.full()));
    let mut issues = Vec::new();
    for number in all {
        if !issues.contains(&number) {
            issues.push(number);
        }
    }
    let more = issues.len() > MAX_LINKS;
    issues.truncate(MAX_LINKS);
    Ok(Links { issues, more })
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
