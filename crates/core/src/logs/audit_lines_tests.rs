use super::audit_lines::{MAX_LINE, READ_BUFFER};
use super::AuditDir;
use crate::testutil::TempDir;

const MONTH: u32 = 202611;

fn month_with(name: &str, bytes: &[u8]) -> (TempDir, AuditDir) {
    let tmp = TempDir::new(name);
    let dir = AuditDir::new(tmp.root());
    std::fs::write(dir.path_of(MONTH), bytes).unwrap();
    (tmp, dir)
}

fn streamed(dir: &AuditDir) -> Vec<String> {
    let mut lines = dir.snapshot(MONTH).unwrap().lines_from(0).unwrap();
    let mut out = Vec::new();
    while let Some(line) = lines.next_line().unwrap() {
        out.push(line.text.into_owned());
    }
    out
}

#[test]
fn lines_are_the_ones_of_the_whole_text() {
    let cases: [&[u8]; 9] = [
        b"",
        b"\n",
        b"a\nb\n",
        b"a\nb",
        b"a\r\nb\r\n\r\n  \nc\r",
        b"a\n\n\nb\n",
        b"a\xff\xfeb\nc\n",
        b"a\xe2\x82\nb\xe2",
        b"{\"n\":1,}\n{\"n\":2,",
    ];
    for (index, bytes) in cases.iter().enumerate() {
        let (_tmp, dir) = month_with("audit-lines-same", bytes);
        let text = dir.read(MONTH).unwrap();
        let whole: Vec<&str> = text.lines().collect();
        assert_eq!(streamed(&dir), whole, "case {index}");
        let last = dir.snapshot(MONTH).unwrap().last_line().unwrap();
        let expected = whole.iter().rev().find(|l| !l.trim().is_empty());
        assert_eq!(last.as_deref(), expected.copied(), "case {index}");
    }
}

#[test]
fn a_large_month_is_read_holding_little_of_it() {
    let line = format!("{}\n", "x".repeat(300));
    let text = line.repeat(20_000);
    assert!(text.len() > 4 * MAX_LINE);
    let (_tmp, dir) = month_with("audit-lines-bound", text.as_bytes());
    let mut lines = dir.snapshot(MONTH).unwrap().lines_from(0).unwrap();
    let mut seen = 0;
    let mut held = 0;
    while lines.next_line().unwrap().is_some() {
        seen += 1;
        held = held.max(lines.held());
    }
    assert_eq!(seen, 20_000);
    assert!(held <= READ_BUFFER + 4096, "{held}");
}

#[test]
fn a_line_too_long_is_cut_and_said_to_be() {
    let mut bytes = vec![b'y'; 3 * MAX_LINE];
    bytes.extend_from_slice(b"\n");
    bytes.extend_from_slice(&vec![b' '; 2 * MAX_LINE]);
    bytes.extend_from_slice(b"\nshort\n");
    let (_tmp, dir) = month_with("audit-lines-long", &bytes);
    let mut lines = dir.snapshot(MONTH).unwrap().lines_from(0).unwrap();
    let first = lines.next_line().unwrap().unwrap();
    assert!(!first.whole);
    assert_eq!(first.text.len(), MAX_LINE);
    let second = lines.next_line().unwrap().unwrap();
    assert!(second.whole);
    assert_eq!(second.text, "short");
    assert!(lines.next_line().unwrap().is_none());
    assert!(lines.held() <= READ_BUFFER + 2 * MAX_LINE);
}

#[test]
fn what_is_appended_after_the_snapshot_is_not_read() {
    let (_tmp, mut dir) = month_with("audit-lines-appended", b"one\ntwo\n");
    let snapshot = dir.snapshot(MONTH).unwrap();
    dir.append(MONTH, b"thr").unwrap();
    let mut lines = snapshot.lines_from(0).unwrap();
    let mut seen = Vec::new();
    while let Some(line) = lines.next_line().unwrap() {
        seen.push(line.text.into_owned());
    }
    assert_eq!(seen, ["one", "two"]);
    assert_eq!(snapshot.last_line().unwrap().as_deref(), Some("two"));
    assert_eq!(snapshot.find("thr").unwrap(), None);
    assert_eq!(snapshot.find("two").unwrap(), Some((4, "two".into())));
}
