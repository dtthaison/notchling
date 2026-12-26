use crate::memory::fixture::Folder;
use crate::memory::heap::{cost_of, live_mb};
use crate::memory::in_a_process_of_its_own;
use crate::memory::rollouts::{vectors, write_rollout, write_talk};
use notchling_transcript::search::embed::ModelId;
use notchling_transcript::search::store::VectorSet;
use notchling_transcript::transcript::codex;

const TAIL_PEAK_MB: f64 = 32.0;

const LOAD_PEAK_MB: f64 = 6.0;

const HELD_MB: f64 = 50.0;

#[test]
fn a_conversation_with_long_outputs_is_read_line_by_line() {
    if !in_a_process_of_its_own("peaks::a_conversation_with_long_outputs_is_read_line_by_line") {
        return;
    }
    let folder = Folder::new("tail");
    let path = write_rollout(&folder.0.join("rollout-long.jsonl"), 20_000_000);
    let (read, cost) = cost_of(|| codex::read_shared(&path));
    assert!(read.items.len() > 50, "{} items", read.items.len());
    assert!(
        cost.peak_mb < TAIL_PEAK_MB,
        "a first read took {:.1} MB for a moment, the limit is {TAIL_PEAK_MB} MB",
        cost.peak_mb
    );
}

#[test]
fn a_set_of_vectors_loads_without_a_second_copy_of_its_rows() {
    if !in_a_process_of_its_own("peaks::a_set_of_vectors_loads_without_a_second_copy_of_its_rows") {
        return;
    }
    let folder = Folder::new("vectors");
    let model = ModelId("made-up".into());
    let store = vectors(&folder.0.join("vectors.db"), &model, 100, 100);
    let (set, cost) = cost_of(|| VectorSet::load(&store, &model));
    assert_eq!(set.len(), 10_000);
    assert!(
        cost.peak_mb < LOAD_PEAK_MB,
        "10,000 vectors took {:.1} MB for a moment, the limit is {LOAD_PEAK_MB} MB",
        cost.peak_mb
    );
}

#[test]
fn many_long_rollouts_stay_under_the_byte_limit_and_read_the_same_again() {
    let this = "peaks::many_long_rollouts_stay_under_the_byte_limit_and_read_the_same_again";
    if !in_a_process_of_its_own(this) {
        return;
    }
    let folder = Folder::new("held");
    let paths: Vec<String> = (0..24)
        .map(|n| write_talk(&folder.0.join(format!("rollout-{n:02}.jsonl")), 4_200_000))
        .collect();
    let first = codex::read(&paths[0]);
    let before = live_mb();
    for path in &paths {
        drop(codex::read_shared(path));
    }
    let held = live_mb() - before;
    assert!(
        held < HELD_MB,
        "24 long conversations hold {held:.1} MB of heap, the limit is {HELD_MB} MB"
    );
    assert!(
        codex::read(&paths[0]) == first,
        "a conversation read again shows what it showed before"
    );
}
