use crate::log_audit_tests::{called, rig, T0};
use crate::log_bus::Sink;
use crate::log_check_months::{months, since as selected_since, walk_all};
use crate::log_checks::Report;
use crate::log_checks_tests::{wire, Wired};
use notchling_events::audit_check::{check, CheckInput, Walk};
use notchling_events::audit_line::read_head;
use notchling_events::kinds::choices::PruneReason;
use notchling_events::kinds::security_log::ChainReason;
use notchling_events::Seal;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

const DAY: i64 = 86_400_000;

type Answer = (&'static str, u64, u64, Option<u64>, Option<u64>);
type Texts = Vec<(u32, Option<String>)>;

fn answer(report: &Report) -> Answer {
    (
        report.result,
        report.from_n,
        report.to_n,
        report.first_bad_n,
        report.chain_started,
    )
}

fn texts(wired: &Wired) -> Texts {
    let dir = wired.rig.dir();
    let present = dir.months().unwrap();
    let (Some(first), Some(last)) = (present.first().copied(), present.last().copied()) else {
        return Vec::new();
    };
    (first..=last)
        .filter(|month| (1..=12).contains(&(month % 100)))
        .map(|month| (month, dir.read(month).ok()))
        .collect()
}

fn since(months: &Texts, from: u64) -> Texts {
    let mut out = Vec::new();
    for (month, text) in months {
        let Some(text) = text else { continue };
        let last = text.lines().rev().find(|l| !l.trim().is_empty());
        if last.and_then(read_head).is_none_or(|head| head.n < from) {
            continue;
        }
        let needle = format!("{{\"n\":{from},");
        let start = if text.starts_with(&needle) {
            Some(0)
        } else {
            text.find(&format!("\n{needle}")).map(|at| at + 1)
        };
        out.push((*month, Some(text[start.unwrap_or(0)..].to_owned())));
    }
    out
}

fn from_whole_texts(wired: &Wired, from_n: Option<u64>) -> Answer {
    let (key, checkpoint) = {
        let audit = wired.audit.lock().unwrap();
        (audit.key, audit.checkpoint())
    };
    let all = texts(wired);
    let months = from_n.map_or_else(|| all.clone(), |from| since(&all, from));
    let anchor = match from_n {
        Some(_) => months
            .iter()
            .find_map(|(_, text)| text.as_deref())
            .and_then(|text| text.lines().next())
            .and_then(read_head)
            .and_then(|head| head.prev),
        None => checkpoint
            .as_ref()
            .and_then(|c| c.prune_anchor.as_deref())
            .and_then(Seal::parse),
    };
    let seal = checkpoint.as_ref().and_then(|c| Seal::parse(&c.seal));
    let refs: Vec<(u32, Option<&str>)> = months.iter().map(|(m, t)| (*m, t.as_deref())).collect();
    let outcome = check(&CheckInput {
        key: key.as_ref(),
        months: &refs,
        anchor: anchor.as_ref(),
        checkpoint: checkpoint
            .as_ref()
            .zip(seal.as_ref())
            .map(|(c, seal)| (c.n, seal)),
        from_n,
    });
    let chain_started = all
        .iter()
        .filter_map(|(_, text)| text.as_deref())
        .flat_map(str::lines)
        .filter(|line| line.contains("\"kind\":\"audit.chain_started\""))
        .filter_map(|line| read_head(line).map(|h| h.n))
        .next_back();
    (
        outcome.result.name(),
        outcome.from_n,
        outcome.to_n,
        outcome.first_bad_n,
        chain_started,
    )
}

fn found_in_whole_texts(wired: &Wired, n: u64) -> Option<String> {
    let prefix = format!("{{\"n\":{n},");
    for (_, text) in texts(wired) {
        let Some(text) = text else { continue };
        if let Some(line) = text.lines().find(|l| l.starts_with(&prefix)) {
            return read_head(line).map(|h| h.kind);
        }
    }
    None
}

fn split(bytes: &[u8]) -> Vec<Vec<u8>> {
    bytes
        .split_inclusive(|b| *b == b'\n')
        .map(<[u8]>::to_vec)
        .collect()
}

fn changed(line: &[u8]) -> Vec<u8> {
    let text = String::from_utf8(line.to_vec()).unwrap();
    let edited = text.replacen("abcdef0123456789", "abcdef0123456780", 1);
    assert_ne!(edited, text);
    edited.into_bytes()
}

const DAMAGE: [&str; 17] = [
    "nothing",
    "changed line",
    "changed last line",
    "missing line",
    "missing last line",
    "missing month",
    "cut off",
    "no final newline",
    "not utf-8",
    "garbage at end",
    "empty",
    "only blank lines",
    "crlf and blank lines",
    "doubled line",
    "swapped lines",
    "long garbage line",
    "wrong key",
];

fn damage(wired: &Wired, index: usize, what: &str) {
    if what == "wrong key" {
        wired.audit.lock().unwrap().key = Some([1; 32]);
        return;
    }
    let dir = wired.rig.dir();
    let present = dir.months().unwrap();
    let path = dir.path_of(present[index.min(present.len() - 1)]);
    if what == "missing month" {
        std::fs::remove_file(path).unwrap();
        return;
    }
    let mut bytes = std::fs::read(&path).unwrap();
    let mut lines = split(&bytes);
    let middle = lines.len() / 2;
    let last = lines.len() - 1;
    match what {
        "nothing" => {}
        "changed line" => lines[middle] = changed(&lines[middle]),
        "changed last line" => lines[last] = changed(&lines[last]),
        "missing line" => {
            lines.remove(middle);
        }
        "missing last line" => {
            lines.pop();
        }
        "cut off" => {
            let keep = lines[last].len() / 2;
            lines[last].truncate(keep);
        }
        "no final newline" => {
            lines[last].pop();
        }
        "not utf-8" => lines[middle].insert(12, 0xff),
        "garbage at end" => lines.push(b"not a line\n".to_vec()),
        "empty" => lines.clear(),
        "only blank lines" => lines = vec![b"\n".to_vec(), b"  \n".to_vec()],
        "crlf and blank lines" => {
            for line in &mut lines {
                line.pop();
                line.extend_from_slice(b"\r\n\n");
            }
        }
        "doubled line" => lines.insert(middle, lines[middle].clone()),
        "swapped lines" => lines.swap(0, last),
        "long garbage line" => {
            let mut long = vec![b'x'; (1 << 20) + 7];
            long.push(b'\n');
            lines.insert(middle, long);
        }
        other => panic!("unknown damage {other}"),
    }
    bytes = lines.concat();
    std::fs::write(path, bytes).unwrap();
}

#[derive(Clone, Copy, Debug)]
struct Shape {
    pruned: bool,
    flushed: bool,
    new_chain: bool,
    third_month: i64,
}

const PLAIN: Shape = Shape {
    pruned: false,
    flushed: true,
    new_chain: true,
    third_month: 2,
};

fn audit(tag: &str, shape: Shape, what: &str, index: usize) -> [&'static str; 2] {
    let case = format!("{what} in month {index}, {shape:?}");
    let wired = wire(rig(tag));
    let month = |k: i64, i: i64| called(T0 + k * 30 * DAY + i);
    wired.write(vec![month(0, 0), month(0, 1), month(0, 2)]);
    wired.write(vec![month(1, 0), month(1, 1)]);
    if shape.pruned {
        let dir = wired.rig.dir();
        let oldest = dir.months().unwrap()[0];
        wired.rig.clock.store(T0 + 61 * DAY, Ordering::SeqCst);
        wired
            .audit
            .lock()
            .unwrap()
            .prune(oldest, PruneReason::SizeCap)
            .unwrap();
    }
    wired.audit.lock().unwrap().flush(true).unwrap();
    let before = wired.checker.run(true);
    assert_eq!(before.result, "intact", "{case}");
    assert_eq!(answer(&before), from_whole_texts(&wired, None), "{case}");

    let third = shape.third_month;
    wired.write(vec![month(third, 0), month(third, 1)]);
    if shape.new_chain {
        let key = wired.audit.lock().unwrap().key.unwrap();
        wired
            .audit
            .lock()
            .unwrap()
            .start_new_chain(ChainReason::User, key)
            .unwrap();
    }
    wired.write(vec![month(third, 2), month(third, 3)]);
    if shape.flushed {
        wired.audit.lock().unwrap().flush(true).unwrap();
    }
    damage(&wired, index, what);

    let expected = from_whole_texts(&wired, Some(before.to_n));
    let hourly = wired.checker.run(false);
    assert_eq!(answer(&hourly), expected, "hourly, {case}");
    let full = wired.checker.run(true);
    assert_eq!(
        answer(&full),
        from_whole_texts(&wired, None),
        "full, {case}"
    );
    for n in [1, before.to_n, before.to_n + 3] {
        let found = wired
            .checker
            .line(n)
            .map(|line| line["kind"].as_str().unwrap().to_owned());
        assert_eq!(found, found_in_whole_texts(&wired, n), "line {n}, {case}");
    }
    [hourly.result, full.result]
}

#[test]
fn reading_line_by_line_answers_as_reading_whole_texts_did() {
    let shapes = [
        PLAIN,
        Shape {
            new_chain: false,
            ..PLAIN
        },
        Shape {
            third_month: 3,
            ..PLAIN
        },
    ];
    let mut seen = BTreeSet::new();
    for shape in shapes {
        for what in DAMAGE {
            for index in 0..3 {
                seen.extend(audit("months-same", shape, what, index));
            }
        }
    }
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        [
            "broken",
            "file_missing",
            "gap",
            "intact",
            "tail_missing",
            "unanchored"
        ]
    );
}

