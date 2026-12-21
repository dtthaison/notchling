use super::machine::{Observation, State};
use super::store::{all, load, modify, save, DOC};
use crate::delivery::config::Train;
use notchling_engine::sessions::testutil::TempDir;
use notchling_engine::store;

fn train() -> Train {
    Train {
        batch: 6,
        max_batch: 12,
        ..Train::default()
    }
}

#[test]
fn a_projects_state_is_kept_and_read_back() {
    let tmp = TempDir::new("train-store");
    let data = tmp.path("data");
    let mut state = State::new(&train());
    state.hold_project("looking at it");
    state.hold_pr(7, "wait for the author");
    save(&data, "octo/hello", &state).expect("save");
    assert_eq!(load(&data, "octo/hello").expect("load"), Some(state));
    assert_eq!(load(&data, "octo/other").expect("load"), None);
}

#[test]
fn projects_are_kept_apart() {
    let tmp = TempDir::new("train-store-apart");
    let data = tmp.path("data");
    let one = State::new(&train());
    let mut two = State::new(&train());
    two.hold_project("stop");
    save(&data, "octo/one", &one).expect("save");
    save(&data, "octo/two", &two).expect("save");
    let kept = all(&data).expect("all");
    assert_eq!(kept.len(), 2);
    assert_eq!(kept["octo/one"], one);
    assert_eq!(kept["octo/two"], two);
}

#[test]
fn nothing_kept_reads_as_nothing() {
    let tmp = TempDir::new("train-store-none");
    let data = tmp.path("data");
    assert_eq!(load(&data, "octo/hello").expect("load"), None);
    assert!(all(&data).expect("all").is_empty());
}

#[test]
fn a_doc_of_another_version_or_a_broken_one_is_an_error_and_is_never_overwritten() {
    for (tag, text) in [
        ("version", r#"{"version":99,"projects":{}}"#),
        ("broken", "{not json"),
    ] {
        let tmp = TempDir::new(&format!("train-store-{tag}"));
        let data = tmp.path("data");
        store::put_doc(&data, DOC, text).expect("put");
        assert!(all(&data).is_err());
        assert!(load(&data, "octo/hello").is_err());
        let state = State::new(&train());
        assert!(save(&data, "octo/hello", &state).is_err());
        assert_eq!(store::doc(&data, DOC).expect("doc").as_deref(), Some(text));
    }
}

#[test]
fn modify_sees_what_is_kept_and_keeps_the_other_projects() {
    let tmp = TempDir::new("train-store-modify");
    let data = tmp.path("data");
    let state = State::new(&train());
    save(&data, "octo/one", &state).expect("save");
    modify(&data, "octo/two", |kept| {
        assert!(kept.is_none());
        Ok(state.clone())
    })
    .expect("modify");
    let seen = modify(&data, "octo/one", |kept| {
        let mut state = kept.expect("kept");
        state.hold_project("look");
        Ok(state)
    })
    .expect("modify");
    assert!(seen.holds.project.is_some());
    assert_eq!(all(&data).expect("all").len(), 2);
}

#[test]
fn a_state_in_every_phase_survives_the_store() {
    let tmp = TempDir::new("train-store-phase");
    let data = tmp.path("data");
    let cfg = train();
    let mut state = State::new(&cfg);
    let _ = state.advance(
        &cfg,
        Observation::Ready {
            main: "m".into(),
            pulls: Vec::new(),
            now: 1,
        },
    );
    save(&data, "octo/hello", &state).expect("save");
    assert_eq!(load(&data, "octo/hello").expect("load"), Some(state));
}
