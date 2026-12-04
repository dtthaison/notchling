use std::io::Read;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

pub struct SseReader<R: Read> {
    from: R,
    buf: Vec<u8>,
    data: Vec<String>,
    event: Option<String>,
    data_bytes: usize,
    eof: bool,
}

const MAX_LINE: usize = 8 * 1024 * 1024;

impl<R: Read> SseReader<R> {
    pub fn new(from: R) -> SseReader<R> {
        SseReader {
            from,
            buf: Vec::new(),
            data: Vec::new(),
            event: None,
            data_bytes: 0,
            eof: false,
        }
    }

    pub fn next_event(&mut self) -> std::io::Result<Option<SseEvent>> {
        loop {
            while let Some(line) = self.take_line() {
                if let Some(event) = self.feed_line(&line) {
                    return Ok(Some(event));
                }
            }
            if self.data_bytes > MAX_LINE {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "an event was too large",
                ));
            }
            if self.eof {
                if !self.buf.is_empty() {
                    let line = std::mem::take(&mut self.buf);
                    let line = String::from_utf8_lossy(&line).into_owned();
                    if let Some(event) = self.feed_line(&line) {
                        return Ok(Some(event));
                    }
                }
                return Ok(self.flush());
            }
            if self.buf.len() > MAX_LINE {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "an event was too large",
                ));
            }
            let mut chunk = [0u8; 8192];
            match self.from.read(&mut chunk) {
                Ok(0) => self.eof = true,
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    fn take_line(&mut self) -> Option<String> {
        let at = self.buf.iter().position(|b| *b == b'\n' || *b == b'\r')?;
        if self.buf[at] == b'\r' {
            match self.buf.get(at + 1) {
                None if !self.eof => return None,
                _ => {}
            }
        }
        let skip = if self.buf[at] == b'\r' && self.buf.get(at + 1) == Some(&b'\n') {
            2
        } else {
            1
        };
        let line: Vec<u8> = self.buf.drain(..at + skip).take(at).collect();
        Some(String::from_utf8_lossy(&line).into_owned())
    }

    fn feed_line(&mut self, line: &str) -> Option<SseEvent> {
        if line.is_empty() {
            return self.flush();
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "data" => {
                self.data_bytes += value.len() + 1;
                self.data.push(value.to_string());
            }
            "event" => self.event = Some(value.to_string()),
            _ => {}
        }
        None
    }

    fn flush(&mut self) -> Option<SseEvent> {
        if self.data.is_empty() && self.event.is_none() {
            return None;
        }
        self.data_bytes = 0;
        Some(SseEvent {
            event: self.event.take(),
            data: std::mem::take(&mut self.data).join("\n"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Pieces(Vec<Vec<u8>>);

    impl Read for Pieces {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let piece = self.0.remove(0);
            buf[..piece.len()].copy_from_slice(&piece);
            Ok(piece.len())
        }
    }

    fn all<R: Read>(mut r: SseReader<R>) -> Vec<SseEvent> {
        let mut out = Vec::new();
        while let Some(e) = r.next_event().unwrap() {
            out.push(e);
        }
        out
    }

    #[test]
    fn an_event_of_many_lines_has_a_size_cap_too() {
        let line = format!("data: {}\n", "x".repeat(1024 * 1024));
        let text = line.repeat(10);
        let mut reader = SseReader::new(Cursor::new(text.into_bytes()));
        assert!(reader.next_event().is_err());
    }

    #[test]
    fn events_split_on_blank_lines_and_comments_are_skipped() {
        let text =
            ": ping\n\ndata: {\"a\":1}\n\nevent: x\ndata: one\ndata: two\n\ndata: [DONE]\n\n";
        let events = all(SseReader::new(Cursor::new(text.as_bytes().to_vec())));
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].data, "{\"a\":1}");
        assert_eq!(events[1].event.as_deref(), Some("x"));
        assert_eq!(events[1].data, "one\ntwo");
        assert_eq!(events[2].data, "[DONE]");
    }

    #[test]
    fn crlf_and_pieces_cut_anywhere_give_the_same_events() {
        let text = "data: héllo\r\n\r\ndata: two\r\n\r\n".as_bytes().to_vec();
        for cut in 1..text.len() {
            let pieces = vec![text[..cut].to_vec(), text[cut..].to_vec()];
            let events = all(SseReader::new(Pieces(pieces)));
            let data: Vec<&str> = events.iter().map(|e| e.data.as_str()).collect();
            assert_eq!(data, ["héllo", "two"], "cut at {cut}");
        }
    }

    #[test]
    fn a_last_event_without_a_blank_line_is_kept() {
        let events = all(SseReader::new(Cursor::new(b"data: tail".to_vec())));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "tail");
    }
}
