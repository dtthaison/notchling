use super::evals::*;
use super::personal::skills;
use serde_json::json;

fn recorded(case: &EvalCase) -> impl FnMut(&str) -> Option<String> + '_ {
    let mut at = 0;
    move |_| {
        let reply = case.brain.get(at).map(|b| b.reply().to_string());
        at += 1;
        reply
    }
}

#[test]
fn every_built_in_set_parses_and_names_its_bot() {
    let all = sets();
    assert!(all.iter().all(|s| !s.bot.is_empty() && !s.cases.is_empty()));
    assert_eq!(bots(), vec![ASSISTANT, VERIFIER, REVIEWER]);
}

#[test]
fn every_assistant_skill_has_a_replay_set() {
    let assistant = pick(Some(ASSISTANT), None).expect("assistant");
    for (name, _) in skills::BUILTIN {
        assert!(
            assistant.iter().any(|s| s.skill == *name),
            "{name} has no replay set"
        );
    }
    assert_eq!(
        pick(Some(VERIFIER), Some("verify")).expect("verify").len(),
        1
    );
    assert_eq!(
        pick(Some(REVIEWER), Some("review")).expect("review").len(),
        1
    );
}

#[test]
fn an_unknown_bot_or_skill_is_refused() {
    assert_eq!(
        pick(Some("nobody"), None).unwrap_err().reason(),
        "unknown_bot"
    );
    assert_eq!(
        pick(Some(ASSISTANT), Some("juggle")).unwrap_err().reason(),
        "unknown_skill"
    );
    assert_eq!(
        pick(None, Some("juggle")).unwrap_err(),
        PickError::UnknownSkill("juggle".into())
    );
}

#[test]
fn the_assistant_sets_pass_over_their_recorded_brain() {
    for set in pick(Some(ASSISTANT), None).expect("assistant") {
        for case in &set.cases {
            let (got, reply) = assistant_run(&set.skill, &case.input, &mut recorded(case));
            let graded = CaseResult::graded(case, got, &reply);
            assert!(graded.passed, "{} got {}", case.id, graded.got);
        }
    }
}

#[test]
fn a_changed_reply_fails_its_case() {
    let set = pick(Some(ASSISTANT), Some("morning-brief")).expect("set");
    let case = &set[0].cases[0];
    let (got, reply) = assistant_run("morning-brief", &case.input, &mut |_| {
        Some("- Weather: TODO".to_string())
    });
    assert!(!CaseResult::graded(case, got, &reply).passed);
}

#[test]
fn a_run_out_of_replies_says_so() {
    let (got, _) = assistant_run("brief", &json!({}), &mut |_| None);
    assert_eq!(got["verdict"], "no_reply");
}

#[test]
fn matches_reads_contains_and_lacks_from_the_reply() {
    let expect = json!({"verdict": "returned", "contains": ["a"], "lacks": ["z"]});
    assert!(matches(&expect, &json!({"verdict": "returned"}), "abc"));
    assert!(!matches(&expect, &json!({"verdict": "returned"}), "xyz"));
    assert!(!matches(&expect, &json!({"verdict": "pass"}), "abc"));
}

#[test]
fn the_report_counts_cases() {
    let case = EvalCase {
        id: "c".into(),
        input: json!({}),
        brain: vec![BrainReply::Text("x".into())],
        expect: json!({"verdict": "pass"}),
    };
    let good = CaseResult::graded(&case, json!({"verdict": "pass"}), "");
    let bad = CaseResult::graded(&case, json!({"verdict": "issues"}), "x");
    let out = report(
        &[SetResult {
            bot: "assistant".into(),
            skill: "brief".into(),
            cases: vec![good, bad],
        }],
        false,
    );
    assert_eq!(out["total"], 2);
    assert_eq!(out["passed"], 1);
    assert_eq!(out["failed"], 1);
    assert_eq!(out["ok"], false);
    assert_eq!(out["brain"], "recorded");
    assert_eq!(out["sets"][0]["cases"][1]["got"]["reply"], "x");
}

#[test]
fn a_full_brain_reply_keeps_its_error() {
    let full: BrainReply =
        serde_json::from_value(json!({"reply": "", "error": "x"})).expect("full");
    assert_eq!(full.error(), Some("x"));
    let line: serde_json::Value = serde_json::from_str(&full.line()).expect("line");
    assert_eq!(line["error"], "x");
}

#[test]
fn every_built_in_case_has_a_non_empty_expect() {
    for (name, text) in BUILT_IN {
        let sets = parse_file(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        for set in sets {
            assert!(!set.cases.is_empty(), "{name} {}", set.skill);
            for case in set.cases {
                let expect = case.expect.as_object().expect("expect is an object");
                assert!(!expect.is_empty(), "{name} {}", case.id);
            }
        }
    }
}

#[test]
fn an_empty_expect_is_a_set_error_not_a_pass() {
    let text = r#"{"bot": "assistant", "sets": [{"skill": "brief", "cases": [{"id": "c", "expect": {}}]}]}"#;
    assert!(parse_file(text).unwrap_err().contains("empty expect"));
    assert!(!matches(&json!({}), &json!({}), ""));
}

#[test]
fn a_malformed_built_in_file_is_a_failing_case_named_after_it() {
    let all = sets_from(&[("broken.json", "{not json"), BUILT_IN[0]]);
    let broken = &all[0];
    assert_eq!(broken.bot, "broken");
    assert_eq!(broken.skill, BROKEN_SKILL);
    assert_eq!(broken.cases[0].id, "broken.json");
    let graded = CaseResult::graded(&broken.cases[0], json!({"verdict": "no_reply"}), "");
    assert!(!graded.passed);
    assert!(all.len() > 1);
}

#[test]
fn the_replay_prompt_is_the_routine_prompt() {
    let mut seen = Vec::new();
    let input = json!({"message": "/morning-brief", "fetched": []});
    let _ = assistant_run("morning-brief", &input, &mut |p| {
        seen.push(p.to_string());
        None
    });
    let routine = routine_of("morning-brief", &input);
    assert_eq!(seen, vec![super::personal::routines::prompt_of(&routine)]);
    let bare = routine_of("brief", &json!({}));
    assert_eq!(super::personal::routines::prompt_of(&bare), "/brief");
}

#[test]
fn a_broken_set_is_kept_whatever_the_skill_filter() {
    let all = || sets_from(&[("assistant.json", "{not json"), BUILT_IN[0]]);
    let picked = pick_from(all(), Some(ASSISTANT), Some("brief")).expect("picked");
    assert!(picked.iter().any(|s| s.skill == BROKEN_SKILL));
    assert!(picked.iter().any(|s| s.skill == "brief"));
    let picked = pick_from(all(), None, Some("juggle")).expect("broken only");
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].cases[0].id, "assistant.json");
    assert!(pick_from(all(), Some(VERIFIER), Some("brief")).is_err());
    assert_eq!(
        pick_from(sets(), Some(ASSISTANT), Some("juggle")).unwrap_err(),
        PickError::UnknownSkill("juggle".into())
    );
}
