use super::*;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

fn change(line: &str) -> Result<Change, String> {
    change_of(&scan(&words(line), USAGE, &[]).unwrap())
}

#[test]
fn only_a_verb_goes_to_the_change_commands() {
    assert!(wants(&words("edit o1 hi --reason ok")));
    assert!(wants(&words("discard s1")));
    assert!(!wants(&words("--json")));
    assert!(!wants(&[]));
    assert!(!wants(&words("send o1")));
}

#[test]
fn each_verb_builds_the_body_of_its_op() {
    let edit = change("edit o1 better --reason typo").unwrap();
    assert_eq!(edit.verb.op(), ops::OUTBOX_EDIT);
    assert_eq!(edit.body["id"], "o1");
    assert_eq!(edit.body["text"], "better");
    assert_eq!(edit.body["consent"]["reason"], "typo");
    let remove = change("remove o2 --reason gone").unwrap();
    assert_eq!(remove.verb.op(), ops::OUTBOX_REMOVE);
    assert_eq!(remove.body["id"], "o2");
    let hold = change("hold o3 on --reason wait").unwrap();
    assert_eq!(hold.verb.op(), ops::OUTBOX_HOLD);
    assert_eq!(hold.body["on"], json!(true));
    let release = change("hold o3 off --reason go").unwrap();
    assert_eq!(release.body["on"], json!(false));
    let resend = change("resend o4 --reason again").unwrap();
    assert_eq!(resend.verb.op(), ops::OUTBOX_RESEND);
    let discard = change("discard s1 --reason clear").unwrap();
    assert_eq!(discard.verb.op(), ops::OUTBOX_DISCARD);
    assert_eq!(discard.body["session"], "s1");
    assert!(discard.body.get("id").is_none());
}

#[test]
fn the_consent_flags_and_a_dry_run_go_in_the_body() {
    let c =
        change("remove o1 --reason r --key k1 --expires-in 60 --retry-of c9 --dry-run").unwrap();
    assert_eq!(c.body["consent"]["key"], "k1");
    assert_eq!(c.body["consent"]["expiresInMs"], json!(60_000));
    assert_eq!(c.body["consent"]["retryOf"], "c9");
    assert_eq!(c.body["dryRun"], json!(true));
    let plain = change("remove o1 --reason r").unwrap();
    assert!(plain.body.get("dryRun").is_none());
}

#[test]
fn a_wrong_command_line_is_refused() {
    assert!(change("remove o1").unwrap_err().contains("--reason"));
    assert!(change("hold o1 maybe --reason r").is_err());
    assert!(change("hold o1 --reason r").is_err());
    assert!(change("edit o1 --reason r").is_err());
    assert!(change("remove o1 o2 --reason r").is_err());
    assert!(change("discard --reason r").is_err());
    assert!(scan(&words("remove o1 --sent"), USAGE, &[]).is_err());
}

#[test]
fn a_free_change_says_what_changed_and_never_that_the_user_agreed() {
    for line in [
        "edit o1 x --reason r",
        "remove o1 --reason r",
        "hold o1 on --reason r",
        "hold o1 off --reason r",
        "resend o1 --reason r",
        "discard s1 --reason r",
    ] {
        let c = change(line).unwrap();
        let said = done_line(&c, true);
        assert!(!said.contains("user"), "{said}");
        assert!(said.contains(&c.target), "{said}");
        let asked = done_line(&c, false);
        assert!(asked.contains("(the user said yes)"), "{asked}");
    }
    let held = done_line(&change("hold o1 on --reason r").unwrap(), true);
    let released = done_line(&change("hold o1 off --reason r").unwrap(), true);
    assert_ne!(held, released);
}

#[test]
fn a_dry_run_says_nothing_changed() {
    let free = dry_line(&json!({"dryRun": true, "free": true, "state": "dry_run"}));
    let ask = dry_line(&json!({"dryRun": true, "would": "ask"}));
    assert!(free.starts_with("Nothing changed"), "{free}");
    assert!(ask.starts_with("Nothing changed"), "{ask}");
    assert!(free.contains("at once"));
    assert!(ask.contains("card"));
}
