use super::open;
use super::same_start::{words_before, ReadSoFar, LAST_WORDS};
use super::scan::{scan_lines, Line};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

pub const TAIL_BYTES: u64 = 2_000_000;
pub const CHAT_TAIL_BYTES: u64 = 4_000_000;
pub const MAX_LINE_BYTES: usize = 100_000;
pub const LONG_LINE_SCAN: u64 = 64_000_000;

type Floor = Box<dyn Fn(&str) -> u64 + Send + Sync>;

pub static PARSED_BYTES: AtomicU64 = AtomicU64::new(0);

pub static RAW_BYTES: AtomicU64 = AtomicU64::new(0);

static CHAT_TAIL: AtomicU64 = AtomicU64::new(CHAT_TAIL_BYTES);

pub fn chat_tail_bytes() -> u64 {
    CHAT_TAIL.load(Ordering::Relaxed)
}

pub fn set_chat_tail_bytes(bytes: u64) {
    CHAT_TAIL.store(bytes, Ordering::Relaxed);
}

pub fn read_chunk(
    path: &str,
    start: u64,
    end: u64,
    skip_first_line: bool,
) -> io::Result<(Vec<Vec<u8>>, u64)> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut data = Vec::new();
    file.take(end.saturating_sub(start))
        .read_to_end(&mut data)?;
    let Some(last) = data.iter().rposition(|&b| b == b'\n') else {
        return Ok((Vec::new(), 0));
    };
    let mut from = 0;
    if skip_first_line {
        if let Some(first) = data.iter().position(|&b| b == b'\n') {
            from = first + 1;
        }
    }
    let lines = if from <= last {
        data[from..last]
            .split(|&b| b == b'\n')
            .filter(|l| !l.is_empty())
            .map(<[u8]>::to_vec)
            .collect()
    } else {
        Vec::new()
    };
    Ok((lines, last as u64 + 1))
}

pub fn read_lines(path: &str, max_bytes: u64) -> io::Result<Vec<String>> {
    let mut file = File::open(path)?;
    let size = file.seek(SeekFrom::End(0))?;
    let start = size.saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start))?;
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;
    let mut lines: Vec<String> = data
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| String::from_utf8_lossy(l).into_owned())
        .collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    Ok(lines)
}

pub fn tail_start(path: &str, size: u64, budget: u64, scan_limit: u64) -> io::Result<u64> {
    tail_start_with(path, size, budget, scan_limit, MAX_LINE_BYTES)
}

pub fn tail_start_with(
    path: &str,
    size: u64,
    budget: u64,
    scan_limit: u64,
    max_line: usize,
) -> io::Result<u64> {
    tail_scan(path, size, budget, scan_limit, max_line).map(|(start, _)| start)
}

const LOOK_BLOCK: u64 = 1 << 20;

pub fn tail_scan(
    path: &str,
    size: u64,
    budget: u64,
    scan_limit: u64,
    max_line: usize,
) -> io::Result<(u64, u64)> {
    if size <= budget {
        return Ok((0, 0));
    }
    let after = |line_end: u64| if line_end >= size { size } else { line_end + 1 };
    let block = budget.clamp(1 << 16, LOOK_BLOCK);
    let mut file = File::open(path)?;
    let floor = size.saturating_sub(scan_limit);
    let mut kept = 0u64;
    let mut line_end = size;
    let mut pos = size;
    let mut buf = vec![0u8; block as usize];
    while pos > floor {
        let from = pos.saturating_sub(block).max(floor);
        let len = (pos - from) as usize;
        file.seek(SeekFrom::Start(from))?;
        file.read_exact(&mut buf[..len])?;
        let mut rest = &buf[..len];
        while let Some(i) = rest.iter().rposition(|&b| b == b'\n') {
            rest = &rest[..i];
            let newline = from + i as u64;
            let length = line_end - (newline + 1);
            if length > 0 && length <= max_line as u64 {
                kept += length + 1;
                if kept > budget {
                    return Ok((after(line_end), size - from));
                }
            }
            line_end = newline;
        }
        pos = from;
    }
    let looked = size - pos;
    if pos > 0 {
        return Ok((after(line_end), looked));
    }
    if line_end > max_line as u64 || kept + line_end < budget {
        Ok((0, looked))
    } else {
        Ok((after(line_end), looked))
    }
}

