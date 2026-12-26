use super::back::{lines, own, CAP};
use super::fork::own_start;
use super::stamped::{Stamp, Stamped};
use crate::transcript::util::parse_object;
use std::fs::{File, Metadata};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const CHECKED: u64 = 4_096;
const END_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnEnd {
    Complete,
    Aborted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Started,
    Complete,
    Aborted,
    Error,
}

impl Event {
    fn of(head: &[u8]) -> Option<Event> {
        let own = own(head);
        if own.record != Some(b"event_msg") {
            return None;
        }
        match own.payload? {
            b"task_started" => Some(Event::Started),
            b"task_complete" => Some(Event::Complete),
            b"turn_aborted" => Some(Event::Aborted),
            b"error" => Some(Event::Error),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    pub event: Event,
    pub at: u64,
    pub failed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Known {
    file: u64,
    searched: u64,
    pub mark: Option<Mark>,
    pub error: Option<u64>,
}

pub fn turn_open(path: &str) -> bool {
    known(path)
        .and_then(|known| known.mark)
        .is_some_and(|mark| mark.event == Event::Started)
}

pub fn turn_end(path: &str) -> Option<TurnEnd> {
    match known(path)?.mark?.event {
        Event::Complete => Some(TurnEnd::Complete),
        Event::Aborted => Some(TurnEnd::Aborted),
        Event::Started | Event::Error => None,
    }
}

pub fn last_end(path: &str) -> Option<(u64, TurnEnd)> {
    let mark = known(path)?.mark?;
    match mark.event {
        Event::Complete => Some((mark.at, TurnEnd::Complete)),
        Event::Aborted => Some((mark.at, TurnEnd::Aborted)),
        Event::Started | Event::Error => None,
    }
}

pub(super) fn known(path: &str) -> Option<Known> {
    static KNOWN: Stamped<Option<Known>> = Stamped::new();
    let stamp = Stamp::of(Path::new(path))?;
    KNOWN.renew(path, stamp, |before| look(path, before.flatten()))
}

fn look(path: &str, before: Option<Known>) -> Option<Known> {
    let mut file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    let id = identity(&meta);
    let before = before.filter(|known| known.file == id);
    let known = advance(&mut file, meta.len(), own_start(path), before, CAP).ok()?;
    Some(Known { file: id, ..known })
}

#[cfg(unix)]
fn identity(meta: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(not(unix))]
fn identity(_: &Metadata) -> u64 {
    0
}

fn advance<R: Read + Seek>(
    file: &mut R,
    size: u64,
    floor: u64,
    before: Option<Known>,
    cap: u64,
) -> io::Result<Known> {
    let before = match before {
        Some(known) if still_there(file, size, &known)? => known,
        _ => Known::default(),
    };
    let from = before.searched.max(floor).min(size);
    let mut found = None;
    let mut error = None;
    let searched = lines(file, from, size, cap, |line| {
        match Event::of(line.head) {
            Some(Event::Error) => {
                error.get_or_insert(line.at);
            }
            Some(event) => found = Some((event, line.at)),
            None => {}
        }
        found.is_none()
    })?;
    let mark = match found {
        Some((event, at)) => Some(Mark {
            event,
            at,
            failed: event == Event::Complete && ended_with_an_error(file, at)?,
        }),
        None => before.mark.filter(|mark| mark.at >= floor),
    };
    let oldest = mark.map_or(floor, |mark| mark.at);
    Ok(Known {
        file: 0,
        searched,
        mark,
        error: error.or(before.error).filter(|at| *at >= oldest),
    })
}

fn still_there<R: Read + Seek>(file: &mut R, size: u64, known: &Known) -> io::Result<bool> {
    if size < known.searched {
        return Ok(false);
    }
    if known.searched > 0 && read_at(file, known.searched - 1, 1)? != b"\n" {
        return Ok(false);
    }
    let Some(mark) = known.mark else {
        return Ok(true);
    };
    let head = read_at(file, mark.at, CHECKED)?;
    let line = head.split(|&b| b == b'\n').next().unwrap_or_default();
    Ok(Event::of(line) == Some(mark.event))
}

fn read_at<R: Read + Seek>(file: &mut R, at: u64, len: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    file.take(len).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn ended_with_an_error<R: Read + Seek>(file: &mut R, at: u64) -> io::Result<bool> {
    file.seek(SeekFrom::Start(at))?;
    let mut line = Vec::new();
    BufReader::new(file.take(END_BYTES)).read_until(b'\n', &mut line)?;
    Ok(parse_object(&line)
        .and_then(|object| Some(!object.get("payload")?.get("error")?.is_null()))
        .unwrap_or(false))
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
