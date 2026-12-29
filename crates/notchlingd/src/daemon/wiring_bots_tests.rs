use super::*;
use crate::acting_ops_tests::FakeRoom;
use serde_json::json;
use std::sync::Mutex;

#[test]
fn the_verifier_poster_can_check_for_leaks_the_moment_it_exists() {
    let root = std::env::temp_dir().join(format!("nl-wiring-poster-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let sessions = Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(&layout, sessions, Arc::new(FakeRoom::default()), (0, 0));
    let store = Arc::new(BotStore::open(&layout.data_dir).unwrap());
    let reads = app_reads(&store, &wired, &layout);
    let claude = crate::delegate_claude_seat::call_of(wired.limits.clone());
    let hits = hit_recorder(wired.limits.clone());
    let verifier = build_verifier(&store, &layout, reads.clone(), None, claude, hits);
    let (poster, _) = verify_poster(&store, &verifier, &wired, &layout, reads);
    assert!(poster.checks_leaks());
    let _ = std::fs::remove_dir_all(&root);
}
