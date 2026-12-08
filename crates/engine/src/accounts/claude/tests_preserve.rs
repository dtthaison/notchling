use super::tests_support::*;
use super::*;
use crate::accounts::json_splice::set_top_level;
use crate::sessions::testutil::TempDir;
use serde_json::{json, Map, Value};

const SEEDS: u64 = 120;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const KEYS: [&str; 10] = [
    "mcpOAuth",
    "numStartups",
    "projects",
    "userID",
    "tipsHistory",
    "claudeAiOauthLookalike",
    "oauthAccountLookalike",
    "x y",
    "caf\u{e9}",
    "cachedFeatures",
];

const LEAVES: [&str; 14] = [
    "1.50",
    "1e-7",
    "12345678901234567890123",
    "0",
    "null",
    "true",
    "false",
    "\"} { ] [\"",
    "\"a\\\"b\"",
    "\"claudeAiOauth\"",
    "\"oauthAccount\"",
    "\"caf\u{e9} / \u{65e5}\u{672c}\"",
    "\"\\u00e9\\n\"",
    "\"\"",
];

fn leaf(rng: &mut Rng) -> String {
    LEAVES[rng.below(LEAVES.len())].to_string()
}

fn value_text(rng: &mut Rng, depth: u8) -> String {
    match if depth == 0 { 0 } else { rng.below(3) } {
        0 => leaf(rng),
        1 => {
            let n = rng.below(4);
            let items: Vec<String> = (0..n).map(|_| value_text(rng, depth - 1)).collect();
            format!("[{}]", items.join(", "))
        }
        _ => {
            let n = rng.below(4);
            let items: Vec<String> = (0..n)
                .map(|i| format!("\"k{i}\": {}", value_text(rng, depth - 1)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

struct Case {
    text: String,
    others: Vec<(String, String)>,
}

fn case(seed: u64, target: &str, target_value: Option<&str>) -> Case {
    let mut rng = Rng::new(seed);
    let pretty = rng.below(2) == 0;
    let mut keys: Vec<&str> = KEYS.to_vec();
    let mut others = Vec::new();
    for _ in 0..rng.below(KEYS.len() + 1) {
        let key = keys.remove(rng.below(keys.len()));
        let value = value_text(&mut rng, 3);
        let colon = if pretty { ": " } else { ":" };
        others.push((
            key.to_string(),
            format!("{}{colon}{value}", Value::String(key.into())),
        ));
    }
    let mut members: Vec<String> = others.iter().map(|(_, raw)| raw.clone()).collect();
    if let Some(v) = target_value {
        let colon = if pretty { ": " } else { ":" };
        members.insert(
            rng.below(members.len() + 1),
            format!("{}{colon}{v}", Value::String(target.into())),
        );
    }
    let text = if pretty {
        let body: Vec<String> = members.iter().map(|m| format!("  {m}")).collect();
        if body.is_empty() {
            "{}\n".to_string()
        } else {
            format!("{{\n{}\n}}\n", body.join(",\n"))
        }
    } else {
        format!("{{{}}}", members.join(","))
    };
    Case { text, others }
}

fn object(text: &str) -> Map<String, Value> {
    match serde_json::from_str::<Value>(text).unwrap_or_else(|e| panic!("{e}: {text}")) {
        Value::Object(map) => map,
        other => panic!("not an object: {other}"),
    }
}

fn assert_only_changed(
    before: &str,
    after: &str,
    key: &str,
    new: &Value,
    others: &[(String, String)],
) {
    let (b, a) = (object(before), object(after));
    assert_eq!(a.get(key), Some(new), "{after}");
    for (k, v) in &b {
        if k != key {
            assert_eq!(a.get(k), Some(v), "{k} changed:\n{before}\n{after}");
        }
    }
    assert_eq!(
        a.keys().filter(|k| *k != key).count(),
        b.keys().filter(|k| *k != key).count(),
        "a key came or went:\n{before}\n{after}"
    );
    for (k, raw) in others {
        assert!(after.contains(raw), "{k} was rewritten:\n{before}\n{after}");
    }
}

#[test]
fn the_keychain_item_changes_only_claude_ai_oauth_whatever_else_it_holds() {
    let new = json!({"accessToken": "test-new", "refreshToken": "test-new-r", "expiresAt": 7});
    for seed in 0..SEEDS {
        for present in [true, false] {
            let old = oauth(1, 1, LATER).to_string();
            let c = case(seed, "claudeAiOauth", present.then_some(old.as_str()));
            let out = set_top_level(&c.text, "claudeAiOauth", &new).unwrap();
            assert_only_changed(&c.text, &out, "claudeAiOauth", &new, &c.others);
        }
    }
}

#[test]
fn claude_json_changes_only_oauth_account_and_the_backup_is_the_old_file() {
    let account = oauth_account(2);
    for seed in 0..SEEDS {
        for present in [true, false] {
            let old = oauth_account(1).to_string();
            let c = case(seed, "oauthAccount", present.then_some(old.as_str()));
            let tmp = TempDir::new("preserve-config");
            let file = tmp.write(".claude.json", &c.text);
            config::set_account(&file, &account).unwrap();
            let after = std::fs::read_to_string(&file).unwrap();
            assert_only_changed(&c.text, &after, "oauthAccount", &account, &c.others);
            assert_eq!(
                std::fs::read_to_string(config::backup_path(&file)).unwrap(),
                c.text
            );
        }
    }
}

#[test]
fn a_switch_writes_only_claude_ai_oauth_to_the_keychain_and_oauth_account_to_the_config() {
    for seed in 0..SEEDS / 4 {
        let w = World::new("acc-preserve");
        let live = case(seed, "claudeAiOauth", Some(&oauth(1, 1, LATER).to_string()));
        let config = case(
            seed + 1000,
            "oauthAccount",
            Some(&oauth_account(1).to_string()),
        );
        w.chain.put(LIVE_SERVICE, "me", &live.text);
        w.tmp.write("home/.claude.json", &config.text);
        w.answers_profile(1);
        w.saved(2, 1, LATER);

        w.store.sync().unwrap();
        assert_eq!(
            w.chain.get(LIVE_SERVICE, "me").unwrap(),
            live.text,
            "sync writes nothing live"
        );
        assert_eq!(
            w.config_text(),
            config.text,
            "sync writes nothing to the config"
        );

        w.store.switch_to(&id(2)).unwrap();
        let item = w.chain.get(LIVE_SERVICE, "me").unwrap();
        let new_oauth = w.saved_item(2)["claudeAiOauth"].clone();
        assert_only_changed(&live.text, &item, "claudeAiOauth", &new_oauth, &live.others);
        let new_account = w.saved_item(2)["oauthAccount"].clone();
        assert_only_changed(
            &config.text,
            &w.config_text(),
            "oauthAccount",
            &new_account,
            &config.others,
        );
        assert_eq!(
            std::fs::read_to_string(w.tmp.path("home/.claude.json.notchling-backup")).unwrap(),
            config.text
        );
    }
}
