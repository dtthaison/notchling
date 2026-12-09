use std::path::Path;

use super::*;
use crate::chat::blocks::markdown_blocks;
use crate::chat::markdown_cache::{Cache, Message};
use crate::chat::paths::Probe;
use crate::chat::selection::{range_in, At};

struct Nothing;

impl Probe for Nothing {
    fn exists(&self, _: &Path) -> bool {
        false
    }
    fn is_dir(&self, _: &Path) -> bool {
        false
    }
    fn home(&self) -> Option<&Path> {
        None
    }
}

fn message(markdown: &str) -> Message {
    Cache::with_probe(Nothing).message("m", markdown, "")
}

fn picked(
    message: &Message,
    start: (usize, usize),
    end: (usize, usize),
) -> Vec<Option<Range<usize>>> {
    let (from, to) = (
        At {
            order: start.0,
            index: start.1,
        },
        At {
            order: end.0,
            index: end.1,
        },
    );
    markdown_blocks(message)
        .iter()
        .enumerate()
        .map(|(order, text)| range_in(from, to, order, text.len()))
        .collect()
}

fn everything(message: &Message) -> Vec<Option<Range<usize>>> {
    let last = markdown_blocks(message).len() - 1;
    picked(message, (0, 0), (last, usize::MAX))
}

fn html(message: &Message, ranges: Vec<Option<Range<usize>>>) -> Option<String> {
    selection_html(&[RowCopy {
        source: Source::Markdown(message),
        ranges,
    }])
}

#[test]
fn part_of_one_paragraph_keeps_its_inline_formatting_and_no_block() {
    let m = message("hello **bold world** and `code` end");
    assert_eq!(
        html(&m, picked(&m, (0, 6), (0, 13))).as_deref(),
        Some("<strong>bold wo</strong>")
    );
    assert_eq!(
        html(&m, picked(&m, (0, 0), (0, 8))).as_deref(),
        Some("hello <strong>bo</strong>")
    );
    assert_eq!(
        html(&m, picked(&m, (0, 14), (0, 25))).as_deref(),
        Some("<strong>ld</strong> and <code>code</code>")
    );
}

#[test]
fn a_whole_paragraph_is_a_paragraph_with_its_line_breaks() {
    let m = message("first *line*\nsecond [site](https://example.com)");
    assert_eq!(
        html(&m, everything(&m)).as_deref(),
        Some("<p>first <em>line</em><br>second <a href=\"https://example.com\">site</a></p>")
    );
}

#[test]
fn a_selection_across_a_list_is_a_list() {
    let m = message("- one\n- **two**\n- three");
    assert_eq!(
        html(&m, everything(&m)).as_deref(),
        Some("<ul><li>one</li><li><strong>two</strong></li><li>three</li></ul>")
    );
    assert_eq!(
        html(&m, picked(&m, (0, 2), (1, 2))).as_deref(),
        Some("<ul><li>e</li><li><strong>tw</strong></li></ul>")
    );
}

#[test]
fn a_lone_list_item_is_inline() {
    let m = message("1. one\n2. **two**");
    assert_eq!(
        html(&m, picked(&m, (1, 0), (1, 3))).as_deref(),
        Some("<strong>two</strong>")
    );
}

#[test]
fn a_table_keeps_its_rows_and_cells() {
    let m = message("| name | size |\n| --- | --- |\n| **a** | 1 |\n| b | 2 |");
    assert_eq!(
        html(&m, everything(&m)).as_deref(),
        Some(
            "<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\"><thead><tr><th>name</th><th>size</th></tr></thead><tbody><tr><td><strong>a</strong></td><td>1</td></tr><tr><td>b</td><td>2</td></tr></tbody></table>"
        )
    );
    assert_eq!(
        html(&m, picked(&m, (3, 0), (4, 1))).as_deref(),
        Some(
            "<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\"><tbody><tr><td></td><td>1</td></tr><tr><td>b</td><td></td></tr></tbody></table>"
        )
    );
}

#[test]
fn a_whole_code_block_keeps_its_text_and_a_part_of_it_is_code() {
    let m = message("```rust\nlet a = 1 < 2;\nlet b = 3;\n```");
    assert_eq!(
        html(&m, everything(&m)).as_deref(),
        Some("<pre><code>let a = 1 &lt; 2;\nlet b = 3;</code></pre>")
    );
    assert_eq!(
        html(&m, picked(&m, (0, 4), (0, 9))).as_deref(),
        Some("<code>a = 1</code>")
    );
}

#[test]
fn a_mixed_selection_keeps_every_block() {
    let m = message(
        "# Title\n\nSome **bold** text.\n\n- x\n- y\n\n> quoted\n\n```\ncode\n```\n\n---\n\nend",
    );
    let out = html(&m, everything(&m)).unwrap_or_default();
    assert_eq!(
        out,
        "<h1>Title</h1><p>Some <strong>bold</strong> text.</p><ul><li>x</li><li>y</li></ul><blockquote>quoted</blockquote><pre><code>code</code></pre><hr><p>end</p>"
    );
}

#[test]
fn a_partial_start_and_end_keep_their_block_tags() {
    let m = message("# Title\n\nSome **bold** text.\n\nlast one");
    assert_eq!(
        html(&m, picked(&m, (0, 2), (2, 4))).as_deref(),
        Some("<h1>tle</h1><p>Some <strong>bold</strong> text.</p><p>last</p>")
    );
}

#[test]
fn text_rows_ride_along_and_alone_give_no_html() {
    let m = message("some **words**");
    let rows = [
        RowCopy {
            source: Source::Text(&["a < b\nsecond".to_owned()]),
            ranges: vec![Some(0..12)],
        },
        RowCopy {
            source: Source::Markdown(&m),
            ranges: everything(&m),
        },
    ];
    assert_eq!(
        selection_html(&rows).as_deref(),
        Some("<p>a &lt; b<br>second</p><p>some <strong>words</strong></p>")
    );
    let plain = [RowCopy {
        source: Source::Text(&["only".to_owned()]),
        ranges: vec![Some(0..4)],
    }];
    assert_eq!(selection_html(&plain), None);
    assert_eq!(
        selection_html(&[RowCopy {
            source: Source::Markdown(&m),
            ranges: vec![None],
        }]),
        None
    );
}
