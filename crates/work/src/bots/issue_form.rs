use crate::github::scrub;

pub const TITLE_CHARS: usize = 80;
pub const WHY_CHARS: usize = 400;
const PATH_CHARS: usize = 100;
const PATHS: usize = 8;

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn repo_ok(repo: &str) -> bool {
    let plain = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    matches!(repo.split_once('/'), Some((owner, name)) if plain(owner) && plain(name))
}

pub fn marker(item: &str) -> String {
    format!("<!-- notchling:item={item} -->")
}

pub fn issue_title(title: &str) -> Option<String> {
    let title = scrub(title, TITLE_CHARS, None);
    (!title.is_empty()).then_some(title)
}

pub fn issue_body(kind: &str, why: Option<&str>, paths: &[String]) -> String {
    let mut body = String::new();
    if let Some(why) = why {
        body.push_str(&scrub(why, WHY_CHARS, None));
        body.push_str("\n\n");
    }
    let kept: Vec<String> = paths
        .iter()
        .take(PATHS)
        .map(|p| scrub(p, PATH_CHARS, None))
        .filter(|p| !p.is_empty())
        .collect();
    if !kept.is_empty() {
        body.push_str(&format!("Where: {}\n\n", kept.join(", ")));
    }
    if matches!(kind, "bug" | "feature" | "docs" | "chore") {
        body.push_str(&format!("Kind: {kind}\n\n"));
    }
    body
}

pub fn new_issue_url(
    repo: &str,
    item: &str,
    kind: &str,
    title: &str,
    why: Option<&str>,
    paths: &[String],
) -> Option<String> {
    if !repo_ok(repo) || !item.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let title = issue_title(title)?;
    let mut body = issue_body(kind, why, paths);
    body.push_str(&marker(item));
    Some(format!(
        "https://github.com/{repo}/issues/new?title={}&body={}",
        encode(&title),
        encode(&body)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_builds_an_encoded_form_with_the_marker() {
        let url = new_issue_url(
            "acme/app",
            "w-abc123",
            "bug",
            "Fix the thing",
            Some("It breaks"),
            &["crates/a.rs".to_string()],
        )
        .unwrap();
        assert!(
            url.starts_with("https://github.com/acme/app/issues/new?title=Fix%20the%20thing&body=")
        );
        assert!(url.contains("notchling%3Aitem%3Dw-abc123"));
        assert!(!url.contains(' ') && !url.contains('<'));
    }

    #[test]
    fn words_are_scrubbed_before_they_are_sent() {
        let url = new_issue_url(
            "acme/app",
            "w-1",
            "bug",
            "Ping @everyone [x](http://evil)",
            None,
            &[],
        )
        .unwrap();
        assert!(!url.contains("%40everyone"));
        assert!(!url.contains("%3A%2F%2F") || url.contains("%E2%80%8B"));
    }

    #[test]
    fn a_bad_repo_or_id_gives_no_url() {
        assert!(new_issue_url("acme", "w-1", "bug", "t", None, &[]).is_none());
        assert!(new_issue_url("a/b/c", "w-1", "bug", "t", None, &[]).is_none());
        assert!(new_issue_url("a b/c", "w-1", "bug", "t", None, &[]).is_none());
        assert!(new_issue_url("a/b", "w 1", "bug", "t", None, &[]).is_none());
        assert!(new_issue_url("a/b", "w-1", "bug", "  ", None, &[]).is_none());
    }
}
