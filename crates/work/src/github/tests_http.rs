use super::http::{parse_gh_output, Request, Response, JSON};

#[test]
fn headers_and_body_are_split() {
    let text = "HTTP/2.0 200 OK\r\nContent-Type: application/json\r\nEtag: W/\"abc\"\r\nX-RateLimit-Remaining: 4999\r\nLink: <https://api.github.invalid/p?page=2>; rel=\"next\"\r\n\r\n[1,2]";
    let r = parse_gh_output(text).unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(r.body, "[1,2]");
    assert_eq!(r.header("etag"), Some("W/\"abc\""));
    assert_eq!(
        r.etag().map(|e| e.as_str().to_string()),
        Some("W/\"abc\"".into())
    );
    assert_eq!(r.rate().remaining, Some(4999));
    assert!(r.has_next());
}

#[test]
fn bare_newlines_work_too() {
    let r = parse_gh_output("HTTP/1.1 304 Not Modified\nEtag: \"x\"\n\n").unwrap();
    assert_eq!(r.status, 304);
    assert_eq!(r.body, "");
    assert!(!r.has_next());
}

#[test]
fn headers_only_without_a_blank_line() {
    let r = parse_gh_output("HTTP/2.0 304 Not Modified\r\nEtag: \"x\"").unwrap();
    assert_eq!(r.status, 304);
    assert_eq!(r.header("etag"), Some("\"x\""));
}

#[test]
fn a_body_that_looks_like_headers_is_left_alone() {
    let r = parse_gh_output("HTTP/2.0 200 OK\r\n\r\nx: y\n\nmore").unwrap();
    assert_eq!(r.body, "x: y\n\nmore");
    assert!(r.headers.is_empty());
}

#[test]
fn a_redirect_chain_uses_the_last_block() {
    let text = "HTTP/2.0 302 Found\r\nLocation: elsewhere\r\n\r\nHTTP/2.0 200 OK\r\nEtag: \"z\"\r\n\r\nbody";
    let r = parse_gh_output(text).unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(r.body, "body");
    assert_eq!(r.header("location"), None);
}

#[test]
fn text_that_is_not_a_response_is_none() {
    assert!(parse_gh_output("").is_none());
    assert!(parse_gh_output("gh: not logged in").is_none());
    assert!(parse_gh_output("HTTP/2.0 banana\r\n\r\n").is_none());
    assert!(parse_gh_output("[earlier output cut]\nHTTP/2.0 200 OK\r\n\r\n").is_none());
}

#[test]
fn a_request_key_lists_its_query() {
    let r = Request::new("repos/o/n/pulls".into(), JSON)
        .query("state", "open")
        .query("per_page", "100");
    assert_eq!(r.key(), "repos/o/n/pulls?state=open&per_page=100");
    assert_eq!(Request::new("a".into(), JSON).key(), "a");
}

#[test]
fn response_headers_are_lowercased() {
    let r = Response::new(200, &[("ETag", "\"q\"")], "");
    assert_eq!(r.header("etag"), Some("\"q\""));
}
