use notchling_engine::reply::plan;
use notchling_engine::reply::question::{
    choices_from_json, hook_answers, PendingQuestion, QuestionItem,
};
use serde_json::json;

fn question() -> PendingQuestion {
    PendingQuestion {
        tool_use_id: "t".into(),
        items: vec![QuestionItem {
            header: "Pets".into(),
            question: "Which pets?".into(),
            options: ["Cat", "Dog", "Fish", "Bird"].map(String::from).to_vec(),
            details: vec![],
            multi_select: true,
        }],
    }
}

#[test]
fn multi_select_text_only_reaches_review_and_submits() {
    let question = question();
    let choices = choices_from_json(&json!(["Rùa"]), &question.items).unwrap();
    assert_eq!(
        plan::answer(&choices, &question).writes(),
        ["\x1b[B", "\x1b[B", "\x1b[B", "\x1b[B", "Rùa", "\t", "\r", "1"]
    );
}

#[test]
fn multi_select_ticks_options_and_types_other_before_review() {
    let question = question();
    let choices = choices_from_json(
        &json!([{"options": [1, 3], "text": "Rùa"}]),
        &question.items,
    )
    .unwrap();
    assert_eq!(
        plan::answer(&choices, &question).writes(),
        ["1", "3", "\x1b[B", "\x1b[B", "\x1b[B", "\x1b[B", "Rùa", "\t", "\r", "1"]
    );
    assert_eq!(
        hook_answers(&choices, &question)["Which pets?"],
        "Cat, Fish, Rùa"
    );
}
