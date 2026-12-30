use super::*;
use std::fs;

const SESSION: &str = "019a5c3e-c091-7bbb-8ccc-000000000001";
const PLACE: &str =
    "2026/11/08/rollout-2026-11-08T09-00-00-019a5c3e-c091-7bbb-8ccc-000000000001.jsonl";

struct Homes {
    root: PathBuf,
    shared: PathBuf,
    lanes: Vec<PathBuf>,
}

impl Drop for Homes {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn write(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

impl Homes {
    fn new(tag: &str) -> Homes {
        let root =
            std::env::temp_dir().join(format!("nl-codex-copies-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let lanes = vec![root.join("lanes/one"), root.join("lanes/two")];
        for lane in &lanes {
            fs::create_dir_all(lane.join("sessions")).unwrap();
        }
        Homes {
            shared: root.join("home/sessions"),
            lanes,
            root,
        }
    }

    fn home(&self) -> PathBuf {
        self.shared.join(PLACE)
    }

    fn lane(&self, n: usize) -> PathBuf {
        self.lanes[n].join("sessions").join(PLACE)
    }

    fn now(&self, turn: Option<usize>) -> Option<PathBuf> {
        let places = Places {
            shared_sessions: &self.shared,
            lane_homes: &self.lanes,
            turn_home: turn.map(|n| self.lanes[n].as_path()),
        };
        rollout_now(&places, SESSION)
    }

    fn named(&self, listed: &Path, told: &Path, turn_here: bool) -> PathBuf {
        named_now(&self.shared, listed, told, turn_here)
    }
}

#[test]
fn a_lane_that_continues_the_shared_copy_is_read_and_one_apart_is_not() {
    let h = Homes::new("rule");
    assert_eq!(h.now(None), None);
    write(&h.lane(0), "one\n");
    assert_eq!(standing(&h.home(), &h.lane(0)), Some(Standing::OnlyLane));
    assert_eq!(h.now(None), Some(h.lane(0)));

    write(&h.home(), "one\n");
    assert_eq!(standing(&h.home(), &h.lane(0)), Some(Standing::Same));
    assert_eq!(h.now(None), Some(h.home()));

    write(&h.lane(0), "one\ntwo\n");
    assert_eq!(standing(&h.home(), &h.lane(0)), Some(Standing::Ahead));
    assert_eq!(h.now(None), Some(h.lane(0)));

    write(&h.home(), "one\ntwo\nthree\n");
    assert_eq!(standing(&h.home(), &h.lane(0)), Some(Standing::Behind));
    assert_eq!(h.now(None), Some(h.home()));

    write(&h.lane(0), "one\nother words, and many of them\n");
    assert_eq!(standing(&h.home(), &h.lane(0)), Some(Standing::Apart));
    assert_eq!(h.now(None), Some(h.home()));
    assert_eq!(h.now(Some(0)), Some(h.lane(0)), "its turn writes there");
    assert_eq!(h.now(Some(1)), Some(h.home()), "no copy in that lane yet");
    assert_eq!(standing(&h.home(), &h.lane(1)), None);
}

#[test]
fn of_two_lanes_the_longer_history_is_read() {
    let h = Homes::new("two");
    write(&h.home(), "one\n");
    write(&h.lane(0), "one\ntwo\nthree\n");
    write(&h.lane(1), "one\ntwo\n");
    assert_eq!(h.now(None), Some(h.lane(0)));
    assert_eq!(h.now(Some(1)), Some(h.lane(1)));
}

#[test]
fn a_known_copy_is_checked_again_when_it_is_written_over() {
    let h = Homes::new("over");
    let long = "the same words again and again\n".repeat(9_000);
    write(&h.home(), &long);
    write(&h.lane(0), &format!("{long}more\n"));
    assert_eq!(standing(&h.home(), &h.lane(0)), Some(Standing::Ahead));
    write(&h.lane(0), &format!("{long}more\nand more\n"));
    assert_eq!(standing(&h.home(), &h.lane(0)), Some(Standing::Ahead));
    write(
        &h.lane(0),
        &"other words in the same file!!\n".repeat(9_100),
    );
    assert_eq!(standing(&h.home(), &h.lane(0)), Some(Standing::Apart));
    write(&h.home(), &"other words in the same file!!\n".repeat(9_000));
    assert_eq!(standing(&h.home(), &h.lane(0)), Some(Standing::Ahead));
}

#[test]
fn a_file_that_left_its_lane_is_found_at_home() {
    let h = Homes::new("left");
    assert_eq!(home_of(&h.shared, &h.lane(0)), None);
    write(&h.home(), "one\n");
    assert_eq!(home_of(&h.shared, &h.lane(0)), Some(h.home()));
    assert_eq!(home_of(&h.shared, &h.home()), None);
}

#[test]
fn of_two_named_files_the_one_that_goes_on_is_the_newer() {
    let h = Homes::new("newer");
    let (home, lane) = (h.home(), h.lane(0));
    write(&lane, "one\ntwo\n");
    assert_eq!(h.named(&home, &lane, false), lane, "only one is there");
    assert_eq!(h.named(&lane, &home, false), lane);
    write(&home, "one\n");
    assert_eq!(h.named(&home, &lane, false), lane);
    assert_eq!(h.named(&lane, &home, false), lane);
    fs::remove_file(&lane).unwrap();
    assert_eq!(h.named(&home, &lane, false), home);
    assert_eq!(h.named(&lane, &home, false), home);

    let elsewhere = h.root.join("projects/folder/of/another/tool.jsonl");
    write(&elsewhere, "one\ntwo\n");
    assert_eq!(
        h.named(&home, &elsewhere, false),
        home,
        "no copy of this file"
    );
    fs::remove_file(&home).unwrap();
    assert_eq!(h.named(&home, &elsewhere, false), elsewhere);
}

#[test]
fn copies_that_went_apart_are_read_where_the_daemon_says_the_turn_runs() {
    let h = Homes::new("apart");
    let (home, lane) = (h.home(), h.lane(0));
    for (at_home, in_lane) in [
        ("one\nat home\n", "one\nin the lane, and a long one\n"),
        ("one\nat home, and a long one\n", "one\nin the lane\n"),
    ] {
        write(&home, at_home);
        write(&lane, in_lane);
        assert_eq!(standing(&home, &lane), Some(Standing::Apart));
        for (listed, told) in [(&home, &lane), (&lane, &home)] {
            assert_eq!(&h.named(listed, told, true), told, "its turn writes there");
            assert_eq!(h.named(listed, told, false), home, "no turn runs");
        }
        assert_eq!(
            h.now(Some(0)),
            Some(lane.clone()),
            "the daemon says the same"
        );
        assert_eq!(h.now(None), Some(home.clone()));
    }
}

#[test]
fn of_two_named_lanes_the_longer_is_read_in_either_order() {
    let h = Homes::new("lanes");
    write(&h.lane(0), "one\ntwo\nthree\n");
    write(&h.lane(1), "one\ntwo\n");
    for (listed, told) in [(h.lane(0), h.lane(1)), (h.lane(1), h.lane(0))] {
        assert_eq!(h.named(&listed, &told, false), h.lane(0));
    }
}

#[test]
fn of_two_named_lanes_the_one_of_the_running_turn_is_read_though_it_is_shorter() {
    let h = Homes::new("turn-lane");
    write(&h.home(), "one\nat home\n");
    write(&h.lane(0), "one\nan old turn, and a long one\n");
    write(&h.lane(1), "one\nnow\n");
    assert_eq!(h.named(&h.lane(0), &h.lane(1), true), h.lane(1));
    assert_eq!(h.named(&h.lane(0), &h.lane(1), false), h.home());
}

#[cfg(unix)]
#[test]
fn shared_sessions_are_never_a_lane_of_their_own() {
    let h = Homes::new("link");
    write(&h.home(), "one\n");
    fs::remove_dir(h.lanes[0].join("sessions")).unwrap();
    std::os::unix::fs::symlink(&h.shared, h.lanes[0].join("sessions")).unwrap();
    assert_eq!(real_sessions(&h.lanes[0]), None);
    assert_eq!(h.now(Some(0)), Some(h.home()));
}
