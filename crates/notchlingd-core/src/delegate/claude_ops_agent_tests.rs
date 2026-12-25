use super::*;

fn ask_as_agent(s: &Setup, args: Value) -> Value {
    let names = Names {
        agent: true,
        public: &|raw| Some(format!("acct-{raw}")),
    };
    s.ops.account_as(&names, &args, Some(CLI), T0).unwrap()
}

#[test]
fn an_agent_gets_the_masked_name_and_the_job_keeps_the_real_account() {
    let s = setup("agent", vec![lane("b")], &["b"]);
    for account in ["auto", "acct-b", "b@x.com", "b"] {
        let reply = ask_as_agent(&s, json!({"account": account}));
        assert_eq!(reply["id"], "acct-b");
        assert_eq!(reply["email"], "b***@x***.com");
        assert_eq!(reply["masked"], true);
        assert_eq!(reply["configDir"], "/lanes/b/");
        assert!(!reply.to_string().contains("b@x.com"), "{reply}");
        let job = reply["job"].as_str().unwrap();
        let held = s.jobs().into_iter().find(|j| j.id == job).unwrap();
        assert_eq!(
            (held.account.as_str(), held.email.as_str()),
            ("b", "b@x.com")
        );
        s.done(job, T0).unwrap();
    }
    let logged = std::fs::read_to_string(claude_log::path(&s.dir)).unwrap();
    assert!(logged.contains("b@x.com"));
    let typed = s.account(json!({"account": "b"}), T0);
    assert_eq!(
        (&typed["id"], &typed["email"]),
        (&json!("b"), &json!("b@x.com"))
    );
    assert!(typed.get("masked").is_none());
}

#[test]
fn an_agent_gets_the_same_answer_for_an_account_that_is_off_and_an_unknown_one() {
    let s = setup("agent-off", vec![], &["b", "c"]);
    let refusal = |name: &str| {
        let reply = ask_as_agent(&s, json!({"account": name}));
        assert_eq!(reply["refused"]["code"], "unknown_account");
        let refused = &reply["refused"];
        let message = refused["message"].as_str().unwrap();
        assert!(message.contains(&format!(" {name}.")), "{message}");
        (
            message.replace(&format!(" {name}."), " X."),
            refused["ask"].clone(),
        )
    };
    assert_eq!(refusal("a@x.com"), refusal("nobody@x.com"));
    assert_eq!(refusal("a"), refusal("acct-a"));
    let signed_out = ask_as_agent(&s, json!({"account": "acct-c"}));
    assert_eq!(signed_out["refused"]["code"], "signed_out");
    let text = signed_out.to_string();
    assert!(
        text.contains("c***@x***.com") && !text.contains("c@x.com"),
        "{text}"
    );
    assert!(s.jobs().is_empty());
}

#[test]
fn an_agent_is_not_told_that_there_are_more_accounts() {
    let more = notchling_locale::delegate::CLAUDE_MORE.get();
    let s = setup("agent-none", vec![], &[]);
    assert!(s.account(json!({}), T0).to_string().contains(more));
    let reply = ask_as_agent(&s, json!({}));
    assert_eq!(reply["refused"]["code"], "switch_off");
    assert!(!reply.to_string().contains(more), "{reply}");
}

#[test]
fn a_masked_name_an_older_command_recorded_still_picks_its_account() {
    let s = setup("agent-old", vec![lane("b")], &["b"]);
    let reply = ask_as_agent(&s, json!({"account": "b***@x***.com"}));
    assert_eq!(reply["id"], "acct-b", "{reply}");
    let s = setup("agent-old-user", vec![lane("b")], &["b"]);
    let typed = s.account(json!({"account": "b***@x***.com"}), T0);
    assert_eq!(typed["id"], "b", "{typed}");
    assert_eq!(typed["email"], "b@x.com");
}
