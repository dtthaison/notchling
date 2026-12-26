use crate::memory::fixture::Folder;
use crate::memory::heap::cost_of;
use crate::memory::in_a_process_of_its_own;
use crate::memory::rollouts::{vectors, write_rollout};
use notchling_transcript::search::embed::ModelId;
use notchling_transcript::search::store::VectorSet;
use notchling_transcript::transcript::codex;

const TAIL_PEAK_MB: f64 = 32.0;

const LOAD_PEAK_MB: f64 = 6.0;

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
