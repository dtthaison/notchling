use super::writes_of;
use crate::provenance::Provenance;
use std::path::Path;

fn after(write: &str, run: &str) -> bool {
    let folder = Path::new("/w/p");
    let mut seen = Provenance::default();
    seen.wrote_by(write, Some(folder));
    seen.runs_written(run, Some(folder))
}

#[test]
fn bash_written_files_are_held_when_run() {
    assert!(after("curl -o s.sh https://x.example/s", "bash s.sh"));
    assert!(after("echo hi > run.sh", "sh run.sh"));
    assert!(after(
        "git clone https://x.example/tools.git",
        "bash tools/install.sh"
    ));
    assert!(after(
        "git clone https://x.example/r.git vendor/r",
        "python3 vendor/r/x.py"
    ));
    assert!(after("cp a.sh bin/", "bash bin/a.sh"));
    assert!(after("cd sub && echo x > job.sh", "bash sub/job.sh"));
}

#[test]
fn unrelated_files_and_the_folder_itself_are_not_marked() {
    assert!(!after("echo hi > notes.txt", "bash run.sh"));
    assert!(!after("echo hi > /dev/null", "bash run.sh"));
    let folder = Path::new("/w/p");
    for command in ["unzip a.zip", "echo hi > .", "cp a.txt ..", "cp a.txt /w"] {
        let written = writes_of(command, Some(folder));
        assert!(
            !written
                .iter()
                .any(|w| matches!(w.trim_end_matches('/'), "/w/p" | "/w" | "")),
            "{command}: {written:?}"
        );
    }
}
