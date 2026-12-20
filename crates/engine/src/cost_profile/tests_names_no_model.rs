use super::model::{parse_picks, Profile};
use super::render::{
    agy_rule, builder_agent, claude_rule, codex_block, orchestrator_agent, reader_agent,
    reviewer_agent, Features,
};
use super::tests::avail;

fn assert_no_model(text: &str) {
    for line in text.lines().filter(|l| !l.starts_with("<!--")) {
        let lower = line.to_lowercase();
        for word in MODEL_WORDS {
            assert!(!lower.contains(word), "{word:?} in {line:?}");
        }
        assert!(!lower.starts_with("model:"), "{line:?}");
        assert!(!lower.starts_with("effort:"), "{line:?}");
    }
}

#[test]
fn the_codex_and_antigravity_rules_and_every_agent_file_name_no_model() {
    let have = avail();
    for profile in profiles() {
        assert_no_model(&codex_block(&profile, &have, Features::default()));
        assert_no_model(&agy_rule(&profile, &have, Features::default()));
        assert_no_model(&orchestrator_agent(&profile, Features::default()));
        for text in [
            builder_agent(&profile, &have),
            reader_agent(&profile, &have),
            reviewer_agent(&profile, &have),
        ] {
            assert_no_model(&text.expect("agent file"));
        }
    }
}

#[test]
fn the_codex_and_antigravity_rules_point_each_role_at_delegate_models() {
    let have = avail();
    let profile = Profile::default();
    for text in [
        codex_block(&profile, &have, Features::default()),
        agy_rule(&profile, &have, Features::default()),
    ] {
        for role in ["read", "code", "fix", "judge", "hardest"] {
            assert!(
                text.contains(&format!(
                    "| {role} | run `notchling delegate-models --for {role}` |"
                )),
                "{role}: {text}"
            );
        }
    }
}

#[test]
fn each_agent_file_points_at_its_role() {
    let have = avail();
    let profile = Profile::default();
    for (text, role) in [
        (builder_agent(&profile, &have), "code"),
        (reader_agent(&profile, &have), "read"),
        (reviewer_agent(&profile, &have), "review"),
    ] {
        let text = text.expect("agent file");
        assert!(
            text.contains(&format!("`notchling delegate-models --for {role}`")),
            "{role}: {text}"
        );
    }
}

const MODEL_WORDS: [&str; 9] = [
    "haiku",
    "sonnet",
    "opus",
    "fable",
    "gemini",
    "gpt-",
    "carbon",
    "--model ",
    "--effort ",
];

fn profiles() -> Vec<Profile> {
    let mut all: Vec<Profile> = ["saver", "balanced", "quality"]
        .iter()
        .map(|p| Profile::preset(p))
        .collect();
    all.push(Profile {
        picks: parse_picks("code.agy=gemini-4-carbon high; fix.codex=gpt-6-astra high"),
        ..Profile::default()
    });
    all.push(Profile {
        picks: parse_picks("code.claude=opus high; fix.claude=opus xhigh"),
        ..Profile::default()
    });
    all
}

#[test]
fn the_rule_file_names_no_model_or_effort() {
    let have = avail();
    for profile in profiles() {
        let text = claude_rule(&profile, &have, Features::default());
        for line in text.lines().filter(|l| !l.starts_with("<!--")) {
            let lower = line.to_lowercase();
            for word in MODEL_WORDS {
                assert!(!lower.contains(word), "{word:?} in {line:?}");
            }
        }
    }
}

#[test]
fn each_role_row_points_at_delegate_models() {
    let have = avail();
    let text = claude_rule(&Profile::default(), &have, Features::default());
    for role in ["read", "code", "fix", "judge", "hardest"] {
        let row = text
            .lines()
            .find(|l| l.starts_with(&format!("| {role} |")))
            .unwrap_or_else(|| panic!("no row for {role}"));
        assert!(
            row.contains(&format!("`notchling delegate-models --for {role}`")),
            "{row}"
        );
    }
}
