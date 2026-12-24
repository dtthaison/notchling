use super::*;

#[test]
fn the_reviewer_gets_the_goal_and_the_last_turns_capped() {
    let mut messages = vec![
        Message::new(Role::System, "system words"),
        Message::new(Role::User, "Fix the failing parser test."),
    ];
    for n in 0..20 {
        messages.push(Message::new(
            Role::Assistant,
            &format!("step {n} {}", "x".repeat(900)),
        ));
    }
    messages.push(Message::new(Role::Tool, "ok"));
    let (goal, recent) = review_context(&messages, "");
    assert_eq!(goal, "Fix the failing parser test.");
    assert!(!recent.contains("system words"));
    assert!(recent.contains("tool result: ok"), "{recent}");
    assert!(recent.contains("step 19"));
    assert!(!recent.contains("step 3 "));
    assert!(recent.chars().count() <= RECENT_MAX + 1);
    let resumed = vec![
        Message::new(Role::System, "system words"),
        super::super::compact::summary_message("The user wanted the parser fixed."),
        Message::new(Role::Assistant, "done"),
        Message::new(Role::User, "Now add a test for empty input."),
    ];
    let (goal, _) = review_context(&resumed, "");
    assert_eq!(goal, "Now add a test for empty input.");
    let only_summary = vec![super::super::compact::summary_message("Fix it.")];
    let (goal, _) = review_context(&only_summary, "");
    assert!(goal.ends_with("Fix it."), "{goal}");
    let long = vec![Message::new(Role::User, &"g".repeat(GOAL_MAX * 3))];
    let (goal, _) = review_context(&long, "");
    assert!(goal.chars().count() <= GOAL_MAX + 1);
}

#[test]
fn the_reviewer_reads_the_users_words_not_the_lines_about_the_session() {
    let context = format!(
        "Folder: /x\nDate: 2026-01-02\n{}",
        ["Commands run."; 60].join(" ")
    );
    let messages = vec![
        Message::new(Role::System, "system words"),
        Message::new(Role::User, &format!("{context}\n\nList the devices.")),
        Message::new(Role::Assistant, "done"),
        Message::new(Role::User, "Commands run. Open the browser."),
    ];
    let (goal, recent) = review_context(&messages, &context);
    assert_eq!(goal, "Folder: /x\nDate: 2026-01-02\n\nList the devices.");
    assert!(recent.contains("List the devices."), "{recent}");
    assert!(recent.contains("Commands run. Open the browser."));
    assert_eq!(recent.matches("Commands run.").count(), 1, "{recent}");
}
