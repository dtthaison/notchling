use super::*;
use crate::checks_upgrades::card_item;
use crate::checks_upgrades::pull::Pulls;
use notchling_engine::inbox::ActionId;
use notchling_work::checks::config::{load_from, Loaded};
use notchling_work::checks::files::Probe;
use notchling_work::checks::upgrades;
use notchling_work::delivery::pull::{Failure, Opened};
use notchling_work::delivery::pull_tree::{TreeFile, TreePull};
use notchling_work::github::Repo;

struct OneFile;

impl Pulls for OneFile {
    fn configuration(&self, _: &Path, _: &str) -> Result<Loaded, String> {
        Ok(load_from(None, &|_| Probe::Missing))
    }

    fn changes(&self, _: &Path, head: &str) -> Result<(String, Vec<TreeFile>), String> {
        let file = TreeFile {
            path: "new.txt".to_string(),
            mode: "100644".to_string(),
            bytes: Some(b"x".to_vec()),
        };
        Ok((head.to_string(), vec![file]))
    }

    fn open(&self, _: &Repo, _: &TreePull) -> Result<Opened, Failure> {
        Err(Failure::Github("nobody_asked"))
    }
}

impl Rig {
    fn finished(&self, project: &Path, at: usize, folder: &Path) {
        committed(folder);
        self.record(project, at, JobState::Filled, folder);
        let store = self.checks.upgrades.jobs.as_ref().unwrap();
        let headed = store.put(&text(project), &jobs()[at], |row| {
            row.builder.as_mut().unwrap().head = Some("a".repeat(40));
            Ok(())
        });
        headed.expect("a head");
    }

    fn packages(&self) -> Vec<PathBuf> {
        let trees = self.trees.iter().zip(["one", "two", "three"]);
        let add = |(tree, word): (&PathBuf, &str)| {
            let package = tree.join("added");
            write_checks(&package, &saying(word));
            package
        };
        trees.map(add).collect()
    }

    fn listed_offers(&self, folder: &Path) -> Vec<Value> {
        let args = json!({"path": text(folder)});
        let listed = self
            .asks
            .call(&agent_caller(), ops::CHECKS_OFFERS_LIST, &args)
            .expect("offers");
        listed["offers"].as_array().unwrap().clone()
    }

    fn hash(&self, folder: &Path) -> String {
        let config = self.config(folder);
        config["sets"][0]["hash"].as_str().unwrap().to_string()
    }
}

#[test]
fn an_approval_a_run_used_is_the_newest_again() {
    let r = rig("used", Some(FILE));
    let (one, two) = (r.trees[0].clone(), r.trees[1].clone());
    write_checks(&one, &saying("one"));
    write_checks(&two, &saying("two"));
    r.approve(&one);
    r.approve(&two);
    let newest = || r.checks.sets.approvals_ref().unwrap().all()[0].hash.clone();
    assert_eq!(newest(), r.hash(&two));
    r.checks.sets.sandbox.store(true, Ordering::SeqCst);
    let args = json!({"path": text(&one)});
    let run = r.checks.call(&app_caller(), ops::CHECKS_RUN, &args);
    run.expect("it runs");
    assert_eq!(newest(), r.hash(&one));
}

#[test]
fn a_package_only_worktrees_have_gets_one_card_and_not_now_covers_them_all() {
    let r = rig("package-once", Some(FILE));
    r.set_up(&r.main);
    let mut packages = r.packages();
    let first = r.asks.offer_tick(&packages);
    assert_eq!(first.len(), 1, "{first:?}");
    for _ in 0..packages.len() {
        packages.rotate_left(1);
        assert!(r.asks.offer_tick(&packages).is_empty());
        let open: Vec<String> = r.open_offers().into_iter().map(|i| i.id).collect();
        assert_eq!(open, first);
    }
    for package in &packages {
        let listed = r.listed_offers(package);
        assert_eq!(listed.len(), 1, "{package:?}");
        assert_eq!(listed[0]["project"], json!(text(&packages[0])));
        assert_eq!(listed[0]["missing"]["sets"], json!(["fast"]));
    }
    r.inbox
        .decide(&first[0], ActionId::Choice2, "mac")
        .expect("not now");
    std::fs::remove_dir_all(&r.trees[0]).unwrap();
    for _ in 0..2 {
        assert!(r.asks.offer_tick(&packages[1..]).is_empty());
    }
    assert!(r.open_offers().is_empty());
}

#[test]
fn the_card_of_a_package_follows_when_the_worktree_it_named_is_deleted() {
    let r = rig("package-follows", Some(FILE));
    r.set_up(&r.main);
    let packages = r.packages();
    let first = r.asks.offer_tick(&packages);
    std::fs::remove_dir_all(&r.trees[0]).unwrap();
    let second = r.asks.offer_tick(&packages[1..]);
    assert_eq!((first.len(), second.len()), (1, 1));
    let open = r.open_offers();
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0].id, second[0]);
    assert!(open[0].detail.contains(&text(&packages[1])));
}

#[test]
fn a_not_now_an_older_version_kept_for_a_worktrees_package_covers_the_others() {
    let r = rig("package-older", Some(FILE));
    r.set_up(&r.main);
    let packages = r.packages();
    let tree = r.trees[0].clone();
    r.as_its_own_folder(&tree, || {
        let card = r.asks.offer_tick(&packages[..1]);
        r.inbox
            .decide(&card[0], ActionId::Choice2, "mac")
            .expect("not now");
    });
    assert!(r.asks.offer_tick(&packages).is_empty());
    assert!(r.asks.offer_tick(&packages[1..]).is_empty());
    assert!(r.open_offers().is_empty());
}