#[test]
fn it_does_so_after_a_prune_and_with_an_older_checkpoint() {
    let pruned = Shape {
        pruned: true,
        ..PLAIN
    };
    let older = Shape {
        flushed: false,
        new_chain: false,
        ..PLAIN
    };
    for what in DAMAGE {
        audit("months-pruned", pruned, what, 0);
        audit("months-older", older, what, 1);
    }
}

#[test]
fn a_month_removed_after_the_snapshot_is_still_read() {
    let wired = wire(rig("months-removed"));
    let month = |k: i64, i: i64| called(T0 + k * 30 * DAY + i);
    wired.write(vec![month(0, 0), month(0, 1)]);
    wired.write(vec![month(1, 0), month(1, 1)]);
    wired.audit.lock().unwrap().flush(true).unwrap();
    let before = wired.checker.run(true);
    assert_eq!(before.result, "intact");
    let key = wired.audit.lock().unwrap().key;
    let mut dir = wired.rig.dir();
    let snapshots = months(&dir);
    for (month, _) in &snapshots {
        dir.remove(*month).unwrap();
    }
    assert!(dir.months().unwrap().is_empty());
    assert_eq!(selected_since(&snapshots, before.to_n).len(), 1);
    let mut walk = Walk::new(key.as_ref(), None, None, None);
    let marks = walk_all(&mut walk, &snapshots);
    let outcome = walk.finish();
    assert_eq!(outcome.result.name(), "intact");
    assert_eq!(outcome.to_n, before.to_n);
    assert_eq!(marks.len(), snapshots.len());
}

#[test]
fn many_blank_lines_at_the_end_do_not_hide_a_month() {
    let wired = wire(rig("months-blank-tail"));
    wired.write(vec![called(T0)]);
    wired.audit.lock().unwrap().flush(true).unwrap();
    assert_eq!(wired.checker.run(true).result, "intact");
    wired.write(vec![called(T0 + 1), called(T0 + 2)]);
    wired.audit.lock().unwrap().flush(true).unwrap();
    let dir = wired.rig.dir();
    let path = dir.path_of(dir.months().unwrap()[0]);
    let mut lines = split(&std::fs::read(&path).unwrap());
    let last = lines.len() - 1;
    lines[last] = changed(&lines[last]);
    let mut bytes = lines.concat();
    bytes.extend(std::iter::repeat_n(b'\n', 2 * (1 << 20) + 1));
    std::fs::write(path, bytes).unwrap();
    let hourly = wired.checker.run(false);
    assert_eq!(hourly.result, "broken");
    assert_eq!(hourly.first_bad_n, Some(hourly.to_n));
}
