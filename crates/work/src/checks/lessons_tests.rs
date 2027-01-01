use super::*;
use crate::checks::files::MemFiles;
use crate::checks::upgrades::job;
use crate::checks::{scan, NoSpawn};

const T0: i64 = 1_800_000_000_000;
const FMT: &str = "rust.rustfmt";

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-lessons-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn two_stacks() -> Scorecard {
    let files = MemFiles::new(&[
        ("core/Cargo.toml", "[package]\nname = \"core\"\n"),
        ("core/rustfmt.toml", "max_width = 100\n"),
        ("web/package.json", "{\"name\": \"web\"}"),
    ]);
    scan("shop", &files, &NoSpawn)
}

fn off(project: &str, lesson: &str, rev: u32, why: &str) -> Off {
    Off {
        project: project.to_string(),
        lesson: lesson.to_string(),
        rev,
        reason: why.to_string(),
        at_ms: T0,
        by_agent: false,
    }
}

fn state_of(rows: &[Lesson], id: &str) -> Option<State> {
    rows.iter().find(|l| l.job.id == id).map(|l| l.state)
}

#[test]
fn a_project_with_two_stacks_has_lessons_on_offered_and_off() {
    let card = two_stacks();
    let rows = of_card(&card, &[off("shop", "ts.strict", 1, "later")]);
    assert_eq!(state_of(&rows, FMT), Some(State::On));
    assert_eq!(state_of(&rows, "ts.prettier"), Some(State::Offered));
    assert_eq!(state_of(&rows, "ts.strict"), Some(State::Off));
    assert_eq!(state_of(&rows, "agents.index-file"), Some(State::Offered));
    assert!(rows.iter().all(|l| !l.job.id.starts_with("go.")));
    let strict = rows.iter().find(|l| l.job.id == "ts.strict").unwrap();
    assert_eq!(strict.off.as_ref().unwrap().reason, "later");
}

#[test]
fn files_that_have_it_are_on_whatever_was_said() {
    let rows = of_card(&two_stacks(), &[off("shop", FMT, 1, "no")]);
    let fmt = rows.iter().find(|l| l.job.id == FMT).unwrap();
    assert_eq!((fmt.state, fmt.off.as_ref()), (State::On, None));
}

#[test]
fn a_cut_file_list_is_never_read_as_on_or_offered() {
    let card = Scorecard {
        files_cut: true,
        ..two_stacks()
    };
    let rows = of_card(&card, &[off("shop", "ts.strict", 1, "later")]);
    assert_eq!(state_of(&rows, FMT), Some(State::Unknown));
    assert_eq!(state_of(&rows, "ts.prettier"), Some(State::Unknown));
    assert_eq!(state_of(&rows, "ts.strict"), Some(State::Off));
}

#[test]
fn files_that_cant_be_read_leave_every_lesson_unknown_but_the_off_ones() {
    let rows = unread(&[Stack::Rust], &[off("shop", FMT, 1, "no")]);
    assert_eq!(state_of(&rows, FMT), Some(State::Off));
    assert_eq!(state_of(&rows, "rust.cargo-deny"), Some(State::Unknown));
    assert_eq!(state_of(&rows, "agents.rules"), Some(State::Unknown));
    assert_eq!(state_of(&rows, "ts.strict"), None);
}

#[test]
fn a_higher_rev_is_offered_again_with_the_old_reason() {
    let card = two_stacks();
    let first = job("ts.strict").unwrap();
    let next = Job {
        rev: first.rev + 1,
        ..first.clone()
    };
    let said = off("shop", "ts.strict", first.rev, "too much work");
    assert_eq!(state(first, &card, Some(&said)), Some(State::Off));
    assert_eq!(state(&next, &card, Some(&said)), Some(State::Offered));
    let again = Off {
        rev: next.rev,
        ..said
    };
    assert_eq!(state(&next, &card, Some(&again)), Some(State::Off));
    let older = [off("shop", "ts.strict", 0, "too much work")];
    let rows = of_card(&card, &older);
    let strict = rows.iter().find(|l| l.job.id == "ts.strict").unwrap();
    assert_eq!(strict.state, State::Offered);
    assert_eq!(strict.off.as_ref().unwrap().reason, "too much work");
}

#[test]
fn an_off_lasts_and_belongs_to_one_project() {
    let dir = temp("lasts");
    let offs = Offs::new(&dir);
    assert_eq!(offs.set(off("shop", FMT, 1, "no")), Ok(None));
    let before = offs.set(off("shop", FMT, 2, "still no"));
    assert_eq!(before, Ok(Some(off("shop", FMT, 1, "no"))));
    offs.set(off("blog", "ts.strict", 1, "later")).unwrap();
    let kept = Offs::new(&dir);
    assert_eq!(
        kept.of("shop").unwrap(),
        vec![off("shop", FMT, 2, "still no")]
    );
    assert!(kept.of("other").unwrap().is_empty());
    assert!(kept.remove("blog", FMT).unwrap().is_none());
    assert_eq!(
        kept.remove("shop", FMT).unwrap().unwrap().reason,
        "still no"
    );
    assert!(Offs::new(&dir).of("shop").unwrap().is_empty());
    assert_eq!(Offs::new(&dir).of("blog").unwrap().len(), 1);
}

#[test]
fn a_row_saved_without_a_rev_counts_as_the_first() {
    let dir = temp("old");
    let file = dir.join(FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let text = r#"[{"project":"shop","lesson":"ts.strict","reason":"later","atMs":5}]"#;
    std::fs::write(&file, text).unwrap();
    let rows = Offs::new(&dir).of("shop").unwrap();
    assert_eq!(rows[0].rev, 1);
    assert!(rows[0].holds(job("ts.strict").unwrap()));
}

#[test]
fn a_damaged_file_says_so_and_is_left_as_it_is() {
    let dir = temp("damaged");
    let offs = Offs::new(&dir);
    offs.set(off("shop", FMT, 1, "no")).unwrap();
    let file = dir.join(FILE);
    std::fs::write(&file, "[{\"project\": \"shop\", ").unwrap();
    assert!(offs.of("shop").unwrap_err().contains("left as it is"));
    assert!(offs.set(off("shop", "ts.strict", 1, "no")).is_err());
    assert!(offs.remove("shop", FMT).is_err());
    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(after, "[{\"project\": \"shop\", ");
}

#[test]
fn a_reason_is_one_plain_line_of_at_most_200_characters() {
    assert_eq!(reason(" \n\t\u{200B}"), None);
    assert_eq!(
        reason("not\nnow,\r\n  \u{1b}[31mmaybe\u{202E} later").unwrap(),
        "not now, [31mmaybe later"
    );
    let marked = "<b>no</b> { $name } **x** `rm -rf`";
    assert_eq!(reason(marked).unwrap(), marked);
    let long = reason(&"ơ".repeat(900)).unwrap();
    assert_eq!(long.chars().count(), MAX_REASON);
    assert!(!long.contains('\n'));
}
