use super::tail::{Cursors, LineParser};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

#[derive(Default)]
struct Rows {
    rows: Vec<String>,
    seen: usize,
}

type Shown = (Vec<String>, usize);

impl LineParser for Rows {
    fn consume(&mut self, line: &[u8]) {
        self.seen += 1;
        self.rows.push(String::from_utf8_lossy(line).into_owned());
    }
}

fn once(budget: u64, limit: usize) -> Cursors<Rows, Shown> {
    Cursors::handing_over(
        budget,
        limit,
        |p: &mut Rows| (std::mem::take(&mut p.rows), p.seen),
        |p, (rows, _)| p.rows = rows,
    )
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("tail-held-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        Folder(dir)
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        fs::write(&path, text).expect("write");
        path.to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn append(path: &str, text: &str) {
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open");
    file.write_all(text.as_bytes()).expect("append");
}

fn rows(text: &str) -> Shown {
    let rows: Vec<String> = text.split(' ').map(String::from).collect();
    let seen = rows.len();
    (rows, seen)
}

#[test]
fn items_handed_over_come_back_and_only_the_new_line_is_read() {
    let dir = Folder::new("back");
    let cursors = once(100, 4);
    let path = dir.file("a", "a1\na2\n");
    assert_eq!(cursors.read(&path), Some(rows("a1 a2")));
    let read = cursors.read_bytes();
    append(&path, "a3\n");
    assert_eq!(cursors.read(&path), Some(rows("a1 a2 a3")));
    assert_eq!(cursors.read_bytes(), read + 3);
    assert_eq!(cursors.read(&path), Some(rows("a1 a2 a3")));
    assert_eq!(cursors.read_bytes(), read + 3);
}

#[test]
fn a_session_dropped_for_any_limit_is_parsed_from_where_it_began() {
    let dir = Folder::new("dropped");
    let limits: [(&str, Cursors<Rows, Shown>); 3] = [
        ("count", once(6, 2)),
        ("tails", once(6, 50).holding_tails(2)),
        ("bytes", once(6, 50).weighing(7, |(rows, _)| rows.len())),
    ];
    for (limit, cursors) in limits {
        let path = dir.file(&format!("{limit}-long"), "a1\n");
        cursors.read(&path);
        for line in ["a2\n", "a3\n", "a4\n", "a5\n"] {
            append(&path, line);
            cursors.read(&path);
        }
        for n in 0..4 {
            cursors.read(&dir.file(&format!("{limit}-{n}"), "b1\nb2\n"));
        }
        assert!(cursors.held().0 < 5, "{limit}: something was dropped");
        assert_eq!(cursors.read(&path), Some(rows("a1 a2 a3 a4 a5")), "{limit}");
        for n in 0..4 {
            cursors.read(&dir.file(&format!("{limit}-{n}"), "b1\nb2\nb3\n"));
        }
        append(&path, "a6\n");
        assert_eq!(
            cursors.read(&path),
            Some(rows("a1 a2 a3 a4 a5 a6")),
            "{limit}, grown while it was dropped"
        );
    }
}

#[test]
fn a_session_too_long_to_parse_again_is_dropped_last() {
    let dir = Folder::new("long");
    let cursors = once(6, 2);
    let path = dir.file("long", "a1\n");
    cursors.read(&path);
    for _ in 0..20 {
        append(&path, "a2\n");
        cursors.read(&path);
    }
    for n in 0..4 {
        cursors.read(&dir.file(&format!("{n}"), "b1\n"));
    }
    append(&path, "a3\n");
    let read = cursors.read_bytes();
    assert_eq!(cursors.read(&path).expect("read").1, 22);
    assert_eq!(cursors.read_bytes(), read + 3, "it was still held");
}

#[test]
fn more_long_sessions_than_slots_do_not_crowd_out_the_others() {
    let limits = [
        ("count", once(6, 4)),
        ("tails", once(6, 50).holding_tails(4)),
    ];
    for (limit, cursors) in limits {
        let dir = Folder::new(&format!("crowd-{limit}"));
        for n in 0..6 {
            let long = dir.file(&format!("long{n}"), "a1\n");
            cursors.read(&long);
            for _ in 0..20 {
                append(&long, "a2\n");
                cursors.read(&long);
            }
        }
        let two = ["b", "c"].map(|name| dir.file(name, "b1\nb2\n"));
        for path in &two {
            cursors.read(path);
        }
        let parsed = cursors.parsed_bytes();
        for path in two.iter().cycle().take(6) {
            cursors.read(path);
        }
        assert_eq!(cursors.parsed_bytes(), parsed, "{limit}");
    }
}

#[test]
fn an_output_without_its_parser_does_not_count_as_a_tail() {
    let dir = Folder::new("weight");
    let cursors = Cursors::new(6, 1, |p: &Rows| p.rows.clone())
        .keeping_outputs(50)
        .holding_tails(2);
    for n in 0..5 {
        cursors.read(&dir.file(&format!("{n}"), "a1\na2\na3\n"));
    }
    assert_eq!(cursors.held().0, 5);
}

#[cfg(unix)]
#[test]
fn a_failed_read_gives_the_last_output_and_is_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    let readable = |path: &str, yes: bool| {
        let mode = if yes { 0o600 } else { 0 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
    };
    let dir = Folder::new("failed");
    let kept = once(100, 4);
    let bare = Cursors::new(100, 1, |p: &Rows| (p.rows.clone(), p.seen)).keeping_outputs(50);
    let path = dir.file("a", "a1\n");
    let other = dir.file("b", "b1\n");
    let old = fs::metadata(&path)
        .and_then(|m| m.modified())
        .expect("date");
    let earlier = old - std::time::Duration::from_secs(60);
    let file = fs::OpenOptions::new().append(true).open(&path);
    file.and_then(|f| f.set_modified(earlier)).expect("date it");
    for cursors in [&kept, &bare] {
        assert_eq!(cursors.read(&path), Some(rows("a1")));
        cursors.read(&other);
        assert!(cursors.is_current(&path));
    }
    append(&path, "a2\n");
    readable(&path, false);
    if fs::File::open(&path).is_ok() {
        return;
    }
    for cursors in [&kept, &bare] {
        assert_eq!(cursors.read(&path), Some(rows("a1")));
        assert!(!cursors.is_current(&path));
    }
    readable(&path, true);
    for cursors in [&kept, &bare] {
        assert_eq!(cursors.read(&path), Some(rows("a1 a2")));
        assert!(cursors.is_current(&path));
    }
}

#[test]
fn a_session_and_its_subagent_both_stay_when_together_they_weigh_too_much() {
    let dir = Folder::new("two");
    let cursors = once(6, 50).weighing(5, |(rows, _)| rows.len());
    let grown = |name: &str, first: &str| {
        let path = dir.file(name, &format!("{first}\n"));
        for _ in 0..20 {
            append(&path, "a2\n");
            cursors.read(&path);
        }
        path
    };
    let left = grown("left", "l1");
    let open = grown("open", "a1");
    let subagent = grown("subagent", "b1");
    cursors.read(&open);
    cursors.read(&subagent);
    let read = cursors.read_bytes();
    for _ in 0..3 {
        assert_eq!(cursors.read(&open).expect("read").1, 21);
        assert_eq!(cursors.read(&subagent).expect("read").1, 21);
    }
    assert_eq!(cursors.read_bytes(), read, "neither is read again");
    assert_eq!(cursors.held().0, 2, "the one left behind went");
    cursors.read(&left);
    assert!(
        cursors.read_bytes() > read,
        "it is read from its file again"
    );
}
