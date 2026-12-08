use super::*;

#[test]
fn headings_and_paragraphs() {
    assert_eq!(
        to_html("# Title\n\nfirst\nsecond"),
        "<h1>Title</h1><p>first<br>second</p>"
    );
    assert_eq!(to_html("### Deep"), "<h3>Deep</h3>");
}

#[test]
fn bold_italic_strike_and_code_spans() {
    assert_eq!(
        to_html("a **b** and *c* and ~~d~~ and `e`"),
        "<p>a <strong>b</strong> and <em>c</em> and <del>d</del> and <code>e</code></p>"
    );
}

#[test]
fn links_keep_their_address_and_unsafe_ones_become_text() {
    assert_eq!(
        to_html("[site](https://example.com/a?b=1&c=2)"),
        "<p><a href=\"https://example.com/a?b=1&amp;c=2\">site</a></p>"
    );
    assert_eq!(to_html("[bad](javascript:alert)"), "<p>bad</p>");
}

#[test]
fn escapes_angle_brackets_and_ampersands() {
    assert_eq!(
        to_html("1 < 2 & 3 > 2 <script>x</script>"),
        "<p>1 &lt; 2 &amp; 3 &gt; 2 &lt;script&gt;x&lt;/script&gt;</p>"
    );
}

#[test]
fn bullet_and_numbered_lists() {
    assert_eq!(to_html("- one\n- two"), "<ul><li>one</li><li>two</li></ul>");
    assert_eq!(
        to_html("1. one\n2. two"),
        "<ol><li>one</li><li>two</li></ol>"
    );
}

#[test]
fn nested_lists_sit_inside_their_parent_item() {
    assert_eq!(
        to_html("- a\n  - b\n  - c\n- d"),
        "<ul><li>a<ul><li>b</li><li>c</li></ul></li><li>d</li></ul>"
    );
    assert_eq!(
        to_html("1. a\n  - b"),
        "<ol><li>a<ul><li>b</li></ul></li></ol>"
    );
}

#[test]
fn code_blocks_are_escaped_and_not_formatted() {
    assert_eq!(
        to_html("```rust\nlet a = **b** < c;\n```"),
        "<pre><code>let a = **b** &lt; c;</code></pre>"
    );
}

#[test]
fn tables_have_a_header_and_rows() {
    assert_eq!(
        to_html("| a | b |\n|---|---|\n| **1** | 2 |"),
        "<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\"><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td><strong>1</strong></td><td>2</td></tr></tbody></table>"
    );
}

#[test]
fn quotes_and_rules() {
    assert_eq!(
        to_html("> one\n> two"),
        "<blockquote>one<br>two</blockquote>"
    );
    assert_eq!(to_html("a\n\n---\n\nb"), "<p>a</p><hr><p>b</p>");
}

#[test]
fn empty_text_gives_nothing() {
    assert_eq!(to_html(""), "");
}
