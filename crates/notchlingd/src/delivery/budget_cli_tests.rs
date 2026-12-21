use super::*;
use serde_json::json;

fn parsed(line: &str) -> Args {
    let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    parse(&words).expect("parses")
}

fn refused(line: &str) -> String {
    let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    parse(&words).expect_err("refused")
}

#[test]
fn budget_reads_one_project_by_name_or_flag() {
    let named = parsed("budget octo/hello --json");
    assert_eq!(named.action, Action::Budget);
    assert_eq!(named.project.as_deref(), Some("octo/hello"));
    assert!(named.json);
    let (op, body) = request(&named);
    assert_eq!(op, ops::DELIVERY_BUDGET_GET);
    assert_eq!(body, json!({"project": "octo/hello"}));
    assert_eq!(
        parsed("budget --project octo/hello").project.as_deref(),
        Some("octo/hello")
    );
    assert!(refused("budget").contains("--project is needed"));
}

#[test]
fn budget_set_proposes_the_amounts_it_is_given() {
    let set = parsed("budget set octo/hello --daily-tokens 2000000 --weekly-dollars 40.5");
    let (op, body) = request(&set);
    assert_eq!(op, ops::DELIVERY_CONFIG_PROPOSE);
    assert_eq!(
        body,
        json!({
            "project": "octo/hello",
            "changes": [
                {"key": "budget.dailyTokens", "value": "2000000"},
                {"key": "budget.weeklyDollars", "value": "40.5"}
            ]
        })
    );
    assert_eq!(wait_for(&set.action), PROPOSE_WAIT);
}

#[test]
fn budget_set_refuses_what_does_not_fit() {
    assert!(refused("budget set octo/hello").contains("needs at least one"));
    assert!(refused("budget set octo/hello --daily-tokens lots").contains("number from 0 up"));
    assert!(refused("budget set octo/hello --daily-tokens -5").contains("number from 0 up"));
    assert!(refused("budget octo/hello --daily-tokens 5").contains("only with budget set"));
}

#[test]
fn the_budget_text_names_the_spend_and_the_reset() {
    let none = json!({"project": "octo/hello", "limited": false});
    assert!(delivery_text::budget(&none).contains("no token budget"));
    let spent = json!({
        "project": "octo/hello", "limited": true, "readable": true, "held": true,
        "budget": {"dailyTokens": 500},
        "totals": {"dayTokens": 600, "weekTokens": 900, "dayDollars": 1.5, "weekDollars": 2.0},
        "spent": {"limits": ["dailyTokens"], "resetsAt": 1798070400u64}
    });
    let text = delivery_text::budget(&spent);
    assert!(text.contains("daily tokens: 500"));
    assert!(text.contains("Spent today: 600 tokens"));
    assert!(text.contains("resets at 1798070400"));
    let blind = json!({"project": "octo/hello", "limited": true, "readable": false});
    assert!(delivery_text::budget(&blind).contains("held as budget"));
}
