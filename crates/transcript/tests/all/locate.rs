use super::memory::fixture::Folder;
use notchling_transcript::transcript::locate::{
    find_transcript, folder_walks_on_this_thread, looked_on_this_thread, predecessor, successor,
    successor_pending,
};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const WHOLE_HEAD: u64 = 20_000;

fn named(name: &str) -> String {
    format!("{{\"type\":\"agent-name\",\"agentName\":\"{name}\"}}\n")
}

fn cleared(name: &str) -> String {
    format!("{{\"type\":\"system\",\"agentName\":\"{name}\",\"content\":\"SessionStart:clear\"}}\n")
}

fn write(path: &Path, text: &str, whole: bool) {
    let mut file = File::create(path).expect("create");
    file.write_all(text.as_bytes()).expect("write");
    if whole {
        file.set_len(WHOLE_HEAD).expect("a head of its full size");
    }
}

fn append(path: &Path, text: &str) {
    let mut file = OpenOptions::new().append(true).open(path).expect("open");
    file.write_all(text.as_bytes()).expect("append");
}

#[cfg(unix)]
mod polls {
    use super::*;
    use notchling_transcript::transcript::locate::Looked;

    struct Row {
        path: PathBuf,
        name: String,
        now_in: Option<PathBuf>,
    }

    struct Projects {
        _root: Folder,
        rows: Vec<Row>,
        changes: u64,
    }

    impl Projects {
        fn new(test: &str, folders: usize, each: usize) -> Projects {
            let root = Folder::new(test);
            let mut rows = Vec::new();
            for folder in 0..folders {
                let dir = root.0.join(format!("-work-{folder:02}"));
                std::fs::create_dir(&dir).expect("a project's folder");
                for n in 0..each {
                    let path = dir.join(format!("{n:04}.jsonl"));
                    let name = format!("row {folder} {n}");
                    write(&path, &named(&name), true);
                    rows.push(Row {
                        path,
                        name,
                        now_in: None,
                    });
                }
            }
            let mut projects = Projects {
                _root: root,
                rows,
                changes: 0,
            };
            for folder in 0..folders {
                projects.clear(folder * each, "after", true);
            }
            projects
        }

        fn clear(&mut self, row: usize, file: &str, whole: bool) -> PathBuf {
            let row = &mut self.rows[row];
            let path = row.path.with_file_name(format!("{file}.jsonl"));
            write(&path, &cleared(&row.name), whole);
            row.now_in = Some(path.clone());
            self.changed(path.parent().expect("its folder"));
            path
        }

        fn changed(&mut self, dir: &Path) {
            self.changes += 1;
            let at =
                SystemTime::now() - Duration::from_secs(3_600) + Duration::from_secs(self.changes);
            let dir = File::open(dir).expect("open the folder");
            dir.set_modified(at).expect("the folder's time");
        }

        fn poll(&self, pass: &str) -> Looked {
            let before = looked_on_this_thread();
            for row in &self.rows {
                let found = successor(&row.path.to_string_lossy(), &row.name);
                assert_eq!(found.map(PathBuf::from), row.now_in, "{pass}: {}", row.name);
            }
            let now = looked_on_this_thread();
            let looked = Looked {
                lists: now.lists - before.lists,
                stats: now.stats - before.stats,
                heads: now.heads - before.heads,
            };
            println!("{} rows, {pass}: {looked:?}", self.rows.len());
            looked
        }
    }

    fn polls_look_at_little(test: &str, folders: usize, each: usize) {
        let mut projects = Projects::new(test, folders, each);
        let rows = projects.rows.len();
        let files = rows + folders;

        let first = projects.poll("the first poll");
        assert!(first.lists <= folders, "{first:?}");
        assert!(first.heads <= files, "{first:?}");
        assert!(first.stats <= files + 3 * rows, "{first:?}");

        let second = projects.poll("nothing changed");
        assert_eq!((second.lists, second.heads), (0, 0));
        assert!(second.stats <= rows, "{second:?}");

        let row = rows - each + 3;
        let new = projects.clear(row, "new", false);
        append(&projects.rows[row + 1].path, "{}\n");
        let third = projects.poll("one new file in one folder");
        assert_eq!(third.lists, 1);
        assert!(third.heads <= 2, "the new file and the one that grew");
        assert!(third.stats <= rows + 5 * each, "{third:?}");

        let fourth = projects.poll("the new file is still young");
        assert_eq!((fourth.lists, fourth.heads), (0, 0));
        assert!(fourth.stats <= rows + 4 * each, "{fourth:?}");

        append(&new, "{}\n");
        let fifth = projects.poll("the young file grew");
        assert_eq!((fifth.lists, fifth.heads), (0, 1));
    }

    #[test]
    fn polls_over_2500_rows_in_50_folders_look_at_little() {
        polls_look_at_little("locate-many", 50, 50);
    }

    #[test]
    fn polls_over_600_rows_in_one_folder_look_at_little() {
        polls_look_at_little("locate-one", 1, 600);
    }
}

#[test]
fn a_row_without_a_name_looks_at_nothing() {
    let root = Folder::new("locate-nameless");
    let path = root.0.join("a.jsonl");
    write(&path, &named(""), false);
    write(&root.0.join("b.jsonl"), &cleared(""), false);
    let path = path.to_string_lossy();
    let before = looked_on_this_thread();
    assert_eq!(successor(&path, ""), None);
    assert_eq!(predecessor(&path, ""), None);
    assert!(!successor_pending(&path, ""));
    assert_eq!(looked_on_this_thread(), before);
}

