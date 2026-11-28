use super::scrub::{scrub as clean, ZWSP};

fn s(text: &str) -> String {
    clean(text, 500, None)
}

#[test]
fn plain_text_is_unchanged() {
    assert_eq!(s("The change is complete."), "The change is complete.");
}

#[test]
fn links_are_broken() {
    let out = s("see https://example.invalid/x and www.example.invalid");
    assert!(!out.contains("://"));
    assert!(out.contains(&format!(":{ZWSP}//")));
    assert!(out.contains(&format!("www{ZWSP}.example")));
}

#[test]
fn mentions_are_broken() {
    let out = s("thanks @octocat and @org/team");
    assert!(!out.contains("@o"));
    assert!(!out.contains("@org"));
    assert!(out.contains(&format!("@{ZWSP}octocat")));
}

#[test]
fn references_are_broken() {
    let out = s("fixes #12, octo/hello#7 and GH-9");
    assert!(!out.contains("#12"));
    assert!(out.contains(&format!("#{ZWSP}12")));
    assert!(out.contains(&format!("octo/hello#{ZWSP}7")));
    assert!(out.contains(&format!("GH-{ZWSP}9")));
}

#[test]
fn the_own_number_stays_a_plain_reference() {
    assert_eq!(
        clean("this is #5, not #6", 500, Some(5)),
        format!("this is #5, not #{ZWSP}6")
    );
}

#[test]
fn gh_inside_a_word_is_left_alone() {
    assert_eq!(s("hugh-5"), "hugh-5");
}

#[test]
fn invisible_and_bidi_characters_go() {
    let out = s("a\u{202e}b\u{200b}c\u{200d}d\u{feff}e\u{2066}f\u{fe0f}g\u{e0041}h");
    assert_eq!(out, "abcdefgh");
}

#[test]
fn control_and_odd_spaces_become_one_space() {
    assert_eq!(s("a\r\n\t b\u{2028}c\u{a0}\u{a0}d"), "a b c d");
}

#[test]
fn markup_is_neutralised() {
    let out = s("<b>x</b> [link](y) `code` a & b");
    assert_eq!(out, "&lt;b&gt;x&lt;/b&gt; (link)(y) 'code' a &amp; b");
}

#[test]
fn leading_markdown_is_escaped() {
    assert_eq!(s("# heading"), "\\# heading");
    assert_eq!(s("- item"), "\\- item");
    assert_eq!(s("1. first"), "1\\. first");
    assert_eq!(s("2) second"), "2\\) second");
    assert_eq!(s("1234567890. long"), "1234567890. long");
}

#[test]
fn the_limit_counts_characters() {
    assert_eq!(clean("ééééé", 3, None), "ééé");
    assert_eq!(clean("abc", 0, None), "");
}

#[test]
fn empty_and_blank_text_is_empty() {
    assert_eq!(s(""), "");
    assert_eq!(s(" \u{200b}\t "), "");
}

#[test]
fn scrubbing_twice_adds_nothing_visible() {
    let once = s("see https://x.invalid @a #1 www.q.invalid");
    let twice = s(&once);
    assert!(!twice.contains("://"));
    assert!(!twice.contains("@a"));
    assert!(!twice.contains("#1"));
}