fn region_fits(
    path: &str,
    from: u64,
    to: u64,
    budget: u64,
    max_line: usize,
) -> io::Result<(bool, u64)> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(from))?;
    let mut buf = vec![0u8; (to - from).min(LOOK_BLOCK) as usize];
    let mut kept = 0u64;
    let mut line = 0u64;
    let mut pos = from;
    let count = |length: u64, kept: &mut u64| {
        if length > 0 && length <= max_line as u64 {
            *kept += length + 1;
        }
    };
    while pos < to {
        let want = (to - pos).min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..want])?;
        pos += want as u64;
        let mut rest = &buf[..want];
        while let Some(i) = rest.iter().position(|&b| b == b'\n') {
            count(line + i as u64, &mut kept);
            line = 0;
            rest = &rest[i + 1..];
        }
        line += rest.len() as u64;
        if kept > budget {
            return Ok((false, pos - from));
        }
    }
    count(line, &mut kept);
    Ok((kept <= budget, to - from))
}

#[derive(Debug, Clone, Copy)]
pub struct Spot<'a> {
    pub path: &'a str,
    pub at: u64,
}

pub trait LineParser: Default {
    fn consume(&mut self, line: &[u8]);

    fn consume_oversized(&mut self, _head: &[u8], _len: u64, _spot: Option<Spot<'_>>) {}
}

#[derive(Clone, Copy)]
struct Span {
    inode: u64,
    start: u64,
    cut: bool,
    offset: u64,
    budget: u64,
    floor: u64,
    used: u64,
    last_words: Option<u64>,
}

impl Span {
    fn too_long_to_parse_again(&self, size: u64) -> bool {
        size.saturating_sub(self.start) > self.budget.saturating_mul(TAILS_PARSED_AGAIN)
    }

    fn read_so_far(&self) -> Option<ReadSoFar> {
        Some(ReadSoFar {
            inode: self.inode,
            line_start: if self.cut { 0 } else { self.start },
            offset: self.offset,
            last_words: self.last_words?,
        })
    }
}

struct Cursor<P, O> {
    span: Span,
    modified: SystemTime,
    size: u64,
    parser: Option<P>,
    output: O,
    weight: usize,
}

struct State<P, O> {
    cursors: HashMap<String, Cursor<P, O>>,
    dropped: HashMap<String, Span>,
    clock: u64,
}

struct Unread {
    partly: bool,
}

pub struct Cursors<P: LineParser, O: Clone> {
    tail_bytes: u64,
    follows_chat: bool,
    limit: usize,
    outputs: usize,
    long_line_scan: u64,
    line_cap: Option<usize>,
    floor: Option<Floor>,
    render: Render<P, O>,
    take_back: Option<TakeBack<P, O>>,
    state: Mutex<State<P, O>>,
    parsed: AtomicU64,
    read: AtomicU64,
    output_bytes: usize,
    weigh: Option<Weigh<O>>,
    held_tails: Option<u64>,
    goes_elsewhere: bool,
}

pub fn tail_weight(size: u64, budget: u64) -> u64 {
    size.min(budget)
}

type Weigh<O> = Box<dyn Fn(&O) -> usize + Send + Sync>;

type Render<P, O> = Box<dyn Fn(&mut P) -> O + Send + Sync>;

type TakeBack<P, O> = Box<dyn Fn(&mut P, O) + Send + Sync>;

const TAILS_PARSED_AGAIN: u64 = 8;

const SPANS_REMEMBERED: usize = 2_000;

#[cfg(unix)]
pub(crate) fn inode_of(meta: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(not(unix))]
pub(crate) fn inode_of(_meta: &fs::Metadata) -> u64 {
    0
}

pub(crate) fn tail_window(
    path: &str,
    size: u64,
    budget: u64,
    scan_limit: u64,
    line_cap: usize,
) -> (u64, bool, u64) {
    if scan_limit > 0 {
        if let Ok((start, looked)) = tail_scan(path, size, budget, scan_limit, line_cap) {
            return (start, false, looked);
        }
    }
    let start = size.saturating_sub(budget);
    (start, start > 0, 0)
}

pub(crate) fn region_fits_budget(
    path: &str,
    offset: u64,
    size: u64,
    budget: u64,
    scan_limit: u64,
    line_cap: usize,
) -> (bool, u64) {
    if scan_limit == 0 || size.saturating_sub(offset) > scan_limit {
        return (false, 0);
    }
    region_fits(path, offset, size, budget, line_cap).unwrap_or((false, 0))
}

impl<P: LineParser, O: Clone> Cursors<P, O> {
    pub fn new(
        tail_bytes: u64,
        limit: usize,
        render: impl Fn(&P) -> O + Send + Sync + 'static,
    ) -> Self {
        Self::rendering(tail_bytes, limit, Box::new(move |p| render(p)))
    }

