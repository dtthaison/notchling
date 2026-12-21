use notchling_engine::forge::permission::Permission;
use serde_json::Value;

#[derive(Debug, PartialEq, Eq)]
pub enum Class {
    Free,
    Needs(Option<String>, Permission),
    Refused,
}

const MUTATIONS: [(&str, Permission); 2] = [
    ("markPullRequestReadyForReview", Permission::Pr),
    ("setIssueStatus", Permission::Issues),
];

const FREE_WRITES: [&str; 0] = [];

pub fn classify(method: &str, path: &str, body: Option<&Value>) -> Class {
    if method == "GET" || method == "HEAD" {
        return Class::Free;
    }
    if path == "/graphql" {
        return graphql(body);
    }
    let Some(rest) = path.strip_prefix("/repos/") else {
        return if FREE_WRITES.contains(&path) {
            Class::Free
        } else {
            Class::Refused
        };
    };
    let mut parts = rest.splitn(3, '/');
    let (Some(owner), Some(name)) = (
        parts.next().filter(|p| !p.is_empty()),
        parts.next().filter(|p| !p.is_empty()),
    ) else {
        return Class::Refused;
    };
    let tail: Vec<&str> = parts
        .next()
        .unwrap_or_default()
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    let permission = match (method, tail.as_slice()) {
        ("POST", ["check-runs"])
        | ("PATCH", ["check-runs", _])
        | ("POST", ["statuses", _])
        | ("POST", ["actions", "runs", _, "rerun-failed-jobs" | "rerun"]) => return Class::Free,
        (_, ["issues", "comments", _]) | (_, ["issues", _, "comments"]) => Permission::Comment,
        ("POST", ["issues"])
        | (_, ["issues", _])
        | (_, ["issues", _, "labels" | "sub_issues"])
        | (_, ["issues", _, "labels", _]) => Permission::Issues,
        ("POST", ["pulls", _, "reviews" | "comments"])
        | ("PATCH" | "DELETE", ["pulls", "comments", _])
        | ("POST", ["pulls", _, "comments", _, "replies"])
        | (_, ["pulls", _, "reviews", ..]) => Permission::Comment,
        ("PUT", ["pulls", _, "merge"]) => Permission::Merge,
        ("PUT", ["pulls", _, "update-branch"]) | ("POST", ["merges"]) => Permission::Push,
        ("POST", ["pulls"])
        | ("PATCH", ["pulls", _])
        | ("POST" | "DELETE", ["pulls", _, "requested_reviewers"]) => Permission::Pr,
        (_, ["git", "refs", ..]) | ("POST", ["git", "commits" | "trees" | "blobs"]) => {
            Permission::Push
        }
        ("PUT" | "DELETE", ["contents", ..]) => Permission::Push,
        ("POST", ["releases"]) | (_, ["releases", _]) => Permission::Release,
        _ => return Class::Refused,
    };
    Class::Needs(Some(format!("{owner}/{name}")), permission)
}

fn graphql(body: Option<&Value>) -> Class {
    let Some(query) = body.and_then(|b| b["query"].as_str()) else {
        return Class::Refused;
    };
    let words = || {
        query
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty())
    };
    if !words().any(|w| w == "mutation") {
        let other = words().any(|w| w == "subscription");
        return if other { Class::Refused } else { Class::Free };
    }
    let Some(fields) = mutation_fields(query) else {
        return Class::Refused;
    };
    let mut needed: Option<Permission> = None;
    for field in fields {
        match MUTATIONS.iter().find(|(name, _)| *name == field) {
            Some((_, permission)) if needed.is_none_or(|p| p == *permission) => {
                needed = Some(*permission);
            }
            _ => return Class::Refused,
        }
    }
    match needed {
        Some(permission) => Class::Needs(None, permission),
        None => Class::Refused,
    }
}

#[derive(PartialEq)]
enum Token {
    Name(String),
    Punct(char),
}

fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => loop {
                match chars.next()? {
                    '\\' => {
                        chars.next();
                    }
                    '"' => break,
                    _ => {}
                }
            },
            '#' => {
                for n in chars.by_ref() {
                    if n == '\n' {
                        break;
                    }
                }
            }
            c if c.is_alphanumeric() || c == '_' => {
                let mut word = String::from(c);
                while let Some(n) = chars
                    .peek()
                    .copied()
                    .filter(|n| n.is_alphanumeric() || *n == '_')
                {
                    word.push(n);
                    chars.next();
                }
                out.push(Token::Name(word));
            }
            c if c.is_whitespace() || c == ',' => {}
            c => out.push(Token::Punct(c)),
        }
    }
    Some(out)
}

fn mutation_fields(query: &str) -> Option<Vec<String>> {
    let tokens = tokens(query)?;
    if tokens.first() != Some(&Token::Name("mutation".into())) {
        return None;
    }
    let mut depth = 0usize;
    let mut selections = 0;
    let mut fields = Vec::new();
    for (index, token) in tokens.iter().enumerate().skip(1) {
        match token {
            Token::Punct('{') => {
                if depth == 0 {
                    selections += 1;
                }
                depth += 1;
            }
            Token::Punct('(' | '[') => depth += 1,
            Token::Punct('}' | ')' | ']') => depth = depth.checked_sub(1)?,
            Token::Punct('.' | '@') if selections == 1 && depth == 1 => return None,
            Token::Name(name)
                if selections == 1
                    && depth == 1
                    && tokens.get(index + 1) != Some(&Token::Punct(':')) =>
            {
                fields.push(name.clone());
            }
            _ => {}
        }
    }
    (depth == 0 && selections == 1).then_some(fields)
}
