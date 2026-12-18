use super::{cache, read_file, HISTORY_KEEP};

fn held_histories() -> usize {
    cache().lock().unwrap_or_else(|e| e.into_inner()).len()
}

#[test]
fn bot_histories_kept_in_memory_stay_under_their_budget() {
    let dir = std::env::temp_dir().join(format!("bot-history-keep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    for n in 0..(HISTORY_KEEP * 2) {
        let path = dir.join(format!("{n}.jsonl"));
        std::fs::write(&path, "\n").expect("write");
        assert!(read_file(&path).is_some());
        assert!(held_histories() <= HISTORY_KEEP);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
