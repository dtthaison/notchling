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

struct Cursor<P, O> {
    inode: u64,
    offset: u64,
    modified: SystemTime,
    size: u64,
    parser: Option<P>,
    output: O,
    used: u64,
    budget: u64,
    floor: u64,
}

struct State<P, O> {
    cursors: HashMap<String, Cursor<P, O>>,
    clock: u64,
}

pub struct Cursors<P: LineParser, O: Clone> {
    tail_bytes: u64,
    follows_chat: bool,
    limit: usize,
    outputs: usize,
    long_line_scan: u64,
    line_cap: Option<usize>,
    floor: Option<Floor>,
    render: Box<dyn Fn(&P) -> O + Send + Sync>,
    state: Mutex<State<P, O>>,
    parsed: AtomicU64,
    read: AtomicU64,
    output_bytes: usize,
    weigh: Option<Weigh<O>>,
    held_tails: Option<u64>,
    parsers_by_use: bool,
}

pub fn tail_weight(size: u64, budget: u64) -> u64 {
    size.min(budget)
}

type Weigh<O> = Box<dyn Fn(&O) -> usize + Send + Sync>;

#[cfg(unix)]
fn inode_of(meta: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(not(unix))]
fn inode_of(_meta: &fs::Metadata) -> u64 {
    0
}

impl<P: LineParser, O: Clone> Cursors<P, O> {
    pub fn new(
        tail_bytes: u64,
        limit: usize,
        render: impl Fn(&P) -> O + Send + Sync + 'static,
    ) -> Self {
        Cursors {
            tail_bytes,
            follows_chat: false,
            limit,
            outputs: limit,
            long_line_scan: 0,
            line_cap: None,
            floor: None,
            render: Box::new(render),
            state: Mutex::new(State {
                cursors: HashMap::new(),
                clock: 0,
            }),
            parsed: AtomicU64::new(0),
            read: AtomicU64::new(0),
            output_bytes: usize::MAX,
            weigh: None,
            held_tails: None,
            parsers_by_use: false,
        }
    }

    pub fn dropping_parsers_by_use(mut self) -> Self {
        self.parsers_by_use = true;
        self
    }

    pub fn parsers(&self) -> usize {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let held = state.cursors.values().filter(|c| c.parser.is_some());
        held.count()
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
        let mut cursors = Cursors::new(CHAT_TAIL_BYTES, limit, render);
        cursors.follows_chat = true;
        cursors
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
        if self.long_line_scan == 0 || size - offset > self.long_line_scan {
            return false;
        }
        let cap = self.line_cap.unwrap_or(MAX_LINE_BYTES);
        match region_fits(path, offset, size, budget, cap) {
            Ok((fits, looked)) => {
                self.count_read(looked);
                fits
            }
            Err(_) => false,
        }
    }

    fn feed(&self, parser: &mut P, path: &str, start: u64, end: u64, cut: bool) -> io::Result<u64> {
        self.count_read(end.saturating_sub(start));
        let Some(cap) = self.line_cap else {
            let (lines, consumed) = read_chunk(path, start, end, cut)?;
            self.count_parsed(consumed);
            for line in &lines {
                parser.consume(line);
            }
            return Ok(consumed);
        };
        let done = scan_lines(path, start, end, cut, cap, |line| match line {
            Line::Whole(line) => parser.consume(line),
            Line::Oversized { head, len, at } => {
                parser.consume_oversized(head, len, Some(Spot { path, at }))
            }
        })?;
        self.count_parsed(done.parsed);
        Ok(done.span)
    }

    pub fn held(&self) -> (usize, usize) {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = self.weigh.as_ref().map_or(0, |weigh| {
            state.cursors.values().map(|c| weigh(&c.output)).sum()
        });
        (state.cursors.len(), bytes)
    }

