use super::outputs_scan::{self as scan, MASK};
use serde_json::value::RawValue;

fn token() -> String {
    format!("ghp_{}", "a1B2".repeat(9))
}

fn kept(before: &str, after: &str) -> (String, u32) {
    (format!("{before}{MASK}{after}"), 1)
}

#[test]
fn masking_behind_an_escape_leaves_the_rest_of_the_log_as_it_was_written() {
    let token = token();
    let before = r"saved C:\new\table, matched \bword\b and x\n";
    let after = "\nand C:\\temp\\next\n";
    let held = format!("{before}{token}{after}");
    assert_eq!(scan::mask(&held), kept(before, after));
}

#[test]
fn a_secret_split_by_an_escape_is_masked_where_it_stands() {
    let token = token();
    let (head, tail) = token.split_at(12);
    let tail = &tail[1..];
    let before = r"C:\new\table \b ";
    let after = r" \d+";
    let held = format!(r"{before}{head}\u0061{tail}{after}");
    assert_eq!(scan::mask(&held), kept(before, after));
}

#[test]
fn a_secret_behind_two_levels_of_escapes_is_masked_where_it_stands() {
    let token = token();
    let before = r"C:\new\table \b: ";
    let after = r" \n end";
    let held = format!(r"{before}\u005cu0067{}{after}", &token[1..]);
    assert_eq!(scan::mask(&held), kept(before, after));
}

#[test]
fn a_named_value_behind_escapes_is_masked_and_its_name_and_quotes_stay() {
    let value = "hunter2".repeat(2);
    for (before, after) in [
        (r#"C:\new {\"password\":\""#, r#"\"} \b"#),
        (r"C:\new Bearer\t", r" \b"),
    ] {
        let value = value.repeat(2);
        let held = format!("{before}{value}{after}");
        assert_eq!(scan::mask(&held), kept(before, after), "{held}");
    }
}

#[test]
fn json_that_cannot_be_walked_stays_json_and_keeps_its_other_escapes() {
    let token = token();
    let before = r#"{"path":"C:\\new\\table","re":"\\b","log":"x\n"#;
    let after = r#"","odd":"\ud800"}"#;
    let held = format!("{before}{token}{after}");
    let (out, count) = scan::mask_json(&held).unwrap();
    assert_eq!((out.clone(), count), kept(before, after));
    assert!(serde_json::from_str::<&RawValue>(&out).is_ok(), "{out}");
}

#[test]
fn json_that_masking_would_break_is_refused() {
    let begin = format!("-----BEGIN {} KEY-----", "PRIVATE");
    let held = format!(r#"{{"key":"{begin}","odd":"\ud800"}}"#);
    assert_eq!(scan::mask_json(&held), None);
}
