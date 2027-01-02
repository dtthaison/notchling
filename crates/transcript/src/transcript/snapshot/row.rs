use super::{
    carry_earlier, snapshot_bytes, LineKind, PendingQuestion, Snapshot, SnapshotParser,
    SHOWN_LINES, SNAPSHOT_PARSERS,
};
use crate::transcript::limits;
use crate::transcript::tail::{Cursors, LineParser, LONG_LINE_SCAN, MAX_LINE_BYTES, TAIL_BYTES};
use std::ops::Range;
use std::sync::{Arc, OnceLock};

pub const HEAD_CHARS: usize = 300;
pub const PARAGRAPH_CHARS: usize = 400;
const GAP: &str = "\n\n";
const ROWS: usize = 20_000;

#[derive(Default)]
pub struct RowParser {
    parser: SnapshotParser,
    between: usize,
}

impl LineParser for RowParser {
    fn consume(&mut self, line: &[u8]) {
        self.parser.consume(line);
        self.keep_the_last_words();
    }
}

impl RowParser {
    fn keep_the_last_words(&mut self) {
        let messages = &mut self.parser.messages;
        let last = messages.len().saturating_sub(1);
        let reply = messages
            .iter()
            .rposition(|(kind, _)| *kind == LineKind::Assistant);
        match reply {
            Some(reply) if reply < last => {
                let passed = last - reply - 1;
                self.between = if reply == 0 {
                    self.between + passed
                } else {
                    passed
                };
                messages.drain(reply + 1..last);
                messages.drain(..reply);
            }
            _ => {
                messages.drain(..last);
                self.between = 0;
            }
        }
        if let Some((LineKind::User, text)) = messages.last_mut() {
            cut(text);
        }
        if let Some(prompt) = &mut self.parser.last_prompt {
            cut(prompt);
        }
    }

    pub fn row(&self) -> Snapshot {
        let mut row = self.parser.snapshot();
        let reply = row
            .lines
            .iter()
            .rposition(|line| line.kind == LineKind::Assistant);
        if let Some(reply) = reply {
            let after = row.lines.len() - 1 - reply + self.between;
            if after >= SHOWN_LINES {
                row.lines.remove(reply);
            }
        }
        for line in &mut row.lines {
            if line.kind == LineKind::Assistant {
                shorten(&mut line.text);
            } else {
                cut(&mut line.text);
            }
            line.text.shrink_to_fit();
        }
        row.brief = true;
        row
    }
}

fn end_of(text: &str, chars: usize) -> usize {
    let after = text.char_indices().nth(chars);
    after.map_or(text.len(), |(end, _)| end)
}

fn cut(text: &mut String) {
    let end = end_of(text, HEAD_CHARS);
    if end < text.len() {
        text.truncate(end);
        text.shrink_to_fit();
    }
}

fn last_paragraph(text: &str) -> Range<usize> {
    let mut end = text.len();
    for paragraph in text.rsplit(GAP) {
        let start = end - paragraph.len();
        if !paragraph.trim().is_empty() {
            return start..start + end_of(paragraph, PARAGRAPH_CHARS);
        }
        end = start.saturating_sub(GAP.len());
    }
    0..end_of(text, PARAGRAPH_CHARS)
}

fn shorten(text: &mut String) {
    if text.chars().count() <= HEAD_CHARS + PARAGRAPH_CHARS {
        return;
    }
    let (head, last) = (end_of(text, HEAD_CHARS), last_paragraph(text));
    text.truncate(last.end);
    if last.start > head + GAP.len() {
        text.replace_range(head..last.start, GAP);
    }
}

fn question_bytes(question: &PendingQuestion) -> usize {
    let list = |texts: &[String]| texts.iter().map(|t| t.len() + 24).sum::<usize>();
    let items = question.items.iter().map(|item| {
        item.header.len() + item.question.len() + list(&item.options) + list(&item.details)
    });
    question.tool_use_id.len() + items.sum::<usize>()
}

fn row_bytes(row: &Arc<Snapshot>) -> usize {
    snapshot_bytes(row) + row.question.as_ref().map_or(0, question_bytes)
}

fn rows() -> &'static Cursors<RowParser, Arc<Snapshot>> {
    static ROWS_READ: OnceLock<Cursors<RowParser, Arc<Snapshot>>> = OnceLock::new();
    ROWS_READ.get_or_init(|| {
        Cursors::new(TAIL_BYTES, SNAPSHOT_PARSERS, |parser: &RowParser| {
            Arc::new(parser.row())
        })
        .skipping_lines_over(MAX_LINE_BYTES, LONG_LINE_SCAN)
        .keeping_outputs(ROWS)
        .weighing(limits::current().row_bytes, row_bytes)
    })
}

pub(crate) fn held() -> (usize, usize) {
    rows().held()
}

pub fn row(path: &str) -> Arc<Snapshot> {
    let own = rows().read(path).unwrap_or_default();
    if !own.lines.is_empty() {
        return own;
    }
    let mut row = Arc::unwrap_or_clone(own);
    carry_earlier(path, &mut row, |earlier| {
        rows()
            .read(earlier)
            .map(Arc::unwrap_or_clone)
            .unwrap_or_default()
    });
    row.brief = true;
    Arc::new(row)
}

#[cfg(test)]
#[path = "row_tests.rs"]
mod tests;
