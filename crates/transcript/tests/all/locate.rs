use super::memory::fixture::Folder;
use notchling_transcript::transcript::locate::{
    find_transcript, folder_walks_on_this_thread, looked_on_this_thread, predecessor, search_at,
    successor, successor_pending, Way,
};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

fn write_again(path: &Path, text: &str, at_least: SystemTime) {
    append(path, text);
    let file = OpenOptions::new().append(true).open(path).expect("open");
    let now = file.metadata().and_then(|meta| meta.modified());
    let at = now.expect("its time").max(at_least);
    file.set_modified(at).expect("the file's time");
}

fn clock(ahead: f64) -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.expect("the time").as_secs_f64() + ahead
}

fn found(path: &Path, name: &str, way: Way, now: f64) -> Option<PathBuf> {
    let found = search_at(&path.to_string_lossy(), name, way, || now).found;
    found.map(PathBuf::from)
}

fn set_time(dir: &Path, at: SystemTime) {
    let dir = File::open(dir).expect("open the folder");
    dir.set_modified(at).expect("the folder's time");
}

#[cfg(unix)]
mod polls {
    use super::*;
    use notchling_transcript::transcript::locate::Looked;
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    fn readable(path: &Path, yes: bool) {
        let mode = if yes { 0o600 } else { 0o000 };
        std::fs::set_permissions(path, Permissions::from_mode(mode)).expect("its mode");
    }

    struct Row {
        path: PathBuf,
        name: String,
        now_in: Option<PathBuf>,
    }

    struct Projects {
        _root: Folder,
        rows: Vec<Row>,
        changes: u64,
        now: f64,
    }

