use super::*;
use std::sync::Mutex;

#[derive(Default)]
struct Recorded(Mutex<Vec<String>>);

impl Warnings for Recorded {
    fn raise(&self, id: &str, title: &str, detail: &str) {
        self.0
            .lock()
            .unwrap()
            .push(format!("raise {id}: {title} / {detail}"));
    }

    fn resolve(&self, id: &str) {
        self.0.lock().unwrap().push(format!("resolve {id}"));
    }
}

fn files(open: u64, limit: u64) -> Option<OpenFiles> {
    Some(OpenFiles { open, limit })
}

#[test]
fn the_warning_is_raised_once_past_four_fifths_and_withdrawn_when_calm_again() {
    let mut gauge = Gauge::default();
    assert_eq!(gauge.step(files(100, 256)), Step::Nothing);
    assert_eq!(
        gauge.step(files(245, 256)),
        Step::Warn(OpenFiles {
            open: 245,
            limit: 256
        })
    );
    assert_eq!(gauge.step(files(250, 256)), Step::Nothing);
    assert_eq!(gauge.step(files(180, 256)), Step::Nothing);
    assert_eq!(gauge.step(files(140, 256)), Step::Calm);
    assert_eq!(gauge.step(files(140, 256)), Step::Nothing);
    assert_eq!(gauge.step(None), Step::Nothing);
    assert!(matches!(gauge.step(files(210, 256)), Step::Warn(_)));
}

#[test]
fn the_inbox_notice_names_the_counts() {
    let mut gauge = Gauge::default();
    let seen = Recorded::default();
    gauge.check(files(245, 256), &seen);
    gauge.check(files(10, 256), &seen);
    let seen = seen.0.into_inner().unwrap();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(
        seen[0].starts_with(&format!("raise {WARNING_ID}: ")),
        "{seen:?}"
    );
    assert!(
        seen[0].contains("245") && seen[0].contains("256"),
        "{seen:?}"
    );
    assert_eq!(seen[1], format!("resolve {WARNING_ID}"));
}
