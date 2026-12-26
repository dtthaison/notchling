use super::*;
use std::io::Cursor;

struct Counted {
    file: Cursor<Vec<u8>>,
    read: usize,
    most: usize,
}

impl Counted {
    fn new(text: &str) -> Counted {
        Counted {
            file: Cursor::new(text.as_bytes().to_vec()),
            read: 0,
            most: 0,
        }
    }

    fn look(&mut self, before: Option<Known>, cap: u64) -> Known {
        self.read = 0;
        self.most = 0;
        let size = self.file.get_ref().len() as u64;
        advance(self, size, 0, before, cap).expect("read")
    }

    fn append(&mut self, text: &str) {
        self.file.get_mut().extend_from_slice(text.as_bytes());
    }
}

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        self.read += n;
        self.most = self.most.max(buf.len());
        Ok(n)
    }
}

impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

fn event(word: &str) -> String {
    r#"{"type":"event_msg","payload":{"type":"WORD"}}"#.replace("WORD", word) + "\n"
}

fn long(size: usize) -> String {
    r#"{"type":"response_item","payload":{"type":"x","output":"DATA"}}"#
        .replace("DATA", &"A".repeat(size))
        + "\n"
}

fn newest(known: &Known) -> Option<Event> {
    known.mark.map(|mark| mark.event)
}

#[test]
fn only_what_was_added_is_read_the_next_time() {
    let mut file = Counted::new(&(event("task_started") + &long(5_000_000)));
    let first = file.look(None, CAP);
    assert_eq!(newest(&first), Some(Event::Started));
    assert!(file.read > 5_000_000, "{}", file.read);
    assert!(file.most <= 1024 * 1024, "a block of {}", file.most);
    file.append(&long(100));
    let second = file.look(Some(first), CAP);
    assert_eq!(newest(&second), Some(Event::Started));
    assert!(file.read < 10_000, "{}", file.read);
    file.append(&event("task_complete"));
    let third = file.look(Some(second), CAP);
    assert_eq!(newest(&third), Some(Event::Complete));
    assert!(file.read < 10_000, "{}", file.read);
}

#[test]
fn a_line_still_being_written_is_read_again_when_it_is_whole() {
    let end = event("task_complete");
    let mut file = Counted::new(&(event("task_started") + &end[..30]));
    let first = file.look(None, CAP);
    assert_eq!(newest(&first), Some(Event::Started));
    file.append(&end[30..]);
    let second = file.look(Some(first), CAP);
    assert_eq!(newest(&second), Some(Event::Complete));
}

#[test]
fn a_first_look_gives_up_at_its_cap_and_later_ones_go_on_from_there() {
    let mut file = Counted::new(&(event("task_started") + &long(3_000_000)));
    let first = file.look(None, 1_000_000);
    assert_eq!(newest(&first), None);
    assert!(file.read <= 1_000_000, "{}", file.read);
    file.append(&event("task_started"));
    let second = file.look(Some(first), 1_000_000);
    assert_eq!(newest(&second), Some(Event::Started));
    assert!(file.read < 10_000, "{}", file.read);
}

#[test]
fn an_error_after_the_newest_marker_is_kept_until_the_next_marker() {
    let mut file = Counted::new(&(event("task_started") + &event("error")));
    let first = file.look(None, CAP);
    assert!(first.error.is_some());
    file.append(&long(10));
    let second = file.look(Some(first), CAP);
    assert_eq!(second.error, first.error);
    file.append(&event("task_started"));
    assert_eq!(file.look(Some(second), CAP).error, None);
}

#[test]
fn the_types_are_the_records_own_in_any_order() {
    let own_of = |text: &str| {
        let own = own(text.as_bytes());
        let word = |w: Option<&[u8]>| w.map(|w| String::from_utf8_lossy(w).into_owned());
        (word(own.record), word(own.payload))
    };
    let both = (Some("a".to_owned()), Some("b".to_owned()));
    for text in [
        r#"{"timestamp":"t","ordinal":4,"type":"a","payload":{"type":"b","x":1}}"#,
        r#"{"payload":{"list":[{"type":"no"}],"note":"\"type\":\"no\"","type":"b"},"type":"a"}"#,
        r#"{ "type" : "a", "other": {"type":"no"}, "payload" : { "type" : "b" } }"#,
    ] {
        assert_eq!(own_of(text), both, "{text}");
    }
    assert_eq!(own_of(r#"{"type":"a","payload":["type","b"]}"#).1, None);
    assert_eq!(own_of(r#"{"type":"a","payload":{"type":"cut"#).1, None);
    assert_eq!(own_of("not json"), (None, None));
}
