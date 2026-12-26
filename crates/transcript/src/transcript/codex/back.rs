use std::io::{self, Read, Seek, SeekFrom};

pub(super) const CAP: u64 = 64 * 1024 * 1024;
const FIRST: usize = 64 * 1024;
const HEAD: usize = 64 * 1024;
const MOST: usize = 1024 * 1024 - HEAD;

pub(super) struct Line<'a> {
    pub at: u64,
    pub head: &'a [u8],
    pub whole: bool,
}

impl<'a> Line<'a> {
    fn of(at: u64, text: &'a [u8], ended: bool) -> Line<'a> {
        Line {
            at,
            head: &text[..text.len().min(HEAD)],
            whole: ended && text.len() <= HEAD,
        }
    }
}

pub(super) fn lines<R: Read + Seek>(
    file: &mut R,
    from: u64,
    to: u64,
    cap: u64,
    mut each: impl FnMut(Line<'_>) -> bool,
) -> io::Result<u64> {
    let floor = from.max(to.saturating_sub(cap));
    let mut newest = None;
    let mut buffer: Vec<u8> = Vec::new();
    let mut kept: Vec<u8> = Vec::new();
    let mut ended = true;
    let mut step = FIRST;
    let mut hi = to;
    while hi > floor {
        let size = usize::try_from(hi - floor).map_or(step, |left| left.min(step));
        let lo = hi - size as u64;
        buffer.clear();
        buffer.resize(size, 0);
        file.seek(SeekFrom::Start(lo))?;
        file.read_exact(&mut buffer)?;
        buffer.append(&mut kept);
        let mut end = buffer.len();
        let mut before = size;
        while let Some(i) = buffer[..before].iter().rposition(|&b| b == b'\n') {
            let start = i + 1;
            let at = lo + start as u64;
            let first = *newest.get_or_insert(at);
            if start < end && !each(Line::of(at, &buffer[start..end], ended)) {
                return Ok(first);
            }
            end = i;
            before = i;
            ended = true;
        }
        if lo == from && end > 0 {
            each(Line::of(lo, &buffer[..end], ended));
        }
        ended &= end <= HEAD;
        kept.extend_from_slice(&buffer[..end.min(HEAD)]);
        hi = lo;
        step = (step * 4).min(MOST);
    }
    Ok(newest.unwrap_or(from))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Own<'a> {
    pub record: Option<&'a [u8]>,
    pub payload: Option<&'a [u8]>,
}

pub(super) fn own(line: &[u8]) -> Own<'_> {
    let mut own = Own::default();
    let mut key: Option<&[u8]> = None;
    let mut depth = 0usize;
    let mut inside = false;
    let mut at = 0usize;
    while at < line.len() && (own.record.is_none() || own.payload.is_none()) {
        match line[at] {
            b'"' => {
                let Some(text) = string(&line[at + 1..]) else {
                    break;
                };
                at += text.len() + 2;
                let next = line[at..].iter().find(|b| !b.is_ascii_whitespace());
                if next == Some(&b':') {
                    key = Some(text);
                } else if key.take() == Some(b"type") {
                    match depth {
                        1 => own.record = Some(text),
                        2 if inside => own.payload = Some(text),
                        _ => {}
                    }
                }
                continue;
            }
            open @ (b'{' | b'[') => {
                if depth == 1 {
                    inside = open == b'{' && key == Some(b"payload");
                }
                depth += 1;
                key = None;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                key = None;
            }
            _ => {}
        }
        at += 1;
    }
    own
}

fn string(rest: &[u8]) -> Option<&[u8]> {
    let mut at = 0;
    while at < rest.len() {
        match rest[at] {
            b'"' => return Some(&rest[..at]),
            b'\\' => at += 2,
            _ => at += 1,
        }
    }
    None
}
