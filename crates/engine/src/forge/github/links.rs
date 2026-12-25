use super::HOST;

fn escaped(text: &str) -> String {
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

pub fn repo_page(slug: &str) -> String {
    format!("https://{HOST}/{slug}")
}

pub fn pull_page(slug: &str, number: u64) -> String {
    format!("{}/pull/{number}", repo_page(slug))
}

pub fn issue_page(slug: &str, number: u64) -> String {
    format!("{}/issues/{number}", repo_page(slug))
}

pub fn review_page(slug: &str, number: u64, id: u64) -> String {
    format!("{}#pullrequestreview-{id}", pull_page(slug, number))
}

pub fn new_issue_page(slug: &str, title: &str, body: &str) -> String {
    format!(
        "{}/issues/new?title={}&body={}",
        repo_page(slug),
        escaped(title),
        escaped(body)
    )
}

pub fn clone_address(slug: &str) -> String {
    format!("{}.git", repo_page(slug))
}

pub fn page_path(url: &str) -> Option<&str> {
    url.strip_prefix("https://")?
        .strip_prefix(HOST)?
        .strip_prefix('/')
}

pub fn is_page(url: &str) -> bool {
    page_path(url).is_some()
}

pub fn remote_path(address: &str) -> Option<&str> {
    if let Some(path) = address.strip_prefix("git@github.com:") {
        return Some(path);
    }
    let (_, after) = address.split_once("://")?;
    let after = after.rsplit_once('@').map_or(after, |(_, rest)| rest);
    let (host, path) = after.split_once('/')?;
    host.split(':')
        .next()
        .is_some_and(|host| host.eq_ignore_ascii_case(HOST))
        .then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_written_as_before() {
        assert_eq!(repo_page("o/n"), "https://github.com/o/n");
        assert_eq!(pull_page("o/n", 7), "https://github.com/o/n/pull/7");
        assert_eq!(issue_page("o/n", 7), "https://github.com/o/n/issues/7");
        assert_eq!(
            review_page("o/n", 7, 9),
            "https://github.com/o/n/pull/7#pullrequestreview-9"
        );
        assert_eq!(
            new_issue_page("o/n", "a b-._~", "&\u{e9}\n%#+"),
            "https://github.com/o/n/issues/new?title=a%20b-._~&body=%26%C3%A9%0A%25%23%2B"
        );
        assert_eq!(clone_address("o/n"), "https://github.com/o/n.git");
    }

    #[test]
    fn a_page_is_https_on_this_host() {
        for url in [
            "https://github.com/",
            "https://github.com/o/n",
            "https://github.com/a b",
        ] {
            assert!(is_page(url), "{url}");
        }
        for url in [
            "",
            "https://github.com",
            " https://github.com/o",
            "http://github.com/o",
            "https://GitHub.com/o",
            "https://github.com.evil.example/x",
            "https://github.com@evil.example/x",
            "https://evil.example/github.com/x",
        ] {
            assert!(!is_page(url), "{url}");
        }
        assert_eq!(page_path("https://github.com/o/n"), Some("o/n"));
    }
}
