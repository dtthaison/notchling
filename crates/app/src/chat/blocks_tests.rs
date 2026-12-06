use std::path::Path;

use notchling_engine::transcript::model::ToolKind;
use notchling_kit::Icon;

use super::blocks::{closed_paste_blocks, markdown_blocks, plain_blocks, Shown};
use super::markdown::Span;
use super::markdown_cache::{Inline, Item, Part};
use super::rows::{Output, Row, ToolRow};

fn words(text: &str) -> Vec<Span> {
    vec![Span {
        text: text.into(),
        ..Span::default()
    }]
}

fn inline(text: &str) -> Inline {
    Inline {
        spans: words(text),
        images: Vec::new(),
    }
}

fn user(text: &str) -> Row {
    Row::User {
        text: text.into(),
        images: 0,
        queued: false,
        sending: false,
        outbox: None,
        merged: false,
        pastes: Vec::new(),
    }
}

fn step(id: &str, kind: ToolKind, input: &str, output: Option<(&str, usize)>) -> ToolRow {
    ToolRow {
        id: id.into(),
        kind,
        icon: Icon::Terminal,
        title: "Ran it".into(),
        input: input.into(),
        output: output.map(|(text, more)| Output {
            text: text.into(),
            more,
        }),
        diff: Vec::new(),
        added: 0,
        removed: 0,
        is_error: false,
        finished: true,
        browser: None,
        parent: None,
    }
}

fn none_open(_: &str) -> bool {
    false
}

fn blocks_of(row: &Row, id: &str, open: &[&str], live: bool) -> Vec<String> {
    let is_open = |key: &str| open.contains(&key);
    let is_file = |p: &Path| p != Path::new("/tmp/gone.png");
    let shown = Shown {
        is_open: &is_open,
        live,
        is_file: &is_file,
    };
    plain_blocks(row, id, None, &shown)
}

#[test]
fn a_user_row_is_its_words_without_image_paths() {
    let row = user("look at these\n\n'/tmp/Shot 1.png' /tmp/a.rs /tmp/gone.png");
    assert_eq!(
        blocks_of(&row, "u1", &[], false),
        vec!["look at these\n\n/tmp/a.rs /tmp/gone.png".to_owned()]
    );
}

#[test]
fn a_picture_only_message_has_no_block() {
    assert!(blocks_of(&user("'/tmp/x y.png'"), "u1", &[], false).is_empty());
    assert_eq!(blocks_of(&user("hi"), "u1", &[], false), vec!["hi"]);
}

#[test]
fn markdown_parts_give_blocks_in_draw_order() {
    let message = vec![
        Part::Heading {
            level: 2,
            spans: words("Title"),
        },
        Part::Paragraph(inline("Some text")),
        Part::List(vec![
            Item {
                marker: "•".into(),
                depth: 0,
                inline: inline("one"),
            },
            Item {
                marker: "•".into(),
                depth: 0,
                inline: inline("two"),
            },
            Item {
                marker: "•".into(),
                depth: 1,
                inline: inline("three"),
            },
        ]),
        Part::Code {
            language: "rs".into(),
            text: "fn main() {}".into(),
        },
        Part::Table {
            header: vec![words("a"), words("b")],
            rows: vec![vec![words("1"), words("2")], vec![words("3"), words("4")]],
        },
        Part::Rule,
    ];
    let blocks = markdown_blocks(&message);
    assert_eq!(blocks.len(), 1 + 1 + 3 + 1 + (2 + 4));
    assert_eq!(
        blocks,
        [
            "Title",
            "Some text",
            "one",
            "two",
            "three",
            "fn main() {}",
            "a",
            "b",
            "1",
            "2",
            "3",
            "4"
        ]
    );
    let is_file = |_: &Path| false;
    let shown = Shown {
        is_open: &none_open,
        live: false,
        is_file: &is_file,
    };
    let reply = Row::Assistant {
        text: "unused".into(),
    };
    assert_eq!(plain_blocks(&reply, "a1", Some(&message), &shown), blocks);
    assert!(plain_blocks(&reply, "a1", None, &shown).is_empty());
}

#[test]
fn a_run_of_spans_is_one_block() {
    let message = vec![Part::Paragraph(Inline {
        spans: vec![
            Span {
                text: "bold ".into(),
                bold: true,
                ..Span::default()
            },
            Span {
                text: "code".into(),
                code: true,
                ..Span::default()
            },
            Span {
                text: " link".into(),
                link: Some("https://example.com".into()),
                ..Span::default()
            },
        ],
        images: vec!["/tmp/x.png".into()],
    })];
    assert_eq!(markdown_blocks(&message), ["bold code link"]);
}

