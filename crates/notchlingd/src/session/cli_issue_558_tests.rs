use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn reply_as_text_and_as_command_set_their_fields() {
    let text = parse(&words(&["reply", "abc", "/approve c1", "--as-text"])).unwrap();
    assert_eq!(text.verb.op(), ops::SESSION_SAY);
    assert_eq!(
        request_body(&text),
        json!({"id": "abc", "text": "/approve c1", "asText": true, "consent": {}})
    );
    let command = parse(&words(&["reply", "abc", "/approve c1", "--as-command"])).unwrap();
    assert_eq!(
        request_body(&command),
        json!({"id": "abc", "text": "/approve c1", "asCommand": true, "consent": {}})
    );
    let plain = parse(&words(&["reply", "abc", "/compact"])).unwrap();
    assert!(request_body(&plain).get("asText").is_none());
    assert!(request_body(&plain).get("asCommand").is_none());
}

#[test]
fn as_text_and_as_command_only_go_with_reply_and_not_together() {
    assert!(parse(&words(&["reply", "abc", "x", "--as-text", "--as-command"])).is_err());
    for flag in ["--as-text", "--as-command"] {
        assert!(parse(&words(&["stop", "abc", flag])).is_err(), "{flag}");
        assert!(
            parse(&words(&["new", "/work/app", flag])).is_err(),
            "{flag}"
        );
    }
}
