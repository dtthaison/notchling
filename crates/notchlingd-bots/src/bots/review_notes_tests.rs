use super::*;

#[test]
fn a_long_reason_leaves_room_for_the_later_pulls() {
    let long = "ê".repeat(290);
    let said: Vec<Said> = [(7, long.as_str()), (8, "No model is available.")]
        .into_iter()
        .map(|(pull, text)| Said {
            pull: Some(pull),
            forms: [text.to_string(), text.to_string(), clipped(text)],
        })
        .collect();
    assert!(composed(&said, 0).chars().count() > REASON_MAX);
    let kept = composed(&said, FORMS - 1);
    assert!(kept.chars().count() <= REASON_MAX);
    assert_eq!(
        kept,
        format!("#7: {}… #8: No model is available.", "ê".repeat(79))
    );
}
