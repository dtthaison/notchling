use super::*;
use notchling_engine::delivery::config;

fn config_of(text: &str) -> Config {
    config::load(Some(text)).config
}

fn triggers(answer: BotState) -> BotTriggers {
    Arc::new(move |repo, bot| {
        assert_eq!(repo, "acme/site");
        assert_eq!(bot, VERIFIER);
        answer.clone()
    })
}

#[test]
fn a_required_repro_check_from_a_verifier_with_no_trigger_is_named() {
    let repo = Repo::parse("acme/site").unwrap();
    let config = config_of(r#"{"version":1,"approvers":["a"]}"#);
    assert_eq!(config.bug_repro.check, "repro");
    let waiting = untriggered(Some(&triggers(BotState::Off)), &repo, &config).expect("named");
    assert_eq!(waiting[0]["check"], "repro");
    assert_eq!(waiting[0]["bot"], VERIFIER);
    assert_eq!(waiting[0]["why"], NO_TRIGGER);
    assert!(untriggered(Some(&triggers(BotState::Running)), &repo, &config).is_none());
    assert!(untriggered(Some(&triggers(BotState::Missing)), &repo, &config).is_none());
    assert!(untriggered(None, &repo, &config).is_none());
}

#[test]
fn a_verifier_that_cannot_post_the_check_says_why() {
    let repo = Repo::parse("acme/site").unwrap();
    let config = config_of(r#"{"version":1,"approvers":["a"]}"#);
    let state = BotState::Waiting("missing_permission".to_string());
    let waiting = untriggered(Some(&triggers(state)), &repo, &config).expect("named");
    assert_eq!(waiting[0]["check"], "repro");
    assert_eq!(waiting[0]["why"], CANNOT_POST);
    assert_eq!(waiting[0]["reason"], "missing_permission");
}

#[test]
fn the_verifier_runs_hourly_and_only_an_on_verify_heads_trigger_posts_the_check() {
    use notchling_engine::bots::templates;
    use notchling_engine::bots::TriggerKind;
    assert!(templates::bot_runs(VERIFIER));
    let mut triggers = templates::verifier().triggers("site", 0);
    assert_eq!(triggers.len(), 1);
    assert_eq!(triggers[0].recipe, templates::VERIFY_HEADS_RECIPE);
    assert!(matches!(&triggers[0].kind, TriggerKind::Cron { expr, .. } if expr == "0 * * * *"));
    assert!(posts_checks(VERIFIER, &triggers));
    triggers[0].on = false;
    assert!(!posts_checks(VERIFIER, &triggers));
    triggers[0].on = true;
    triggers[0].recipe = "other".into();
    assert!(!posts_checks(VERIFIER, &triggers));
    assert!(posts_checks("reviewer", &triggers));
    assert!(!posts_checks(VERIFIER, &[]));
}