#[test]
fn a_closed_group_has_no_blocks_and_an_open_step_has_input_then_output() {
    let tools = Row::Tools(vec![
        step("s1", ToolKind::Shell, "ls", Some(("a\nb", 0))),
        step("s2", ToolKind::Shell, "pwd", Some(("/x", 0))),
    ]);
    assert!(blocks_of(&tools, "g1", &["s1"], false).is_empty());
    assert!(blocks_of(&tools, "g1", &["g1"], false).is_empty());
    assert_eq!(
        blocks_of(&tools, "g1", &["g1", "s1"], false),
        ["ls", "a\nb"]
    );
    assert_eq!(
        blocks_of(&tools, "g1", &["g1", "s1", "s2"], false),
        ["ls", "a\nb", "pwd", "/x"]
    );
    let read = Row::Tools(vec![step("r1", ToolKind::Read, "/x/a.rs", Some(("fn", 0)))]);
    assert_eq!(blocks_of(&read, "g2", &["g2", "r1"], false), ["fn"]);
    let mut edit = step("e1", ToolKind::Edit, "/x/a.rs", None);
    edit.diff = vec![notchling_engine::transcript::model::DiffLine {
        kind: notchling_engine::transcript::model::DiffKind::Add,
        text: "x".into(),
        number: Some(1),
    }];
    assert!(blocks_of(&Row::Tools(vec![edit]), "g3", &["g3", "e1"], false).is_empty());
}

#[test]
fn the_live_group_counts_as_open() {
    let tools = Row::Tools(vec![step("s1", ToolKind::Shell, "ls", Some(("a", 0)))]);
    assert!(blocks_of(&tools, "g1", &[], true).is_empty());
    assert_eq!(blocks_of(&tools, "g1", &["s1"], true), ["ls", "a"]);
}

#[test]
fn a_long_output_ends_with_its_more_lines_note() {
    let tools = Row::Tools(vec![step(
        "s1",
        ToolKind::Shell,
        "seq 1 99",
        Some(("1\n2", 97)),
    )]);
    assert_eq!(
        blocks_of(&tools, "g1", &["g1", "s1"], false),
        ["seq 1 99", "1\n2\n… +97 lines"]
    );
}

#[test]
fn a_command_output_is_its_text() {
    let row = Row::CommandOutput {
        text: "done".into(),
    };
    assert_eq!(blocks_of(&row, "c1", &[], false), ["done"]);
}

#[test]
fn thinking_turn_ends_and_notices_have_none() {
    let rows = [
        Row::Thinking {
            title: "Thought for 4s".into(),
            text: "hmm".into(),
        },
        Row::TurnEnd {
            text: "Worked for 48s".into(),
        },
        Row::Notice {
            text: "Switched account".into(),
            icon: Icon::Clock,
        },
    ];
    for row in &rows {
        assert!(blocks_of(row, "x", &["x"], true).is_empty());
    }
}

fn pasted(text: &str, pastes: &[&str]) -> Row {
    Row::User {
        text: text.into(),
        images: 0,
        queued: false,
        sending: false,
        outbox: None,
        merged: false,
        pastes: pastes.iter().map(|p| p.to_string()).collect(),
    }
}

#[test]
fn a_pasted_text_is_a_block_of_its_own_between_the_words() {
    let row = pasted(
        "see [Pasted text +2 lines] and [Pasted text] ok",
        &["a\nb", "one"],
    );
    assert_eq!(
        blocks_of(&row, "u1", &[], false),
        vec!["see", "a\nb", "and", "one", "ok"]
    );
}

#[test]
fn a_message_without_a_matching_placeholder_stays_one_block() {
    let row = pasted("plain words", &["a\nb"]);
    assert_eq!(blocks_of(&row, "u1", &[], false), vec!["plain words"]);
}

#[test]
fn only_the_closed_pastes_are_left_undrawn() {
    let row = pasted(
        "see [Pasted text +2 lines] and [Pasted text] ok",
        &["a\nb", "one"],
    );
    let none = |_: &str| false;
    let first = |key: &str| key == "u1-paste-0";
    let is_file = |_: &Path| true;
    let closed = |is_open: &dyn Fn(&str) -> bool| {
        closed_paste_blocks(
            &row,
            "u1",
            &Shown {
                is_open,
                live: false,
                is_file: &is_file,
            },
        )
    };
    assert_eq!(closed(&none), vec![1, 3]);
    assert_eq!(closed(&first), vec![3]);
    assert!(closed_paste_blocks(
        &user("hi"),
        "u1",
        &Shown {
            is_open: &none,
            live: false,
            is_file: &is_file
        }
    )
    .is_empty());
}
