use super::model::{parse_picks, Profile};
use super::render::{agy_rule, claude_rule, codex_block, orchestrator_agent, Features};
use super::tests::avail;
use crate::catalog::Tool;
use crate::delegate::test_support::same_as_golden;

const FOLDER: &str = "src/delegate/testdata/choice-off";

#[test]
fn the_cost_rule_is_the_text_from_before_the_choice() {
    let ordered = |order: &[Tool]| Profile {
        delegation: order.to_vec(),
        ..Profile::default()
    };
    let picked = Profile {
        picks: parse_picks("code.claude=opus high"),
        ..Profile::default()
    };
    let (codex, agy) = (Tool::Codex, Tool::Antigravity);
    let mut text = String::new();
    for (name, profile, off) in [
        ("default", Profile::default(), vec![]),
        ("picks", picked, vec![]),
        ("codex first", ordered(&[codex, agy]), vec![]),
        ("only codex", ordered(&[codex]), vec![]),
        ("codex off", Profile::default(), vec![codex]),
        ("both off", Profile::default(), vec![codex, agy]),
        ("codex first and off", ordered(&[codex, agy]), vec![codex]),
    ] {
        let have = avail().with_off(off);
        let rule = claude_rule(&profile, &have, Features::default());
        let bullet = rule
            .lines()
            .filter(|line| line.contains("delegate-models"))
            .collect::<Vec<&str>>()
            .join("\n");
        text.push_str(&format!("# {name}\n{bullet}\n"));
        if name == "default" {
            text.push_str(&rule);
            text.push_str(&codex_block(&profile, &have, Features::default()));
            text.push_str(&agy_rule(&profile, &have, Features::default()));
            text.push_str(&orchestrator_agent(&profile, Features::default()));
        }
    }
    same_as_golden(FOLDER, "cost-rule", &text);
}

#[test]
fn with_the_choice_on_the_rule_names_no_order_and_asks_who_wrote_the_code() {
    let on = Features {
        own_choice: true,
        ..Features::default()
    };
    let profile = Profile {
        delegation: vec![Tool::Codex, Tool::Antigravity],
        ..Profile::default()
    };
    let text = claude_rule(&profile, &avail(), on);
    assert!(text.contains("- Code and fixes: run `notchling delegate-models --for code`"));
    for order in ["Delegation order", "then Codex", "then Antigravity"] {
        assert!(!text.contains(order), "{order}");
    }
    assert!(text.contains("--for review --written-by <tool>[:<model>]"));
    assert!(text.contains("Antigravity can't run commands"));
}