#[test]
fn rows_found_in_another_folder_are_not_looked_for_again() {
    let root = Folder::new("locate-walks");
    let projects = root.0.join("projects");
    std::fs::create_dir_all(projects.join("-moved-here")).expect("a folder");
    let ids: Vec<String> = (0..2_500).map(|n| format!("moved-{n}")).collect();
    for id in &ids {
        File::create(projects.join("-moved-here").join(format!("{id}.jsonl"))).expect("create");
    }
    let poll = || {
        let before = folder_walks_on_this_thread();
        let found = |id: &String| find_transcript(&projects.to_string_lossy(), id, "work/gone");
        assert!(ids.iter().all(|id| found(id).is_some()));
        folder_walks_on_this_thread() - before
    };
    assert_eq!(poll(), 2_500);
    assert_eq!(poll(), 0);
}

struct Seen {
    path: PathBuf,
    created: SystemTime,
    modified: SystemTime,
    head: String,
    whole: bool,
}

impl Seen {
    fn names(&self, name: &str) -> bool {
        let name = serde_json::json!(name);
        self.head.contains(&format!("\"agentName\":{name}"))
    }

    fn starts(&self, name: &str) -> bool {
        self.names(name) && self.head.contains("SessionStart:clear")
    }
}

fn seen(path: PathBuf) -> Seen {
    let mut head = Vec::new();
    let file = File::open(&path).expect("open");
    let meta = file.metadata().expect("stat");
    file.take(16_384).read_to_end(&mut head).expect("read");
    let modified = meta.modified().expect("its time");
    Seen {
        created: meta.created().unwrap_or(modified),
        modified,
        whole: head.len() == 16_384,
        head: String::from_utf8_lossy(&head).into_owned(),
        path,
    }
}

fn listed(dir: &Path) -> Vec<Seen> {
    let entries = std::fs::read_dir(dir).expect("list");
    let mut files: Vec<Seen> = entries
        .map(|entry| seen(entry.expect("a file").path()))
        .collect();
    files.sort_by(|a, b| (a.created, &a.path).cmp(&(b.created, &b.path)));
    files
}

fn searched_after(files: &[Seen], path: &Path, name: &str) -> (Option<PathBuf>, bool) {
    let (mut been, mut settled) = (vec![path.to_path_buf()], true);
    while let Some(current) = files.iter().find(|f| Some(&f.path) == been.last()) {
        let since = current.modified - Duration::from_secs(10);
        let later = files.iter().filter(|f| f.created > since);
        let mut next = None;
        for file in later.filter(|f| !been.contains(&f.path)) {
            if file.starts(name) {
                next = Some(file.path.clone());
                break;
            }
            settled &= file.whole;
        }
        let Some(next) = next else { break };
        been.push(next);
    }
    (been.into_iter().skip(1).next_back(), settled)
}

fn searched_before(files: &[Seen], path: &Path, name: &str) -> Option<PathBuf> {
    let own = files.iter().find(|f| f.path == path && f.starts(name))?;
    let mut older = files.iter().rev().filter(|f| f.created < own.created);
    older.find(|f| f.names(name)).map(|f| f.path.clone())
}

#[test]
fn the_answers_are_those_of_a_search_from_scratch_after_every_change() {
    const NAMES: [&str; 4] = ["worker", "a \"b\" c", "sổ cái", "back\\slash"];
    let root = Folder::new("locate-same");
    let dir = root.0.as_path();
    let mut files: Vec<(PathBuf, &str)> = Vec::new();
    let mut dice = 11usize;
    let mut roll = |sides: usize| {
        dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
        (dice >> 9) % sides
    };
    let (mut moved, mut came_from) = (0, 0);
    for step in 0..160 {
        let name = NAMES[roll(NAMES.len())];
        let quoted = serde_json::json!(name).to_string();
        let quoted = quoted.trim_matches('"');
        match roll(8) {
            _ if files.len() > 24 => {
                let (path, _) = files.remove(roll(files.len()));
                std::fs::remove_file(path).expect("remove");
            }
            0..=3 => {
                let path = dir.join(format!("{:03}-{step}.jsonl", roll(1_000)));
                let text = [named(quoted), cleared(quoted)];
                write(&path, &text[roll(2)], roll(2) == 0);
                files.push((path, name));
            }
            4 | 5 if !files.is_empty() => {
                let (path, name) = &files[roll(files.len())];
                let quoted = serde_json::json!(name).to_string();
                append(path, &cleared(quoted.trim_matches('"')));
            }
            _ => {}
        }
        let scratch = listed(dir);
        for (path, own) in &files {
            let asked = path.to_string_lossy();
            for name in [*own, NAMES[step % NAMES.len()]] {
                let (after, settled) = searched_after(&scratch, path, name);
                let before = searched_before(&scratch, path, name);
                let at = format!("step {step}, {asked}, {name}");
                assert_eq!(successor(&asked, name).map(PathBuf::from), after, "{at}");
                assert_eq!(successor_pending(&asked, name), !settled, "{at}");
                assert_eq!(predecessor(&asked, name).map(PathBuf::from), before, "{at}");
                moved += usize::from(after.is_some());
                came_from += usize::from(before.is_some());
            }
        }
    }
    assert!(moved > 500 && came_from > 500, "{moved} and {came_from}");
}
