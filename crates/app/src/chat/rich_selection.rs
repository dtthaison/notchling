use std::ops::Range;

use notchling_engine::markdown::html::{
    code_html, escape, heading_html, list_html, paragraph_html, quote_html, spans_html, table_html,
    HtmlItem,
};
use notchling_engine::markdown::Span;

use crate::chat::markdown_cache::{spans_text, Part};

pub enum Source<'a> {
    Markdown(&'a [Part]),
    Text(&'a [String]),
}

pub struct RowCopy<'a> {
    pub source: Source<'a>,
    pub ranges: Vec<Option<Range<usize>>>,
}

pub fn selection_html(rows: &[RowCopy]) -> Option<String> {
    let rich = rows.iter().any(|row| {
        matches!(row.source, Source::Markdown(_)) && row.ranges.iter().any(Option::is_some)
    });
    if !rich {
        return None;
    }
    let chosen: usize = rows
        .iter()
        .map(|row| row.ranges.iter().flatten().count())
        .sum();
    let lone = chosen == 1;
    let mut out = String::new();
    for row in rows {
        match row.source {
            Source::Markdown(parts) => markdown_row(&mut out, parts, &row.ranges, lone),
            Source::Text(blocks) => text_row(&mut out, blocks, &row.ranges),
        }
    }
    (!out.is_empty()).then_some(out)
}

fn text_row(out: &mut String, blocks: &[String], ranges: &[Option<Range<usize>>]) {
    for (text, range) in blocks.iter().zip(ranges) {
        if let Some(range) = range {
            let piece = text.get(range.clone()).unwrap_or_default();
            out.push_str(&paragraph_html(&breaks(&escape(piece))));
        }
    }
}

fn breaks(html: &str) -> String {
    html.replace('\n', "<br>")
}

fn slice_spans(spans: &[Span], range: &Range<usize>) -> Vec<Span> {
    let mut out = Vec::new();
    let mut offset = 0;
    for span in spans {
        let end = offset + span.text.len();
        let from = range.start.max(offset);
        let to = range.end.min(end);
        if from < to {
            if let Some(text) = span.text.get(from - offset..to - offset) {
                out.push(Span {
                    text: text.to_owned(),
                    ..span.clone()
                });
            }
        }
        offset = end;
    }
    out
}

fn chosen_spans(spans: &[Span], range: Option<&Range<usize>>) -> Option<(Vec<Span>, bool)> {
    let range = range?;
    let whole = range.start == 0 && range.end >= spans_text(spans).len();
    Some((slice_spans(spans, range), whole))
}

fn inline_html(spans: &[Span]) -> String {
    breaks(&spans_html(spans))
}

fn markdown_row(out: &mut String, parts: &[Part], ranges: &[Option<Range<usize>>], lone: bool) {
    let mut at = 0;
    let mut pieces: Vec<Option<String>> = Vec::with_capacity(parts.len());
    for part in parts {
        let (piece, used) = part_html(part, ranges, at, lone);
        at += used;
        pieces.push(piece);
    }
    for (i, part) in parts.iter().enumerate() {
        match (&pieces[i], part) {
            (Some(piece), _) => out.push_str(piece),
            (None, Part::Rule) => {
                let before = i > 0 && pieces[i - 1].is_some();
                let after = pieces.get(i + 1).is_some_and(Option::is_some);
                if before && after {
                    out.push_str("<hr>");
                }
            }
            _ => {}
        }
    }
}

fn part_html(
    part: &Part,
    ranges: &[Option<Range<usize>>],
    at: usize,
    lone: bool,
) -> (Option<String>, usize) {
    let range = |i: usize| ranges.get(i).and_then(Option::as_ref);
    match part {
        Part::Heading { level, spans } => {
            let piece = chosen_spans(spans, range(at)).map(|(spans, whole)| {
                if lone && !whole {
                    inline_html(&spans)
                } else {
                    heading_html(*level, &inline_html(&spans))
                }
            });
            (piece, 1)
        }
        Part::Paragraph(inline) => (
            chosen_spans(&inline.spans, range(at)).map(|(spans, whole)| {
                if lone && !whole {
                    inline_html(&spans)
                } else {
                    paragraph_html(&inline_html(&spans))
                }
            }),
            1,
        ),
        Part::Quote(inline) => (
            chosen_spans(&inline.spans, range(at)).map(|(spans, whole)| {
                if lone && !whole {
                    inline_html(&spans)
                } else {
                    quote_html(&inline_html(&spans))
                }
            }),
            1,
        ),
        Part::List(items) => {
            let mut chosen = Vec::new();
            for (n, item) in items.iter().enumerate() {
                if let Some((spans, _)) = chosen_spans(&item.inline.spans, range(at + n)) {
                    chosen.push(HtmlItem {
                        marker: &item.marker,
                        depth: item.depth,
                        html: inline_html(&spans),
                    });
                }
            }
            let piece = match chosen.as_slice() {
                [] => None,
                [one] if lone => Some(one.html.clone()),
                _ => Some(list_html(&chosen)),
            };
            (piece, items.len())
        }
        Part::Code { text, .. } => {
            let piece = range(at).map(|range| {
                let slice = text.get(range.clone()).unwrap_or_default();
                if lone && range.end - range.start < text.len() {
                    format!("<code>{}</code>", escape(slice))
                } else {
                    code_html(slice)
                }
            });
            (piece, 1)
        }
        Part::Table { header, rows } => table_piece(header, rows, ranges, at, lone),
        Part::Rule => (None, 0),
    }
}

fn table_piece(
    header: &[Vec<Span>],
    rows: &[Vec<Vec<Span>>],
    ranges: &[Option<Range<usize>>],
    at: usize,
    lone: bool,
) -> (Option<String>, usize) {
    let used = header.len() + rows.iter().map(Vec::len).sum::<usize>();
    let cell = |n: usize, spans: &[Span]| {
        ranges
            .get(n)
            .and_then(Option::as_ref)
            .map(|range| inline_html(&slice_spans(spans, range)))
    };
    let mut n = at;
    let head: Vec<Option<String>> = header
        .iter()
        .map(|spans| {
            n += 1;
            cell(n - 1, spans)
        })
        .collect();
    let body: Vec<Vec<Option<String>>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|spans| {
                    n += 1;
                    cell(n - 1, spans)
                })
                .collect()
        })
        .collect();
    let every = head.iter().chain(body.iter().flatten());
    let chosen: Vec<&String> = every.flatten().collect();
    if chosen.is_empty() {
        return (None, used);
    }
    if lone {
        return (chosen.first().map(|html| (*html).clone()), used);
    }
    let filled = |cells: &[Option<String>]| -> Vec<String> {
        cells
            .iter()
            .map(|cell| cell.clone().unwrap_or_default())
            .collect()
    };
    let header_html = if head.iter().any(Option::is_some) {
        filled(&head)
    } else {
        Vec::new()
    };
    let rows_html: Vec<Vec<String>> = body
        .iter()
        .filter(|row| row.iter().any(Option::is_some))
        .map(|row| filled(row))
        .collect();
    (Some(table_html(&header_html, &rows_html)), used)
}

#[cfg(test)]
#[path = "rich_selection_tests.rs"]
mod tests;
