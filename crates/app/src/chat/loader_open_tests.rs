use notchling_engine::sessions::Agent;
use notchling_engine::tools::agy::summaries::Row;
use notchling_engine::transcript::open::is_open;

use super::data::DataRoot;
use super::loader::Loader;
use crate::testutil::Scratch;
use crate::tools::foreign::agy_agent;

fn transcript(s: &Scratch, name: &str) -> String {
    let line = r#"{"v":1,"t":"user","ts":1,"id":"u1","text":"hello"}"#;
    let file = s.write(&format!("open/{name}.jsonl"), &format!("{line}\n"));
    file.to_string_lossy().into_owned()
}

fn row(id: &str, path: &str) -> Agent {
    let base = agy_agent(&Row {
        id: id.to_owned(),
        title: "T".into(),
        folder: "work/app".into(),
        modified: 1.0,
        running: false,
        steps: None,
    });
    Agent {
        id: format!("notchling:{id}"),
        transcript_path: Some(path.to_owned()),
        ..base
    }
}

#[test]
fn the_conversation_on_screen_is_held_open_until_another_one_is_picked() {
    let s = Scratch::new("loader-open");
    let (first, second) = (transcript(&s, "open-a"), transcript(&s, "open-b"));
    let child = transcript(&s, "open-child");
    let rows = vec![row("open-a", &first), row("open-b", &second)];
    let mut loader = Loader::new(DataRoot::fixture(s.path()));

    loader.subagent_path = Some(child.clone());
    loader.load_from(Some("notchling:open-a"), Some(rows.clone()), 1_000);
    assert!(is_open(&first));
    assert!(is_open(&child), "the subagent on screen counts too");
    assert!(!is_open(&second));

    loader.subagent_path = None;
    loader.load_from(Some("notchling:open-b"), Some(rows), 2_000);
    assert!(is_open(&second));
    assert!(!is_open(&first), "the one left may be dropped");
    assert!(!is_open(&child));

    drop(loader);
    assert!(!is_open(&second), "a closed Chat holds nothing open");
}
