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
    let no_one = notchling_work::checks::pids::Pids::of(Vec::new);
    assert!(wired.programs.set(no_one).is_ok());
    let verifier = build_verifier(&store, &layout, reads.clone(), None, &wired);
    let (poster, _) = verify_poster(&store, &verifier, &wired, &layout, reads);
    assert!(poster.checks_leaks());
    let _ = std::fs::remove_dir_all(&root);
}

struct FlippedSource(Mutex<Option<&'static str>>);

impl notchling_engine::limits::sources::ProviderSource for FlippedSource {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<notchling_engine::limits::sources::ProviderAccountInfo> {
        ["first", "second"]
            .into_iter()
            .map(
                |id| notchling_engine::limits::sources::ProviderAccountInfo {
                    id: id.into(),
                    email: format!("{id}@example.invalid"),
                    needs_login: false,
                    switchable: true,
                },
            )
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        self.0.lock().unwrap().map(str::to_string)
    }

    fn usage_report(&self, _: &str) -> Option<notchling_engine::limits::report::UsageReport> {
        None
    }

    fn switch_to(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn hit_recorder_records_only_when_the_active_account_is_unchanged() {
    use notchling_engine::delegate::options::Tool;
    use notchling_engine::delegate::quota::Detected;
    let root = std::env::temp_dir().join(format!("nl-wiring-hit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let wired = Wired::build(
        &layout,
        Arc::new(Mutex::new(json!([]))),
        Arc::new(FakeRoom::default()),
        (0, 0),
    );
    let source = Arc::new(FlippedSource(Mutex::new(Some("first"))));
    wired
        .limits
        .set_antigravity(source.clone(), Box::new(|| true));
    let recorder = hit_recorder(wired.limits.clone());
    let hit = Detected {
        label: "individual".into(),
        resets_in: Some(3_600.0),
    };
    let now = crate::acting_ops::now_ms() as f64 / 1000.0;

    let switched = recorder(Tool::Agy);
    *source.0.lock().unwrap() = Some("second");
    assert!(switched(Some("gemini-4-argon"), &hit, now));
    assert!(wired.limits.delegate_hits(Tool::Agy, now).is_empty());

    *source.0.lock().unwrap() = Some("first");
    let same = recorder(Tool::Agy);
    assert!(same(Some("gemini-4-argon"), &hit, now));
    let recorded = wired.limits.delegate_hits(Tool::Agy, now);
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].account, "first");

    *source.0.lock().unwrap() = None;
    let appeared = recorder(Tool::Agy);
    *source.0.lock().unwrap() = Some("second");
    assert!(appeared(Some("gemini-4-argon"), &hit, now));
    assert_eq!(wired.limits.delegate_hits(Tool::Agy, now).len(), 1);

    *source.0.lock().unwrap() = None;
    let absent = recorder(Tool::Agy);
    assert!(!absent(Some("gemini-4-argon"), &hit, now));
    assert_eq!(wired.limits.delegate_hits(Tool::Agy, now).len(), 1);

    let _ = std::fs::remove_dir_all(&root);
}