    pub fn handing_over(
        tail_bytes: u64,
        limit: usize,
        hand_over: impl Fn(&mut P) -> O + Send + Sync + 'static,
        take_back: impl Fn(&mut P, O) + Send + Sync + 'static,
    ) -> Self {
        let mut cursors = Self::rendering(tail_bytes, limit, Box::new(hand_over));
        cursors.take_back = Some(Box::new(take_back));
        cursors
    }

    fn rendering(tail_bytes: u64, limit: usize, render: Render<P, O>) -> Self {
        Cursors {
            tail_bytes,
            follows_chat: false,
            limit,
            outputs: limit,
            long_line_scan: 0,
            line_cap: None,
            floor: None,
            render,
            take_back: None,
            state: Mutex::new(State {
                cursors: HashMap::new(),
                dropped: HashMap::new(),
                clock: 0,
            }),
            parsed: AtomicU64::new(0),
            read: AtomicU64::new(0),
            output_bytes: usize::MAX,
            weigh: None,
            held_tails: None,
            goes_elsewhere: false,
        }
    }

    pub fn going_elsewhere(mut self) -> Self {
        self.goes_elsewhere = true;
        self
    }

    pub fn holding_tails(mut self, tails: u64) -> Self {
        self.held_tails = Some(tails.max(1));
        self
    }

    pub fn parsed_bytes(&self) -> u64 {
        self.parsed.load(Ordering::Relaxed)
    }

    pub fn read_bytes(&self) -> u64 {
        self.read.load(Ordering::Relaxed)
    }