#[test]
fn what_was_approved_in_a_worktree_is_found_at_start_while_sessions_are_off() {
    let r = rig("at-start", Some(FILE));
    let tree = r.trees[0].clone();
    r.as_its_own_folder(&tree, || r.set_up(&tree));
    assert_eq!(r.state(&r.main), "not_approved");
    let checks = Arc::downgrade(&r.checks);
    crate::checks_turn_end::spawn_watch(checks, Arc::new(Vec::new), Arc::new(Vec::new));
    wait_for("the approval moved", || r.state(&r.main) == "approved");
    assert_eq!(r.state(&tree), "approved");
}

#[test]
fn a_finished_upgrade_that_moves_asks_once_more_under_the_project() {
    let r = rig("card-again", Some(FILE));
    let origin = "https://github.com/o/r.git";
    git(&r.main, &["remote", "add", "origin", origin]);
    r.checks.link_pulls(Arc::new(OneFile));
    let (first, second, quiet) = (
        r.checkout("first"),
        r.checkout("second"),
        r.checkout("quiet"),
    );
    r.finished(&r.trees[0], 0, &first);
    r.finished(&r.trees[1], 0, &second);
    r.finished(&r.trees[0], 1, &quiet);
    let old = [
        r.offer_pull(&r.trees[0], 0, "first"),
        r.offer_pull(&r.trees[1], 0, "second"),
    ];
    r.asks.offer_tick(&[]);
    assert!(old.iter().all(|card| !r.open_item(card)));
    let card = |at: usize| pull_card_id(&text(&r.main), &jobs()[at].id);
    assert!(r.open_item(&card(0)));
    assert!(!r.open_item(&card(1)), "nobody had asked about this one");
    let shown = r.inbox.own_item(&card(0)).unwrap();
    assert!(shown.detail.contains("first") && shown.detail.contains(&text(&r.main)));
    r.inbox
        .decide(&card(0), ActionId::Choice2, "mac")
        .expect("not now");
    r.asks.offer_tick(&[]);
    assert!(!r.open_item(&card(0)));
}

#[test]
fn work_in_a_folder_the_user_deleted_is_no_longer_named() {
    let r = rig("place-gone", Some(FILE));
    let (first, second) = (r.checkout("first"), r.checkout("second"));
    r.finished(&r.trees[0], 0, &first);
    r.finished(&r.trees[1], 0, &second);
    r.asks.offer_tick(&[]);
    let note = r.upgrades()[0]["error"].clone();
    assert!(note.as_str().unwrap().contains(&text(&second)), "{note}");
    std::fs::remove_dir_all(&second).unwrap();
    assert!(r.upgrades()[0]["error"].is_null(), "{:?}", r.upgrades());
}

#[test]
fn an_empty_checkout_stays_while_nobody_can_say_who_is_in_it() {
    let unread = rig_without_programs("unread", Some(FILE));
    unread.checks.link_programs(Pids::of(Vec::new));
    for r in [rig_without_programs("unlinked", Some(FILE)), unread] {
        let empty = r.checkout("empty");
        r.record(&r.trees[0], 0, JobState::Unfilled, &empty);
        r.asks.offer_tick(&[]);
        assert!(empty.is_dir() && r.has_branch("empty"));
        assert_eq!(r.recorded(), [(jobs()[0].id.clone(), text(&r.main))]);
    }
}

#[test]
fn a_record_stays_when_git_cannot_say_whether_its_branch_is_there() {
    let r = rig("git-fails", Some(FILE));
    let tried = r.checkout("tried");
    committed(&tried);
    r.record(&r.trees[0], 0, JobState::Failed, &tried);
    std::fs::remove_dir_all(&tried).unwrap();
    let config = r.main.join(".git/config");
    let good = std::fs::read(&config).unwrap();
    std::fs::write(&config, "[core\n").unwrap();
    r.asks.offer_tick(&[]);
    std::fs::write(&config, good).unwrap();
    assert!(r.has_branch("tried"));
    assert_eq!(r.recorded(), [(jobs()[0].id.clone(), text(&r.main))]);
}

#[test]
fn a_card_whose_record_moved_away_before_a_crash_is_withdrawn() {
    let r = rig("dead-card", Some(FILE));
    let done = r.checkout("done");
    r.finished(&r.main, 0, &done);
    let (tree, main) = (r.trees[0].clone(), r.main.clone());
    let dead = r.offer_pull(&tree, 0, "done");
    let asked = card_item(&jobs()[1], &text(&tree), now());
    let asked_id = asked.id.clone();
    r.inbox.raise(asked, None);
    let mut review = pull_card(&jobs()[0], &text(&tree), "done", 1, now());
    review.id = format!("{dead}:review:fast");
    let review_id = review.id.clone();
    r.inbox.raise(review, None);
    let live = r.offer_pull(&main, 0, "done");
    let store = r.checks.upgrades.data_dir.clone().unwrap();
    let store = store.join(upgrades::FILE);
    let good = std::fs::read(&store).unwrap();
    std::fs::write(&store, "half").unwrap();
    r.asks.offer_tick(&[]);
    assert!(r.open_item(&dead) && r.open_item(&asked_id) && r.open_item(&live));
    std::fs::write(&store, good).unwrap();
    r.asks.offer_tick(&[]);
    assert!(!r.open_item(&dead) && !r.open_item(&asked_id));
    assert!(r.open_item(&live) && r.open_item(&review_id));
}
