use super::autonomy::{
    direction, effective, from_config, from_phase, history, local, local_level, one_down,
    repo_level, set_local, Condition, Conditions, Direction, Level, SetError, KEEP,
};
use super::config::Config;
use notchling_engine::sessions::testutil::TempDir;

#[test]
fn levels_parse_and_order_from_ask_to_full() {
    assert_eq!(Level::parse(" Tiered "), Some(Level::Tiered));
    assert_eq!(Level::parse("FULL"), Some(Level::Full));
    assert_eq!(Level::parse("auto"), None);
    assert!(Level::Ask < Level::Tiered && Level::Tiered < Level::Full);
    assert_eq!(Level::default(), Level::Ask);
    for level in Level::ALL {
        assert_eq!(Level::parse(level.as_str()), Some(level));
    }
}

#[test]
fn direction_tells_a_raise_from_a_lowering() {
    assert_eq!(direction(Level::Ask, Level::Full), Direction::Raise);
    assert_eq!(direction(Level::Full, Level::Tiered), Direction::Lower);
    assert_eq!(direction(Level::Tiered, Level::Tiered), Direction::Same);
}

const MET: Conditions = Conditions {
    gate_pinned: true,
    merge_switch_on: true,
    shadow_compared: true,
};

#[test]
fn the_file_gives_tiered_at_phase_three_and_full_at_four() {
    let mut config = Config::defaults();
    for (phase, want) in [
        (0, Level::Ask),
        (1, Level::Ask),
        (2, Level::Ask),
        (3, Level::Tiered),
        (4, Level::Full),
    ] {
        config.phase = phase;
        assert_eq!(from_config(&config, &MET), want, "phase {phase}");
    }
}

#[test]
fn the_file_gives_ask_until_every_condition_of_point_five_is_met() {
    let mut config = Config::defaults();
    config.phase = 3;
    config.delivery_app_id = Some("123".into());
    assert_eq!(from_config(&config, &Conditions::default()), Level::Ask);
    assert_eq!(
        Conditions::default().missing(),
        Condition::ALL.to_vec(),
        "nothing is met until it is built"
    );
    for condition in Condition::ALL {
        let mut one_short = MET;
        match condition {
            Condition::GatePinned => one_short.gate_pinned = false,
            Condition::MergeSwitchOn => one_short.merge_switch_on = false,
            Condition::ShadowCompared => one_short.shadow_compared = false,
        }
        assert_eq!(one_short.missing(), vec![condition]);
        assert_eq!(repo_level(3, &one_short), Level::Ask, "{condition:?}");
        assert!(!condition.title().is_empty());
        assert!(!condition.key().is_empty());
    }
    assert_eq!(repo_level(3, &MET), Level::Tiered);
    assert_eq!(repo_level(2, &MET), Level::Ask);
}

#[test]
fn a_revert_drops_one_level() {
    assert_eq!(one_down(Level::Full), Level::Tiered);
    assert_eq!(one_down(Level::Tiered), Level::Ask);
    assert_eq!(one_down(Level::Ask), Level::Ask);
}

#[test]
fn the_effective_level_is_the_lower_one() {
    assert_eq!(effective(Some(Level::Tiered), Level::Full), Level::Tiered);
    assert_eq!(effective(Some(Level::Tiered), Level::Ask), Level::Ask);
    assert_eq!(effective(None, Level::Full), Level::Ask);
}

#[test]
fn a_project_with_nothing_kept_is_ask() {
    let tmp = TempDir::new("autonomy-empty");
    let data = tmp.path("data");
    assert_eq!(local(&data, "octo/hello").expect("read"), None);
    assert_eq!(local_level(&data, "octo/hello").expect("read"), Level::Ask);
    assert!(history(&data, None).expect("log").is_empty());
}

#[test]
fn a_level_is_kept_per_project_and_logged() {
    let tmp = TempDir::new("autonomy-set");
    let data = tmp.path("data");
    let change = set_local(&data, "Octo/Hello", Level::Tiered, None, "app", 10).expect("set");
    assert_eq!(change.from, Level::Ask);
    assert_eq!(change.to, Level::Tiered);
    assert_eq!(change.project, "octo/hello");
    set_local(&data, "octo/other", Level::Full, None, "app", 11).expect("set");
    set_local(
        &data,
        "octo/hello",
        Level::Ask,
        Some(Level::Tiered),
        "session-1",
        12,
    )
    .expect("lower");
    let kept = local(&data, "octo/hello").expect("read").expect("kept");
    assert_eq!(kept.level, Level::Ask);
    assert_eq!(kept.by, "session-1");
    assert_eq!(local_level(&data, "octo/other").expect("read"), Level::Full);
    let log = history(&data, Some("octo/hello")).expect("log");
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].to, Level::Ask);
    assert_eq!(history(&data, None).expect("log").len(), 3);
}

#[test]
fn a_change_from_a_level_that_moved_is_stale() {
    let tmp = TempDir::new("autonomy-stale");
    let data = tmp.path("data");
    set_local(&data, "octo/hello", Level::Full, None, "app", 1).expect("set");
    let err =
        set_local(&data, "octo/hello", Level::Ask, Some(Level::Tiered), "s", 2).expect_err("stale");
    assert_eq!(err, SetError::Stale(Level::Full));
    assert_eq!(local_level(&data, "octo/hello").expect("read"), Level::Full);
}

#[test]
fn the_log_keeps_only_the_newest_changes() {
    let tmp = TempDir::new("autonomy-keep");
    let data = tmp.path("data");
    for at in 0..(KEEP as u64 + 5) {
        let to = if at % 2 == 0 {
            Level::Tiered
        } else {
            Level::Ask
        };
        set_local(&data, "octo/hello", to, None, "app", at).expect("set");
    }
    let log = history(&data, None).expect("log");
    assert_eq!(log.len(), KEEP);
    assert_eq!(log[0].at, KEEP as u64 + 4);
}

#[test]
fn a_revert_drops_one_level_once_and_leaves_a_level_the_user_set_to_ask() {
    use super::autonomy::drop_once;
    let dir = TempDir::new("autonomy-drop-once");
    set_local(dir.root(), "o/n", Level::Tiered, None, "app", 1).unwrap();
    let change = drop_once(dir.root(), "o/n", Level::Tiered, "revert #1", 2)
        .unwrap()
        .expect("dropped");
    assert_eq!((change.from, change.to), (Level::Tiered, Level::Ask));
    set_local(dir.root(), "o/n", Level::Tiered, None, "app", 3).unwrap();
    assert!(drop_once(dir.root(), "o/n", Level::Tiered, "revert #1", 4)
        .unwrap()
        .is_none());
    assert_eq!(local_level(dir.root(), "o/n"), Ok(Level::Tiered));

    set_local(dir.root(), "o/n", Level::Ask, None, "app", 5).unwrap();
    drop_once(dir.root(), "o/n", Level::Tiered, "revert #2", 6).unwrap();
    assert_eq!(local(dir.root(), "o/n").unwrap().expect("entry").by, "app");
}

#[test]
fn phase_four_is_full_and_this_mac_still_holds_it_down() {
    assert_eq!(from_phase(4), Level::Full);
    assert_eq!(effective(Some(from_phase(4)), Level::Tiered), Level::Tiered);
    assert_eq!(repo_level(4, &MET), Level::Full);
    assert_eq!(repo_level(4, &Conditions::default()), Level::Ask);
}