    pub fn read(&self, path: &str) -> Option<O> {
        let Ok(meta) = fs::metadata(path) else {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .cursors
                .remove(path);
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

        let same = |c: &Cursor<P, O>| c.budget == budget && c.floor == floor && c.inode == inode;
        if let Some(c) = state.cursors.get_mut(path) {
            if same(c) && c.modified == modified && c.size == size && c.offset <= size {
                c.used = clock;
                return Some(c.output.clone());
            }
        }

        let reusable = state.cursors.get(path).is_some_and(|c| {
            same(c)
                && c.parser.is_some()
                && c.offset <= size
                && (size - c.offset <= budget || self.fits_the_budget(path, size, c.offset, budget))
        });

        if reusable {
            if let Some(cursor) = state.cursors.get_mut(path) {
                if let Some(parser) = cursor.parser.as_mut() {
                    let fed = if size > cursor.offset {
                        self.feed(parser, path, cursor.offset, size, false)
                            .map(|consumed| cursor.offset += consumed)
                            .is_ok()
                    } else {
                        true
                    };
                    if fed {
                        cursor.modified = modified;
                        cursor.size = size;
                    }
                    cursor.output = (self.render)(parser);
                    cursor.used = clock;
                    return Some(cursor.output.clone());
                }
            }
        }

        let aligned = (self.long_line_scan > 0)
            .then(|| {
                let cap = self.line_cap.unwrap_or(MAX_LINE_BYTES);
                let scanned = tail_scan(path, size, budget, self.long_line_scan, cap).ok();
                scanned.map(|(start, looked)| {
                    self.count_read(looked);
                    start
                })
            })
            .flatten();
        let (start, cut) = match aligned {
            Some(start) => (start, false),
            None => {
                let start = size.saturating_sub(budget);
                (start, start > 0)
            }
        };
        let (start, cut) = if start < floor {
            (floor, false)
        } else {
            (start, cut)
        };
        let mut parser = P::default();
        let consumed = self.feed(&mut parser, path, start, size, cut).ok()?;
        let output = (self.render)(&parser);
        state.cursors.insert(
            path.to_string(),
            Cursor {
                inode,
                offset: start + consumed,
                modified,
                size,
                parser: Some(parser),
                output: output.clone(),
                used: clock,
                budget,
                floor,
            },
        );
        self.make_room(state, path);
        Some(output)
    }

    fn make_room(&self, state: &mut State<P, O>, keep: &str) {
        let keeps_outputs = self.outputs > self.limit;
        loop {
            let parsers = state
                .cursors
                .values()
                .filter(|c| c.parser.is_some())
                .count();
            if parsers <= self.limit {
                break;
            }
            let others = state
                .cursors
                .iter()
                .filter(|(k, c)| k.as_str() != keep && c.parser.is_some());
            let victim = if keeps_outputs && !self.parsers_by_use {
                others.min_by_key(|(_, c)| (c.modified, c.used))
            } else {
                others.min_by_key(|(_, c)| (c.used, c.modified))
            };
            let Some(victim) = victim.map(|(k, _)| k.clone()) else {
                break;
            };
            if keeps_outputs {
                if let Some(c) = state.cursors.get_mut(&victim) {
                    c.parser = None;
                }
            } else {
                state.cursors.remove(&victim);
            }
        }
        if let Some(tails) = self.held_tails {
            let cap = tails.saturating_mul(self.budget());
            let weight = |c: &Cursor<P, O>| tail_weight(c.size, c.budget);
            let mut held: u64 = state.cursors.values().map(weight).sum();
            while held > cap {
                let oldest = state
                    .cursors
                    .iter()
                    .filter(|(k, _)| k.as_str() != keep)
                    .min_by_key(|(_, c)| c.used)
                    .map(|(k, _)| k.clone());
                let Some(removed) = oldest.and_then(|k| state.cursors.remove(&k)) else {
                    break;
                };
                held = held.saturating_sub(weight(&removed));
            }
        }
        if let Some(weigh) = self.weigh.as_ref() {
            let mut bytes: usize = state.cursors.values().map(|c| weigh(&c.output)).sum();
            while bytes > self.output_bytes {
                let oldest = state
                    .cursors
                    .iter()
                    .filter(|(k, _)| k.as_str() != keep)
                    .min_by_key(|(_, c)| c.used)
                    .map(|(k, _)| k.clone());
                let Some(removed) = oldest.and_then(|k| state.cursors.remove(&k)) else {
                    break;
                };
                bytes = bytes.saturating_sub(weigh(&removed.output));
            }
        }
        while state.cursors.len() > self.outputs {
            let oldest = state
                .cursors
                .iter()
                .filter(|(k, _)| k.as_str() != keep)
                .min_by_key(|(_, c)| c.used)
                .map(|(k, _)| k.clone());
            let Some(oldest) = oldest else {
                break;
            };
            state.cursors.remove(&oldest);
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
    fn a_reader_keeps_the_parsers_it_used_last_and_the_other_outputs() {
        let dir = std::env::temp_dir().join(format!("tail-by-use-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("dir");
        let cursors = Cursors::new(1_000, 2, |c: &Lines| c.0.clone())
            .keeping_outputs(10)
            .dropping_parsers_by_use();
        let paths: Vec<String> = (0..4)
            .map(|n| {
                let path = dir.join(format!("{n}.jsonl"));
                fs::write(&path, "aa\n").expect("write");
                let at = SystemTime::now() - std::time::Duration::from_secs(n * 60);
                let file = fs::OpenOptions::new().append(true).open(&path);
                file.and_then(|f| f.set_modified(at)).expect("date");
                path.to_string_lossy().into_owned()
            })
            .collect();
        for p in &paths {
            assert!(cursors.read(p).is_some());
        }
        assert_eq!(cursors.parsers(), 2);
        assert_eq!(cursors.held().0, 4);
        let read = cursors.read_bytes();
        for p in &paths {
            assert_eq!(cursors.read(p).expect("read"), vec!["aa"]);
        }
        assert_eq!(cursors.read_bytes(), read, "an unchanged file isn't read");
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&paths[3])
            .expect("open");
        io::Write::write_all(&mut file, b"bb\n").expect("append");
        assert_eq!(cursors.read(&paths[3]).expect("read"), vec!["aa", "bb"]);
        assert_eq!(cursors.read_bytes(), read + 3, "only the new line is read");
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
