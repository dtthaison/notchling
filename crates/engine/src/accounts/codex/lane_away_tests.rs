use super::*;
use crate::tools::codex::history::OPENED;
use std::io::Write;

const SESSIONS: usize = 50;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn session(n: usize) -> String {
    format!("019a5c3e-d200-7bbb-8ccc-0000000005{n:02}")
}

fn write(sessions: &Path, session: &str, text: &str) -> PathBuf {
    let day = sessions.join("2026/11/08");
    fs::create_dir_all(&day).unwrap();
    let file = day.join(format!("rollout-2026-11-08T09-00-00-{session}.jsonl"));
    fs::write(&file, text).unwrap();
    file
}

fn opened(look: impl FnOnce()) -> usize {
    let before = OPENED.with(std::cell::Cell::get);
    look();
    OPENED.with(std::cell::Cell::get) - before
}

#[test]
fn a_second_look_at_two_lanes_opens_no_file() {
    let root = std::env::temp_dir().join(format!("nl-lane-away-opens-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let folder = Folder(root);
    let shared = folder.0.join("home/sessions");
    let lanes = [folder.0.join("lanes/one"), folder.0.join("lanes/two")];
    let kinds = [
        (None, "one\n"),
        (Some("one\n"), "one\n"),
        (Some("one\n"), "one\ntwo\n"),
        (Some("one\ntwo\n"), "one\n"),
        (Some("one\nat home\n"), "one\nin the lane\n"),
    ];
    let mut files = Vec::new();
    for n in 0..SESSIONS {
        let (at_home, in_lane) = kinds[n % kinds.len()];
        if let Some(text) = at_home {
            write(&shared, &session(n), text);
        }
        files.push(write(&lanes[n % 2].join("sessions"), &session(n), in_lane));
    }
    let recorded: HashSet<String> = (0..SESSIONS).map(session).collect();
    let look = || {
        for lane in &lanes {
            let files = files_in(lane, &shared);
            assert_eq!(away_in(&files, &recorded, |_| false).len(), SESSIONS / 5);
            assert_eq!(left_in(&files, &recorded).len(), SESSIONS * 2 / 5);
        }
    };
    let in_both = SESSIONS * 4 / 5;
    assert_eq!(opened(look), in_both * 2, "each pair is read once");
    assert_eq!(opened(look), 0, "nothing changed");

    let apart = &files[4];
    let mut open = fs::File::options().append(true).open(apart).unwrap();
    open.write_all(b"and more\n").unwrap();
    drop(open);
    assert_eq!(opened(look), 2, "only the pair that changed");
    assert_eq!(opened(look), 0);
}
