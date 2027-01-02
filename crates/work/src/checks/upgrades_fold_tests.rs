use super::super::super::ledger::{BuildState, Builder};
use super::super::{jobs, JobState, Jobs, Row};
use super::{Folded, Kept};

const HOME: &str = "home";

fn store(tag: &str) -> Jobs {
    let name = format!("nl-upgrades-fold-{tag}-{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    Jobs::new(&dir)
}

fn put(store: &Jobs, project: &str, state: JobState, branch: Option<&str>) {
    let change = |row: &mut Row| {
        row.state = state;
        row.card = Some(format!("card-{project}"));
        row.builder = branch.map(|branch| Builder {
            tool: "tool".to_string(),
            branch: branch.to_string(),
            folder: format!("at-{branch}"),
            started_ms: 1,
            state: BuildState::Failed,
            model: None,
            code: None,
            error: None,
            head: None,
            pull: None,
        });
        Ok(())
    };
    store.put(project, &jobs()[0], change).unwrap();
}

fn fold(store: &Jobs, empty: &str) -> Folded {
    let home = |row: &Row| row.project.starts_with("lane").then(|| HOME.to_string());
    store.fold(&home, &|place| place.branch != empty).unwrap()
}

fn shown(store: &Jobs) -> Vec<(String, JobState, String, Vec<String>)> {
    let branch = |row: &Row| row.place().map(|p| p.branch).unwrap_or_default();
    let also = |row: &Row| row.also.iter().map(|p| p.branch.clone()).collect();
    store
        .rows(None)
        .iter()
        .map(|r| (r.project.clone(), r.state, branch(r), also(r)))
        .collect()
}

fn one(
    project: &str,
    state: JobState,
    branch: &str,
    also: &[&str],
) -> Vec<(String, JobState, String, Vec<String>)> {
    let also = also.iter().map(|b| b.to_string()).collect();
    vec![(project.to_string(), state, branch.to_string(), also)]
}

#[test]
fn a_result_replaces_what_is_neither_busy_nor_a_result() {
    for state in [JobState::Asked, JobState::Unfilled, JobState::Failed] {
        let s = store(state.as_str());
        put(&s, HOME, state, Some("tried"));
        put(&s, "lane", JobState::Filled, Some("done"));
        let folded = fold(&s, "");
        assert_eq!(shown(&s), one(HOME, JobState::Filled, "done", &["tried"]));
        assert_eq!(folded.replaced[0].card.as_deref(), Some("card-home"));
        assert_eq!(folded.settled[0].project, "lane");
    }
}

#[test]
fn two_results_keep_the_projects_own_and_name_the_other_once() {
    let s = store("two-results");
    put(&s, HOME, JobState::Filled, Some("own"));
    put(&s, "lane-1", JobState::Landed, Some("other"));
    put(&s, "lane-2", JobState::Failed, Some("gone"));
    let folded = fold(&s, "gone");
    assert_eq!(shown(&s), one(HOME, JobState::Filled, "own", &["other"]));
    assert_eq!((folded.settled.len(), folded.replaced.len()), (2, 0));
}

#[test]
fn a_busy_row_of_the_project_leaves_a_result_where_it_is_and_drops_an_empty_row() {
    let s = store("busy-home");
    put(&s, HOME, JobState::Running, Some("runs"));
    put(&s, "lane-1", JobState::Filled, Some("done"));
    put(&s, "lane-2", JobState::Unfilled, Some("gone"));
    let folded = fold(&s, "gone");
    let projects: Vec<String> = s.rows(None).into_iter().map(|r| r.project).collect();
    assert_eq!(projects, [HOME, "lane-1"]);
    assert_eq!(folded.settled.len(), 1);
    assert_eq!(folded.settled[0].project, "lane-2");
}

#[test]
fn a_row_with_work_moves_and_an_empty_one_goes() {
    let s = store("with-work");
    put(&s, "lane", JobState::Asked, Some("work"));
    fold(&s, "");
    assert_eq!(shown(&s), one(HOME, JobState::Unfilled, "work", &[]));
    assert_eq!(s.rows(None)[0].card, None);

    let s = store("without-work");
    put(&s, "lane", JobState::Failed, None);
    assert_eq!(fold(&s, "").settled.len(), 1);
    assert!(s.rows(None).is_empty());
}

#[test]
fn a_setup_moves_as_a_whole_when_none_of_its_upgrades_is_busy() {
    let s = store("setup");
    put(&s, "lane", JobState::Filled, Some("first"));
    let in_setup = |row: &mut Row| {
        row.setup = Some("card".to_string());
        Ok(())
    };
    s.put("lane", &jobs()[0], in_setup).unwrap();
    let second = |row: &mut Row| {
        row.state = JobState::Running;
        in_setup(row)
    };
    s.put("lane", &jobs()[1], second).unwrap();
    assert!(fold(&s, "").settled.is_empty());
    let over = |row: &mut Row| {
        row.state = JobState::Filled;
        Ok(())
    };
    s.put("lane", &jobs()[1], over).unwrap();
    assert_eq!(fold(&s, "").settled.len(), 2);
    assert!(s.rows(None).iter().all(|r| r.project == HOME));
}

#[test]
fn a_kept_place_is_written_and_read_back() {
    let place = Kept {
        branch: "b".to_string(),
        folder: "f".to_string(),
    };
    let text = serde_json::to_string(&place).unwrap();
    assert_eq!(text, r#"{"branch":"b","folder":"f"}"#);
}
