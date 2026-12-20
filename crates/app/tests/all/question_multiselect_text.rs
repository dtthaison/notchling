use notchling_app::acting::Request;
use notchling_app::notch::answer::QuestionDraft;
use notchling_engine::transcript::snapshot::{PendingQuestion, QuestionItem};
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
fn multi_select_submit_accepts_text_without_any_ticked_options() {
    let question = question();
    let mut draft = QuestionDraft::new(&question);
    draft.set_typed(" Rùa ");

    assert!(draft.complete());
    let answers = draft.answers(&question).unwrap();
    let request = Request::answer_for("session", &question, &answers);
    assert_eq!(request.args["answers"], json!(["Rùa"]));
}

#[test]
fn multi_select_submit_keeps_ticked_options_and_text() {
    let question = question();
    let mut draft = QuestionDraft::new(&question);
    draft.choose(&question, 1);
    draft.set_typed(" Rùa ");
    draft.choose(&question, 3);

    let answers = draft.answers(&question).unwrap();
    let request = Request::answer_for("session", &question, &answers);
    assert_eq!(
        request.args["answers"],
        json!([{"options": [1, 3], "text": "Rùa"}])
    );
    assert_eq!(draft.submit_text(&question), Some(answers));
    assert!(draft.is_picked(0, 1) && draft.is_picked(0, 3));
}