    impl Projects {
        fn new(test: &str, folders: usize, each: usize, whole: bool) -> Projects {
            let root = Folder::new(test);
            let mut rows = Vec::new();
            for folder in 0..folders {
                let dir = root.0.join(format!("-work-{folder:02}"));
                std::fs::create_dir(&dir).expect("a project's folder");
                for n in 0..each {
                    let path = dir.join(format!("{n:04}.jsonl"));
                    let name = format!("row {folder} {n}");
                    write(&path, &named(&name), whole);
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
                now: clock(0.0),
            };
            for folder in 0..folders {
                projects.clear(folder * each, "after", whole);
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
            set_time(dir, at);
        }

        fn poll(&self, pass: &str) -> Looked {
            let before = looked_on_this_thread();
            for row in &self.rows {
                let found = found(&row.path, &row.name, Way::After, self.now);
                assert_eq!(found, row.now_in, "{pass}: {}", row.name);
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
        let mut projects = Projects::new(test, folders, each, true);
        let rows = projects.rows.len();
        let files = rows + folders;

        let first = projects.poll("the first poll");
        assert!(first.lists <= folders, "{first:?}");
        assert!(first.heads <= files, "{first:?}");
        assert!(first.stats <= files + 3 * rows, "{first:?}");

        let second = projects.poll("nothing changed");
        assert_eq!((second.lists, second.heads), (0, 0));
        assert_eq!(second.stats, rows + folders, "one more for a successor");

        let row = rows - each + 3;
        let new = projects.clear(row, "new", false);
        append(&projects.rows[row + 1].path, "{}\n");
        let third = projects.poll("one new file in one folder");
        assert_eq!(third.lists, 1);
        assert!(third.heads <= 2, "the new file and the one that grew");
        assert!(third.stats <= rows + folders + 5 * each, "{third:?}");

        let fourth = projects.poll("the new file is still young");
        assert_eq!((fourth.lists, fourth.heads), (0, 0));
        assert!(fourth.stats <= rows + folders + 4 * each, "{fourth:?}");

        append(&new, "{}\n");
        let fifth = projects.poll("the young file grew");
        assert_eq!((fifth.lists, fifth.heads), (0, 1));

        projects.now += 100.0;
        let sixth = projects.poll("the changed folder once more");
        assert_eq!((sixth.lists, sixth.heads), (1, 0));
        assert!(sixth.stats <= 2 * rows + 5 * each, "{sixth:?}");

        projects.now += 2.0;
        let seventh = projects.poll("nothing changed, one short file");
        assert_eq!((seventh.lists, seventh.heads), (0, 0));
        let successors = folders + 1;
        assert_eq!(seventh.stats, rows + successors + 1, "and the short file");
    }

    #[test]
    fn polls_over_2500_rows_in_50_folders_look_at_little() {
        polls_look_at_little("locate-many", 50, 50);
    }

    #[test]
    fn polls_over_600_rows_in_one_folder_look_at_little() {
        polls_look_at_little("locate-one", 1, 600);
    }

    #[test]
    fn short_quiet_files_are_looked_at_once_every_two_seconds() {
        let mut projects = Projects::new("locate-short", 50, 50, false);
        let rows = projects.rows.len();
        projects.now += 100.0;
        projects.poll("the first poll, short files");
        for (later, files) in [(1.0, 0), (1.5, rows + 50), (1.0, 0), (1.5, rows + 50)] {
            projects.now += later;
            let looked = projects.poll("nothing changed, short files");
            assert_eq!((looked.lists, looked.heads), (0, 0));
            assert_eq!(looked.stats, rows + 50 + files);
        }
    }

    #[test]
    fn a_file_that_can_never_be_read_is_tried_once_every_two_seconds() {
        let mut projects = Projects::new("locate-shut", 1, 50, true);
        let shut = projects.clear(3, "shut", true);
        projects.rows[3].now_in = None;
        readable(&shut, false);
        let first = projects.poll("the first poll, one file is shut");
        assert_eq!(first.heads, 52);
        for (later, heads) in [(1.0, 0), (1.5, 1), (1.0, 0), (1.5, 1)] {
            projects.now += later;
            let looked = projects.poll("one file is still shut");
            assert_eq!((looked.lists, looked.heads), (0, heads));
            assert_eq!(looked.stats, 51, "no row is searched again");
            let row = &projects.rows[3];
            let asked = row.path.to_string_lossy();
            assert!(!search_at(&asked, &row.name, Way::After, || projects.now).settled);
        }
        readable(&shut, true);
        projects.rows[3].now_in = Some(shut);
        projects.now += 2.0;
        assert_eq!(projects.poll("the file can be read").heads, 1);
        projects.now += 2.0;
        assert_eq!(projects.poll("nothing changed").heads, 0);
    }

    #[test]
    fn an_answer_is_not_settled_while_a_file_it_needs_cannot_be_read() {
        let root = Folder::new("locate-unread");
        let first = root.0.join("first.jsonl");
        write(&first, &named("worker"), true);
        let middle = made_after(&first, "middle", &named("worker"));
        let last = made_after(&middle, "last", &cleared("worker"));
        set_time(&root.0, SystemTime::now() - Duration::from_secs(3_600));
        let now = clock(100.0);
        let look = |path: &Path, way, later: f64| {
            let looked = search_at(&path.to_string_lossy(), "worker", way, || now + later);
            (looked.found.map(PathBuf::from), looked.settled)
        };
        readable(&middle, false);
        assert_eq!(look(&last, Way::Before, 0.0), (Some(first.clone()), false));
        assert_eq!(look(&first, Way::After, 0.0), (Some(last.clone()), false));
        readable(&middle, true);
        assert_eq!(look(&last, Way::Before, 2.0), (Some(middle.clone()), true));
        assert_eq!(look(&first, Way::After, 2.0), (Some(last.clone()), true));

        append(&last, "{}\n");
        readable(&last, false);
        assert_eq!(look(&last, Way::Before, 4.0), (None, false));
        assert_eq!(look(&first, Way::After, 4.0), (None, false));
        readable(&last, true);
        assert_eq!(look(&last, Way::Before, 6.0), (Some(middle), true));
        assert_eq!(look(&first, Way::After, 6.0), (Some(last), true));
    }

    #[test]
    fn a_session_written_again_after_its_successor_was_made_is_itself_again() {
        let root = Folder::new("locate-resumed");
        let [first, second, third] = ["a", "b", "c"].map(|n| root.0.join(format!("{n}.jsonl")));
        write(&first, &named("worker"), true);
        write(&second, &cleared("worker"), true);
        write(&third, &cleared("worker"), true);
        set_time(&root.0, SystemTime::now() - Duration::from_secs(3_600));
        let now = clock(0.0);
        let look = || {
            let before = looked_on_this_thread();
            let found = found(&first, "worker", Way::After, now);
            let after = looked_on_this_thread();
            let heads = after.heads - before.heads;
            (found, after.stats - before.stats, heads)
        };
        let later = SystemTime::now() + Duration::from_secs(60);
        assert_eq!(look().0, Some(third.clone()));
        assert_eq!(look(), (Some(third.clone()), 3, 0));
        write_again(&third, "{}\n", later);
        assert_eq!(look(), (Some(third), 3, 0));
        write_again(&second, "{}\n", later);
        assert_eq!(look().0, Some(second.clone()));
        assert_eq!(look(), (Some(second), 2, 0));
        write_again(&first, "{}\n", later);
        assert_eq!(look().0, None);
        assert_eq!(look(), (None, 1, 0));
    }

    #[test]
    fn a_file_made_right_after_a_listing_is_found_where_folder_times_are_coarse() {
        for server_is_off in [-3_600.0, 0.0, 3_600.0] {
            let root = Folder::new("locate-coarse");
            let (dir, now) = (root.0.as_path(), clock(0.0));
            let [old, other, new] = ["old", "other", "new"].map(|n| dir.join(format!("{n}.jsonl")));
            let server = UNIX_EPOCH + Duration::from_secs_f64(now + server_is_off);
            let look = |later: f64| found(&old, "worker", Way::After, now + later);
            write(&old, &named("worker"), true);
            set_time(dir, server - Duration::from_secs(60));
            assert_eq!(look(0.0), None);
            write(&other, &cleared("other"), true);
            set_time(dir, server);
            assert_eq!(look(0.1), None);
            write(&new, &cleared("worker"), true);
            set_time(dir, server);
            assert_eq!(look(2.2), Some(new.clone()), "{server_is_off}");
            let before = looked_on_this_thread().lists;
            assert_eq!(look(9.0), Some(new));
            assert_eq!(looked_on_this_thread().lists, before, "only once more");
        }
    }
}

fn made_after(first: &Path, name: &str, text: &str) -> PathBuf {
    let deadline = Instant::now() + Duration::from_secs(5);
    let first_made = seen(first.to_path_buf()).created;
    for n in 0.. {
        let path = first.with_file_name(format!("{name}-{n}.jsonl"));
        write(&path, text, false);
        if seen(path.clone()).created > first_made {
            return path;
        }
        std::fs::remove_file(path).expect("remove");
        assert!(Instant::now() < deadline, "the disk's clock stands still");
    }
    unreachable!("a file is made later in the end")
}

#[test]
fn a_name_written_after_a_minute_is_found_though_the_folder_stays_as_it_is() {
    let root = Folder::new("locate-late");
    let old = root.0.join("old.jsonl");
    write(&old, &named("worker"), true);
    let new = made_after(&old, "new", "{\"content\":\"SessionStart:clear\"}\n");
    let now = clock(0.0);
    let look = |later: f64| {
        let after = found(&old, "worker", Way::After, now + later);
        (after, found(&new, "worker", Way::Before, now + later))
    };
    assert_eq!(look(0.0), (None, None));
    assert_eq!(look(100.0), (None, None));
    append(&new, &named("worker"));
    let before = looked_on_this_thread();
    assert_eq!(look(102.0), (Some(new.clone()), Some(old.clone())));
    let after = looked_on_this_thread();
    assert_eq!((after.lists, after.heads), (before.lists, before.heads + 1));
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

fn searched_after(files: &[Seen], path: &Path, name: &str, old: bool) -> (Option<PathBuf>, bool) {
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
            settled &= file.whole || old;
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
    for step in 0..if cfg!(unix) { 260 } else { 160 } {
        let old = step >= 160;
        let now = clock(if old { 3.0 * f64::from(step) } else { 0.0 });
        let had = files.len();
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
                let text = [named(quoted), cleared(quoted), "{}\n".to_owned()];
                write(&path, &text[roll(2 + usize::from(old))], roll(2) == 0);
                files.push((path, name));
            }
            4 | 5 if !files.is_empty() => {
                let (path, name) = &files[roll(files.len())];
                let quoted = serde_json::json!(name).to_string();
                let text = cleared(quoted.trim_matches('"'));
                write_again(path, &text, seen(path.clone()).modified);
            }
            6 if !files.is_empty() => {
                let (path, _) = &files[roll(files.len())];
                let other = seen(files[roll(files.len())].0.clone());
                let past_it = other.created + Duration::from_micros(10_000_005);
                let at_least = past_it.max(seen(path.clone()).modified);
                write_again(path, "{}\n", at_least);
            }
            _ => {}
        }
        if old && files.len() != had {
            set_time(dir, UNIX_EPOCH + Duration::from_secs_f64(now - 1.0));
        }
        let scratch = listed(dir);
        for (path, own) in &files {
            let asked = path.to_string_lossy();
            for name in [*own, NAMES[step as usize % NAMES.len()]] {
                let (after, settled) = searched_after(&scratch, path, name, old);
                let before = searched_before(&scratch, path, name);
                let at = format!("step {step}, {asked}, {name}");
                let looked = search_at(&asked, name, Way::After, || now);
                assert_eq!(looked.found.map(PathBuf::from), after, "{at}");
                assert_eq!(looked.settled, settled, "{at}");
                assert_eq!(found(path, name, Way::Before, now), before, "{at}");
                moved += usize::from(after.is_some());
                came_from += usize::from(before.is_some());
            }
        }
    }
    assert!(moved > 500 && came_from > 500, "{moved} and {came_from}");
}
