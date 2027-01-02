use super::*;

fn says(head: &str, name: &str) -> bool {
    let quoted = serde_json::to_string(name).expect("a name");
    let found = names_in(head).iter().any(|known| **known == *quoted);
    assert_eq!(found, head.contains(&format!("{NAME_KEY}{quoted}")));
    found
}

#[test]
fn the_names_kept_of_a_head_are_all_it_has_and_no_part_of_one() {
    let odd = [
        "say \"hi\"",
        "back\\",
        "sổ cái",
        "tab\tend",
        "\\\"",
        "a:\"agentName\":",
    ];
    let lines = odd.map(|name| serde_json::json!({"agentName": name, "n": 1}).to_string());
    let head = [lines.join("\n"), lines.join("\n")].join("\n");
    assert_eq!(names_in(&head).len(), odd.len());
    assert!(odd.iter().all(|name| says(&head, name)));
    for not in ["say", "say \"hi", "back", "sổ", "", "agentName"] {
        assert!(!says(&head, not), "{not}");
    }
}

#[test]
fn a_name_cut_off_by_the_end_of_the_head_is_no_name() {
    for head in [
        r#"{"agentName":"work"#,
        r#"{"agentName":"work\"#,
        r#"{"agentName":"work\""#,
        r#"{"agentName":"#,
        r#"{"agentName":null,"x":"work"}"#,
    ] {
        assert!(names_in(head).is_empty(), "{head}");
        assert!(!says(head, "work"));
    }
}
