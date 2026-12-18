use super::*;
use notchling_engine::delivery::config;

fn config_of(text: &str) -> Config {
    config::load(Some(text)).config
}

fn triggers(answer: Option<bool>) -> BotTriggers {
    Arc::new(move |repo, bot| {
        assert_eq!(repo, "acme/site");
        assert_eq!(bot, VERIFIER);
        answer
    })
}

#[test]
fn a_required_repro_check_from_a_verifier_with_no_trigger_is_named() {
    let repo = Repo::parse("acme/site").unwrap();
    let config = config_of(r#"{"version":1,"approvers":["a"]}"#);
    assert_eq!(config.bug_repro.check, "repro");
    let waiting = untriggered(Some(&triggers(Some(false))), &repo, &config).expect("named");
    assert_eq!(waiting[0]["check"], "repro");
    assert_eq!(waiting[0]["bot"], VERIFIER);
    assert_eq!(waiting[0]["why"], NO_TRIGGER);
    assert!(untriggered(Some(&triggers(Some(true))), &repo, &config).is_none());
    assert!(untriggered(Some(&triggers(None)), &repo, &config).is_none());
    assert!(untriggered(None, &repo, &config).is_none());
}
