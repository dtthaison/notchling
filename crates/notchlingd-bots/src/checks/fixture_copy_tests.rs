use crate::limits_ops_tests::TempDir;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

static COPIES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (path, at) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy(&path, &at);
        } else {
            std::fs::copy(&path, &at).unwrap();
        }
    }
}

pub fn outside_any_checkout(name: &str) -> String {
    let mut copies = COPIES.lock().unwrap_or_else(|e| e.into_inner());
    let made = copies.entry(name.to_string()).or_insert_with(|| {
        let from = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../work/tests/fixtures/checks")
            .join(name)
            .join("repo");
        let tmp = TempDir::new(&format!("checks-fixture-{name}"));
        copy(&from, &tmp.path("repo"));
        let at = std::fs::canonicalize(tmp.path("repo")).unwrap();
        std::mem::forget(tmp);
        at.display().to_string()
    });
    made.clone()
}
