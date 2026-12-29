use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn new_takes_account_for_codex_and_refuses_it_for_other_tools() {
    let ok = parse(&words(&[
        "new",
        "work/app",
        "--tool",
        "codex",
        "--account",
        "acct-1111111111111111",
        "--message",
        "start here",
    ]))
    .unwrap();
    assert_eq!(ok.verb, Verb::New);
    assert_eq!(
        request_body(&ok),
        json!({
            "folder": "work/app",
            "tool": "codex",
            "account": "acct-1111111111111111",
            "message": "start here",
            "consent": {},
        })
    );

    for tool in ["claude", "agy", "agent"] {
        let mut args = vec![
            "new",
            "work/app",
            "--tool",
            tool,
            "--account",
            "acct-1111111111111111",
            "--message",
            "start here",
        ];
        if tool == "agent" {
            args.extend(["--model", "m1"]);
        }
        assert!(
            parse(&words(&args)).is_err(),
            "{tool} must refuse --account"
        );
    }
}
