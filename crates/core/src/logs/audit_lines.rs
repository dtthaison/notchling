use super::audit_files::{open_options, AuditDir};
use std::borrow::Cow;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Take};

pub(super) const MAX_LINE: usize = 1 << 20;
pub(super) const READ_BUFFER: usize = 64 * 1024;

pub struct MonthSnapshot {
    file: File,
    len: u64,
}

pub struct AuditLine<'a> {
    pub text: Cow<'a, str>,
    pub at: u64,
    pub whole: bool,
}

pub struct MonthLines {
    reader: BufReader<Take<File>>,
    line: Vec<u8>,
    at: u64,
}

impl AuditDir {
    pub fn snapshot(&self, month: u32) -> io::Result<MonthSnapshot> {
        let file = open_options(false).open(self.path_of(month))?;
        let len = file.metadata()?.len();
        Ok(MonthSnapshot { file, len })
    }
}

impl MonthSnapshot {
    pub fn size(&self) -> u64 {
        self.len
    }

    fn open_at(&self, at: u64) -> io::Result<File> {
        let mut file = self.file.try_clone()?;
        file.seek(SeekFrom::Start(at))?;
        Ok(file)
    }

    pub fn lines_from(&self, at: u64) -> io::Result<MonthLines> {
        let file = self.open_at(at)?;
        Ok(MonthLines {
            reader: BufReader::with_capacity(READ_BUFFER, file.take(self.len.saturating_sub(at))),
            line: Vec::new(),
            at,
        })
    }

    pub fn window(&self, end: u64, size: u64) -> io::Result<Vec<u8>> {
        let start = end.saturating_sub(size);
        let mut bytes = Vec::new();
        self.open_at(start)?
            .take(end - start)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    pub fn find(&self, prefix: &str) -> io::Result<Option<(u64, String)>> {
        let mut lines = self.lines_from(0)?;
        while let Some(line) = lines.next_line()? {
            if line.text.starts_with(prefix) {
                return Ok(Some((line.at, line.text.into_owned())));
            }
        }
        Ok(None)
    }

    pub fn last_line(&self) -> io::Result<Option<String>> {
        let mut size = READ_BUFFER as u64;
        loop {
            let cut = self.len > size;
            let bytes = self.window(self.len, size)?;
            let body = match bytes.iter().position(|b| *b == b'\n') {
                Some(end) if cut => &bytes[end + 1..],
                None if cut => &[],
                _ => &bytes[..],
            };
            let text = String::from_utf8_lossy(body);
            if let Some(line) = text.lines().rev().find(|l| !l.trim().is_empty()) {
                return Ok(Some(line.to_owned()));
            }
            if !cut {
                return Ok(None);
            }
            if size > MAX_LINE as u64 {
                return self.last_line_from_start();
            }
            size *= 2;
        }
    }

    fn last_line_from_start(&self) -> io::Result<Option<String>> {
        let mut lines = self.lines_from(0)?;
        let mut last = None;
        while let Some(line) = lines.next_line()? {
            if !line.text.trim().is_empty() {
                last = Some(line.text.into_owned());
            }
        }
        Ok(last)
    }
}

impl MonthLines {
    pub fn next_line(&mut self) -> io::Result<Option<AuditLine<'_>>> {
        loop {
            self.line.clear();
            let start = self.at;
            let mut whole = true;
            let mut blank = true;
            let mut ended = false;
            while !ended {
                let chunk = self.reader.fill_buf()?;
                if chunk.is_empty() {
                    break;
                }
                let newline = chunk.iter().position(|b| *b == b'\n');
                ended = newline.is_some();
                let piece = &chunk[..newline.unwrap_or(chunk.len())];
                let kept = piece.len().min(MAX_LINE - self.line.len());
                whole &= kept == piece.len();
                blank = blank && piece.iter().all(u8::is_ascii_whitespace);
                self.line.extend_from_slice(&piece[..kept]);
                let used = piece.len() + usize::from(ended);
                self.reader.consume(used);
                self.at += used as u64;
            }
            if self.at == start {
                return Ok(None);
            }
            if !whole && blank {
                continue;
            }
            if ended && whole && self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            return Ok(Some(AuditLine {
                text: String::from_utf8_lossy(&self.line),
                at: start,
                whole,
            }));
        }
    }

    #[cfg(test)]
    pub(super) fn held(&self) -> usize {
        self.line.capacity() + self.reader.capacity()
    }
}
