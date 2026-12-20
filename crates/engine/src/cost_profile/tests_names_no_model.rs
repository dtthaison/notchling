use super::model::{parse_picks, Profile};
use super::render::{claude_rule, Features};
use super::tests::avail;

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