    fn count_read(&self, bytes: u64) {
        self.read.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn weighing(
        mut self,
        output_bytes: usize,
        weigh: impl Fn(&O) -> usize + Send + Sync + 'static,
    ) -> Self {
        self.output_bytes = output_bytes;
        self.weigh = Some(Box::new(weigh));
        self
    }

    pub fn keeping_outputs(mut self, outputs: usize) -> Self {
        self.outputs = outputs.max(self.limit);
        self
    }

    fn count_parsed(&self, bytes: u64) {
        self.parsed.fetch_add(bytes, Ordering::Relaxed);
        PARSED_BYTES.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn chat(limit: usize, render: impl Fn(&P) -> O + Send + Sync + 'static) -> Self {
        Cursors::new(CHAT_TAIL_BYTES, limit, render).following_chat()
    }

    pub fn chat_handing_over(
        limit: usize,
        hand_over: impl Fn(&mut P) -> O + Send + Sync + 'static,
        take_back: impl Fn(&mut P, O) + Send + Sync + 'static,
    ) -> Self {
        Cursors::handing_over(CHAT_TAIL_BYTES, limit, hand_over, take_back).following_chat()
    }

    fn following_chat(mut self) -> Self {
        self.follows_chat = true;
        self
    }

    fn budget(&self) -> u64 {
        if self.follows_chat {
            chat_tail_bytes()
        } else {
            self.tail_bytes
        }
    }

    pub fn long_lines_free(mut self, scan_limit: u64) -> Self {
        self.long_line_scan = scan_limit;
        self
    }

    pub fn floor(mut self, floor: impl Fn(&str) -> u64 + Send + Sync + 'static) -> Self {
        self.floor = Some(Box::new(floor));
        self
    }

    pub fn skipping_lines_over(mut self, max_line: usize, scan_limit: u64) -> Self {
        self.line_cap = Some(max_line);
        self.long_line_scan = scan_limit;
        self
    }

    fn fits_the_budget(&self, path: &str, size: u64, offset: u64, budget: u64) -> bool {
        let cap = self.line_cap.unwrap_or(MAX_LINE_BYTES);
        let (fits, looked) =
            region_fits_budget(path, offset, size, budget, self.long_line_scan, cap);
        self.count_read(looked);
        fits
    }

    fn feed(
        &self,
        parser: &mut P,
        path: &str,
        start: u64,
        end: u64,
        cut: bool,
    ) -> Result<u64, Unread> {
        self.count_read(end.saturating_sub(start));
        let cap = self.line_cap.unwrap_or(usize::MAX);
        let mut partly = false;
        let done = scan_lines(path, start, end, cut, cap, |line| {
            partly = true;
            match line {
                Line::Whole(line) => parser.consume(line),
                Line::Oversized { head, len, at } => {
                    parser.consume_oversized(head, len, Some(Spot { path, at }))
                }
            }
        })
        .map_err(|_| Unread { partly })?;
        self.count_parsed(done.parsed);
        Ok(done.span)
    }

    pub fn held(&self) -> (usize, usize) {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = state.cursors.values().map(|c| c.weight).sum();
        (state.cursors.len(), bytes)
    }

    fn weight(&self, output: &O) -> usize {
        self.weigh.as_ref().map_or(0, |weigh| weigh(output))
    }

    fn follows_on(&self, span: &Span, path: &str, size: u64) -> bool {
        span.offset <= size
            && (size - span.offset <= span.budget
                || self.fits_the_budget(path, size, span.offset, span.budget))
    }

    fn tail_of(&self, path: &str, size: u64, budget: u64, floor: u64) -> (u64, bool) {
        let cap = self.line_cap.unwrap_or(MAX_LINE_BYTES);
        let (start, cut, looked) = tail_window(path, size, budget, self.long_line_scan, cap);
        self.count_read(looked);
        if start < floor {
            (floor, false)
        } else {
            (start, cut)
        }
    }

    pub fn is_current(&self, path: &str) -> bool {
        let Ok(meta) = fs::metadata(path) else {
            return false;
        };
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.cursors.get(path).is_some_and(|c| {
            let now = (inode_of(&meta), meta.len(), meta.modified().ok());
            (c.span.inode, c.size, Some(c.modified)) == now
        })
    }

    pub fn goes_on_in(&self, from: &str, to: &str) {
        let lock = || self.state.lock().unwrap_or_else(|e| e.into_inner());
        let known = {
            let state = lock();
            let held = state.cursors.get(from).map(|c| c.span);
            held.or_else(|| state.dropped.get(from).copied())
        };
        let Some(span) = known else {
            return;
        };
        let goes_on = span.read_so_far().and_then(|read| read.begins(from, to));
        let mut state = lock();
        state.cursors.remove(to);
        state.dropped.remove(to);
        if let Some(inode) = goes_on {
            state.dropped.insert(to.to_owned(), Span { inode, ..span });
        }
    }

    fn last_words(&self, path: &str, offset: u64) -> Option<u64> {
        if !self.goes_elsewhere {
            return None;
        }
        self.count_read(offset.min(LAST_WORDS));
        words_before(path, offset)
    }

    pub fn read(&self, path: &str) -> Option<O> {
        let Ok(meta) = fs::metadata(path) else {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.cursors.remove(path);
            state.dropped.remove(path);
            return None;
        };
        let modified = meta.modified().ok()?;
        let size = meta.len();
        let inode = inode_of(&meta);
        let budget = self.budget();
        let floor = self.floor.as_ref().map_or(0, |f| f(path));

        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let state = &mut *guard;
        state.clock += 1;
        let clock = state.clock;

        let same = |s: &Span| s.budget == budget && s.floor == floor && s.inode == inode;
        if let Some(c) = state.cursors.get_mut(path) {
            if same(&c.span) && c.modified == modified && c.size == size && c.span.offset <= size {
                c.span.used = clock;
                return Some(c.output.clone());
            }
        }

        let reusable = state.cursors.get(path).is_some_and(|c| {
            same(&c.span) && c.parser.is_some() && self.follows_on(&c.span, path, size)
        });
        if reusable {
            if let Some((key, cursor)) = state.cursors.remove_entry(path) {
                let cursor = self.grown(cursor, path, modified, size, clock);
                let output = cursor.as_ref().map(|c| c.output.clone());
                state.cursors.extend(cursor.map(|c| (key, c)));
                self.make_room(state, path);
                return output;
            }
        }

        let last = state.cursors.get(path).map(|c| c.span);
        let again = last
            .or_else(|| state.dropped.get(path).copied())
            .filter(|span| {
                self.take_back.is_some()
                    && same(span)
                    && !span.too_long_to_parse_again(size)
                    && self.follows_on(span, path, size)
            });
        let (start, cut) = match again {
            Some(span) => (span.start, span.cut),
            None => self.tail_of(path, size, budget, floor),
        };
        let mut parser = P::default();
        let Ok(consumed) = self.feed(&mut parser, path, start, size, cut) else {
            return state.cursors.get(path).map(|c| c.output.clone());
        };
        let output = (self.render)(&mut parser);
        state.dropped.remove(path);
        state.cursors.insert(
            path.to_string(),
            Cursor {
                span: Span {
                    inode,
                    start,
                    cut,
                    offset: start + consumed,
                    budget,
                    floor,
                    used: clock,
                    last_words: self.last_words(path, start + consumed),
                },
                modified,
                size,
                parser: Some(parser),
                weight: self.weight(&output),
                output: output.clone(),
            },
        );
        self.make_room(state, path);
        Some(output)
    }

    fn grown(
        &self,
        cursor: Cursor<P, O>,
        path: &str,
        modified: SystemTime,
        size: u64,
        clock: u64,
    ) -> Option<Cursor<P, O>> {
        let mut parser = cursor.parser?;
        let mut span = cursor.span;
        span.used = clock;
        if let Some(take_back) = &self.take_back {
            take_back(&mut parser, cursor.output);
        }
        let fed = if size > span.offset {
            self.feed(&mut parser, path, span.offset, size, false)
        } else {
            Ok(0)
        };
        let output = (self.render)(&mut parser);
        let weight = self.weight(&output);
        let (parser, modified, size) = match fed {
            Ok(consumed) => {
                span.offset += consumed;
                if consumed > 0 {
                    span.last_words = self.last_words(path, span.offset);
                }
                (Some(parser), modified, size)
            }
            Err(unread) => {
                let whole = (!unread.partly).then_some(parser);
                (whole, cursor.modified, cursor.size)
            }
        };
        Some(Cursor {
            span,
            modified,
            size,
            parser,
            output,
            weight,
        })
    }

    fn drop_oldest(&self, state: &mut State<P, O>, keep: &str) -> Option<Cursor<P, O>> {
        self.drop_oldest_but(state, keep, None)
    }

    fn drop_oldest_but(
        &self,
        state: &mut State<P, O>,
        keep: &str,
        beside: Option<&str>,
    ) -> Option<Cursor<P, O>> {
        let comes_back = self.take_back.is_some();
        let too_long = |c: &Cursor<P, O>| comes_back && c.span.too_long_to_parse_again(c.size);
        let mut latest: Vec<u64> = state
            .cursors
            .values()
            .filter(|c| too_long(c))
            .map(|c| c.span.used)
            .collect();
        latest.sort_unstable_by(|a, b| b.cmp(a));
        let slots = self.held_tails.map_or(self.outputs, |tails| tails as usize);
        let few = (slots / 4).max(1);
        let since = latest.get(few - 1).copied().unwrap_or(0);
        let others = state
            .cursors
            .iter()
            .filter(|(k, _)| k.as_str() != keep && Some(k.as_str()) != beside && !open::is_open(k));
        let oldest = others
            .min_by_key(|(_, c)| {
                let stays = too_long(c) && c.span.used >= since;
                (stays, c.span.used)
            })
            .map(|(k, _)| k.clone())?;
        let removed = state.cursors.remove(&oldest)?;
        if comes_back {
            state.dropped.insert(oldest, removed.span);
        }
        if state.dropped.len() > SPANS_REMEMBERED {
            let first = state.dropped.iter().min_by_key(|(_, s)| s.used);
            if let Some(first) = first.map(|(k, _)| k.clone()) {
                state.dropped.remove(&first);
            }
        }
        Some(removed)
    }

    fn make_room(&self, state: &mut State<P, O>, keep: &str) {
        loop {
            let parsers = || state.cursors.iter().filter(|(_, c)| c.parser.is_some());
            if self.outputs <= self.limit || parsers().count() <= self.limit {
                break;
            }
            let victim = parsers()
                .filter(|(k, _)| k.as_str() != keep && !open::is_open(k))
                .min_by_key(|(_, c)| (c.modified, c.span.used))
                .map(|(k, _)| k.clone());
            let Some(c) = victim.and_then(|k| state.cursors.get_mut(&k)) else {
                break;
            };
            c.parser = None;
        }
        if let Some(tails) = self.held_tails {
            let cap = tails.saturating_mul(self.budget());
            let weight = |c: &Cursor<P, O>| match c.parser {
                Some(_) => tail_weight(c.size, c.span.budget),
                None => c.weight as u64,
            };
            let mut held: u64 = state.cursors.values().map(weight).sum();
            while held > cap {
                let Some(removed) = self.drop_oldest(state, keep) else {
                    break;
                };
                held = held.saturating_sub(weight(&removed));
            }
        }
        let mut bytes: usize = state.cursors.values().map(|c| c.weight).sum();
        let beside = state
            .cursors
            .iter()
            .filter(|(k, _)| k.as_str() != keep)
            .max_by_key(|(_, c)| c.span.used)
            .map(|(k, _)| k.clone());
        while bytes > self.output_bytes {
            let Some(removed) = self.drop_oldest_but(state, keep, beside.as_deref()) else {
                break;
            };
            bytes = bytes.saturating_sub(removed.weight);
        }
        while state.cursors.len() > self.outputs {
            if self.drop_oldest(state, keep).is_none() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_chunk_holds_back_a_half_line() {
        let dir = std::env::temp_dir().join(format!("tail-unit-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("a.jsonl");
        fs::write(&path, "one\ntwo\nthr").expect("write");
        let p = path.to_string_lossy().into_owned();
        let (lines, consumed) = read_chunk(&p, 0, 11, false).expect("chunk");
        assert_eq!(lines, vec![b"one".to_vec(), b"two".to_vec()]);
        assert_eq!(consumed, 8);
        let lines = read_lines(&p, 6).expect("lines");
        assert_eq!(
            lines,
            vec!["thr".to_string()],
            "the cut line is dropped, the unfinished last line is kept"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn long_lines_do_not_use_the_tail_budget() {
        let dir = std::env::temp_dir().join(format!("tail-long-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("a.jsonl");
        let big = "x".repeat(MAX_LINE_BYTES + 1);
        let text = format!("old\nprompt\n{big}\n{big}\n{big}\nanswer\n");
        fs::write(&path, &text).expect("write");
        let p = path.to_string_lossy().into_owned();
        let size = text.len() as u64;
        let start = |budget| tail_start(&p, size, budget, u64::MAX).expect("start");
        assert_eq!(start(18), 0, "old, prompt and answer fit");
        assert_eq!(start(15), 4, "prompt and answer fit");
        assert_eq!(start(10), 11, "only the answer fits");
        assert_eq!(
            tail_start(&p, size, 18, 8).expect("start"),
            size - 7,
            "the scan stops at its limit"
        );

        #[derive(Default)]
        struct Collect(Vec<String>);
        impl LineParser for Collect {
            fn consume(&mut self, line: &[u8]) {
                if line.len() <= 10 {
                    self.0.push(String::from_utf8_lossy(line).into_owned());
                }
            }
        }
        let plain = Cursors::new(15, 4, |c: &Collect| c.0.clone());
        assert_eq!(plain.read(&p).expect("read"), vec!["answer"]);
        let free = Cursors::new(15, 4, |c: &Collect| c.0.clone()).long_lines_free(u64::MAX);
        assert_eq!(free.read(&p).expect("read"), vec!["prompt", "answer"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[derive(Default)]
    struct Lines(Vec<String>);

    impl LineParser for Lines {
        fn consume(&mut self, line: &[u8]) {
            self.0.push(String::from_utf8_lossy(line).into_owned());
        }
    }

    #[test]
    fn a_floor_keeps_a_read_from_starting_before_it() {
        let dir = std::env::temp_dir().join(format!("tail-floor-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("a.jsonl");
        fs::write(&path, "aa\nbb\ncc\ndd\n").expect("write");
        let p = path.to_string_lossy().into_owned();
        let floored = Cursors::new(1_000, 4, |c: &Lines| c.0.clone()).floor(|_| 6);
        assert_eq!(floored.read(&p).expect("read"), vec!["cc", "dd"]);
        let small = Cursors::new(5, 4, |c: &Lines| c.0.clone()).floor(|_| 3);
        assert_eq!(
            small.read(&p).expect("read"),
            vec!["dd"],
            "a window already past the floor is left alone"
        );
        let past = Cursors::new(1_000, 4, |c: &Lines| c.0.clone()).floor(|_| 12);
        assert_eq!(past.read(&p).expect("read"), Vec::<String>::new());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cursor_made_under_another_floor_is_made_again() {
        use std::sync::atomic::AtomicU64;
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("tail-floor-moves-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("a.jsonl");
        fs::write(&path, "aa\nbb\ncc\n").expect("write");
        let p = path.to_string_lossy().into_owned();
        let floor = Arc::new(AtomicU64::new(3));
        let seen = Arc::clone(&floor);
        let cursors = Cursors::new(1_000, 4, |c: &Lines| c.0.clone())
            .floor(move |_| seen.load(Ordering::SeqCst));
        assert_eq!(cursors.read(&p).expect("read"), vec!["bb", "cc"]);
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("open");
        std::io::Write::write_all(&mut file, b"dd\n").expect("append");
        assert_eq!(
            cursors.read(&p).expect("read"),
            vec!["bb", "cc", "dd"],
            "the same floor reads on from where it stopped"
        );
        floor.store(6, Ordering::SeqCst);
        std::io::Write::write_all(&mut file, b"ee\n").expect("append");
        assert_eq!(
            cursors.read(&p).expect("read"),
            vec!["cc", "dd", "ee"],
            "a new floor starts the read again"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_read_is_tried_again_on_the_next_tick() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("tail-failed-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("a.jsonl");
        fs::write(&path, "aa\n").expect("write");
        let p = path.to_string_lossy().into_owned();
        let cursors = Cursors::new(1_000, 4, |c: &Lines| c.0.clone());
        assert_eq!(cursors.read(&p).expect("read"), vec!["aa"]);
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("open");
        std::io::Write::write_all(&mut file, b"bb\n").expect("append");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o200)).expect("lock");
        let failed = cursors.read(&p);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("unlock");
        assert_eq!(failed.expect("read"), vec!["aa"]);
        assert_eq!(
            cursors.read(&p).expect("read"),
            vec!["aa", "bb"],
            "the lines a failed read missed come on the next one"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn kept_outputs_are_bounded_by_bytes_and_gone_files_are_dropped() {
        let dir = std::env::temp_dir().join(format!("tail-weigh-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let weigh = |lines: &Vec<String>| lines.iter().map(String::len).sum::<usize>();
        let cursors = Cursors::new(1_000, 2, |c: &Lines| c.0.clone())
            .keeping_outputs(100)
            .weighing(250, weigh);
        let paths: Vec<String> = (0..10)
            .map(|n| {
                let path = dir.join(format!("{n}.jsonl"));
                fs::write(&path, format!("{}\n", "x".repeat(50))).expect("write");
                path.to_string_lossy().into_owned()
            })
            .collect();
        for p in &paths {
            assert!(cursors.read(p).is_some());
        }
        let (entries, bytes) = cursors.held();
        assert!(
            bytes <= 250,
            "kept outputs stay under the byte bound: {bytes}"
        );
        assert_eq!(entries, 5);

        fs::remove_file(&paths[9]).expect("remove");
        assert_eq!(cursors.read(&paths[9]), None);
        assert_eq!(cursors.held().0, 4, "a gone file's entry is dropped");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parsed_tails_past_their_byte_budget_are_dropped_oldest_first() {
        let dir = std::env::temp_dir().join(format!("tail-tails-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let cursors = Cursors::new(100, 50, |c: &Lines| c.0.len()).holding_tails(3);
        let paths: Vec<String> = (0..8)
            .map(|n| {
                let path = dir.join(format!("{n}.jsonl"));
                fs::write(&path, format!("{}\n", "y".repeat(99))).expect("write");
                path.to_string_lossy().into_owned()
            })
            .collect();
        for p in &paths {
            assert_eq!(cursors.read(p), Some(1));
            assert!(cursors.held().0 <= 3, "at most three full tails are held");
        }
        assert_eq!(cursors.held().0, 3);
        assert_eq!(tail_weight(40, 100), 40);
        assert_eq!(tail_weight(4_000, 100), 100);
        let _ = fs::remove_dir_all(&dir);
    }
}
