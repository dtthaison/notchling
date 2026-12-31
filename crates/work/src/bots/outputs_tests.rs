use super::outputs::{
    id_of, parse_id, sha_of, Extra, NewOutput, OutputError, OutputQuery, OutputStore, Trust,
};
use super::outputs_keep::{Keep, DAY_MS, RETENTION_MS};
use super::outputs_scan::{self as scan, MASK};
use super::store::BotStore;
use crate::github::write_fake::{FAKE_OLD_TOKEN, FAKE_TOKEN};
use rusqlite::params;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir() -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nl-out-engine-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn rig() -> (BotStore, OutputStore, PathBuf) {
    let dir = temp_dir();
    (BotStore::in_memory_for_tests(), OutputStore::new(&dir), dir)
}

fn new<'a>(kind: &'a str, mime: &'a str, run: &'a str) -> NewOutput<'a> {
    NewOutput {
        kind,
        mime,
        run,
        item: None,
        bot: "planner",
        project: "p1",
        trust: Trust::Bot,
        created_ms: 10,
    }
}

const JSON: &str = "application/json";
const MD: &str = "text/markdown";
const LOG: &str = "text/plain";

fn blobs(outputs: &OutputStore) -> usize {
    std::fs::read_dir(outputs.dir())
        .map(|d| d.count())
        .unwrap_or(0)
}

fn add_item(store: &BotStore, id: &str, project: &str, state: &str, closed: Option<i64>, upd: i64) {
    let db = store.lock();
    db.execute(
        "INSERT INTO work_items
             (id, project, kind, title, state, priority, links, created_ms, updated_ms, closed_ms)
         VALUES (?1, ?2, 'fix', 't', ?3, 'normal', '[]', 1, ?4, ?5)",
        params![id, project, state, upd, closed],
    )
    .unwrap();
}

fn live(store: &BotStore) -> Vec<i64> {
    store
        .outputs(&OutputQuery {
            limit: 200,
            ..OutputQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|r| !r.removed())
        .map(|r| r.n)
        .collect()
}

#[test]
fn the_same_bytes_from_the_same_run_and_kind_make_one_row_and_one_blob() {
    let (store, outputs, dir) = rig();
    let first = outputs
        .save(
            &store,
            &new("spec", JSON, "r1"),
            &Extra::default(),
            br#"{"a":1}"#,
        )
        .unwrap();
    let again = outputs
        .save(
            &store,
            &new("spec", JSON, "r1"),
            &Extra::default(),
            br#"{"a":1}"#,
        )
        .unwrap();
    assert!(first.fresh && !again.fresh);
    assert_eq!(first.n, again.n);
    assert_eq!(first.id(), id_of(first.n));
    assert_eq!(store.outputs_of_run("r1").unwrap().len(), 1);
    assert_eq!(blobs(&outputs), 1);
    let other_kind = outputs
        .save(
            &store,
            &new("verdict", JSON, "r1"),
            &Extra::default(),
            br#"{"a":1}"#,
        )
        .unwrap();
    let other_run = outputs
        .save(
            &store,
            &new("spec", JSON, "r2"),
            &Extra::default(),
            br#"{"a":1}"#,
        )
        .unwrap();
    assert_ne!(other_kind.n, first.n);
    assert_ne!(other_run.n, first.n);
    assert_eq!(blobs(&outputs), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ids_are_o_and_the_row_number() {
    assert_eq!(id_of(12), "o-12");
    assert_eq!(parse_id("o-12"), Some(12));
    for bad in [
        "12",
        "o-",
        "o-0",
        "o--1",
        "o-1x",
        "O-1",
        "o-1 ",
        "o-9999999999999999999",
    ] {
        assert_eq!(parse_id(bad), None, "{bad}");
    }
}

#[test]
fn secrets_are_masked_before_the_hash_and_counted() {
    let (store, outputs, dir) = rig();
    let text = "key ghp_abcdefghijklmnopqrstuvwxyz0123456789 and sk-ant-api03-abcdefghijklmnop\n\
        -----BEGIN RSA PRIVATE KEY-----\nMIIEabc\n-----END RSA PRIVATE KEY-----\n\
        token=abcdef123456 password: \"hunter2hunter2\" Authorization: Bearer abcdefghijklmnopqrstuvwxyz\n\
        AKIAABCDEFGHIJKLMNOP and xoxb-1234567890-abcdef and eyJhbGciOiJIUzI1.eyJzdWIiOiIxMjM0.abcdefghijkl";
    let saved = outputs
        .save(
            &store,
            &new("report", MD, "r1"),
            &Extra::default(),
            text.as_bytes(),
        )
        .unwrap();
    assert!(saved.masked >= 8, "{}", saved.masked);
    let blob = String::from_utf8(outputs.read(&saved.sha).unwrap()).unwrap();
    for secret in [
        "ghp_abcdef",
        "sk-ant-api03",
        "MIIEabc",
        "PRIVATE KEY",
        "abcdef123456",
        "hunter2",
        "abcdefghijklmnopqrstuvwxyz",
        "AKIAABCDEF",
        "xoxb-",
        "eyJhbGci",
    ] {
        assert!(!blob.contains(secret), "{secret} survived in {blob}");
    }
    assert!(blob.contains(MASK));
    assert_eq!(saved.sha, sha_of(blob.as_bytes()));
    assert_ne!(saved.sha, sha_of(text.as_bytes()));
    let row = store.output(saved.n).unwrap().unwrap();
    assert_eq!(row.masked, saved.masked);
    assert_eq!(row.size as usize, blob.len());
    let _ = std::fs::remove_dir_all(dir);
}

fn nothing_left(token: &str, out: &str) {
    for at in token.find("_").map_or(0, |i| i + 1)..token.len() - 5 {
        let piece = &token[at..at + 6];
        assert!(!out.contains(piece), "{piece} survived in {out}");
    }
}

#[test]
fn a_github_token_of_any_shape_is_masked_to_its_end() {
    for token in [FAKE_TOKEN, FAKE_OLD_TOKEN] {
        for kind in ["ghs_", "ghp_", "gho_", "ghu_", "ghr_", "github_pat_"] {
            let token = token.replacen("ghs_", kind, 1);
            for text in [
                format!("used {token} here"),
                format!("(\"{token}\"), then"),
                format!("https://x:{token}@github.com/o/r.git"),
                format!("saw {token}. Next"),
            ] {
                let (out, count) = scan::mask(&text);
                nothing_left(&token, &out);
                assert!(count >= 1 && out.contains(MASK), "{out}");
                assert!(scan::has_secret(&text), "{text}");
            }
        }
    }
    assert_eq!(
        scan::mask(&format!("saw {FAKE_TOKEN}.")),
        (format!("saw {MASK}."), 1)
    );
    let plain = "ghs_installation_token_format is read by ghp_token_check(value)";
    assert_eq!(scan::mask(plain), (plain.to_string(), 0));
}

#[test]
fn a_new_github_token_is_masked_wherever_it_starts() {
    for before in [r"\n", r"\t", r"\u0022", "x", "7", "_"] {
        for kind in ["ghs_", "ghp_", "gho_", "ghu_", "ghr_"] {
            let token = FAKE_TOKEN.replacen("ghs_", kind, 1);
            let text = format!(r#"{{"log":"failed{before}{token}\n done"}}"#);
            let (out, count) = scan::mask(&text);
            nothing_left(&token, &out);
            assert_eq!(
                (out, count),
                (format!(r#"{{"log":"failed{before}{MASK}\n done"}}"#), 1)
            );
            assert!(scan::has_secret(&text), "{text}");
        }
    }
}

#[test]
fn every_secret_is_given_without_its_quotes() {
    let text = format!(
        "a {FAKE_OLD_TOKEN} b\npassword = \"one-two\"\nAPI_KEY: 'three'\ntoken = \"[masked]\"\nsecret = open_door\n"
    );
    let found: Vec<&str> = scan::secrets(&text).collect();
    assert_eq!(found, [FAKE_OLD_TOKEN, "one-two", "three"]);
}

#[test]
fn file_names_that_start_like_a_github_token_stay() {
    for plain in [
        "wrote ghr_v0.16.2_darwin_amd64.zip",
        "see docs/ghp_migration/2026-notes.md",
        "see docs/github_pat_notes.V2-2026-12-27.md",
        "laughs_monkeyJungle-and-more-ordinary-words",
    ] {
        assert_eq!(scan::mask(plain), (plain.to_string(), 0));
        assert!(!scan::has_secret(plain), "{plain}");
    }
}

#[test]
fn a_test_path_stays_unless_it_holds_a_known_token() {
    for path in [
        "token_shape::tests::old_shape",
        "github::token_shape::tests::old_shape",
        "secret_store::hides_the_value",
    ] {
        assert_eq!(scan::mask(path), (path.to_string(), 0));
        let json = format!(r#"{{"filter":"{path}"}}"#);
        assert_eq!(scan::mask_json(&json), Some((json.clone(), 0)));
    }
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let key = format!("AKIA{}", "AB12".repeat(4));
    for held in [token.clone(), format!("saw_{token}"), format!("x_{key}_y")] {
        let (out, count) = scan::mask(&format!("token_shape::tests::{held}"));
        assert!(count >= 1 && out.contains(MASK), "{out}");
        assert!(!out.contains(&token) && !out.contains(&key), "{out}");
    }
    for assigned in ["token: hunter2::x9", "password:hunter2hunter2"] {
        assert_eq!(scan::mask(assigned).1, 1, "{assigned}");
    }
}

#[test]
fn a_long_part_of_letters_and_digits_is_not_a_test_name() {
    let mixed = "a1B2".repeat(4);
    for held in [
        format!("secret_store::{mixed}"),
        format!("secret_store::{mixed}::reads"),
        format!("token_shape::tests::{mixed}{mixed}"),
    ] {
        let (out, count) = scan::mask(&held);
        assert!(count == 1 && !out.contains(&mixed), "{held} {out}");
    }
    for name in [
        format!("secret_store::{}", &mixed[..15]),
        "secret_store::reads_the_sha256_of_a_file".to_string(),
        "secret_store::hides_a_value_of_2_lines".to_string(),
        "token_shape::AnOldShapeWithNoDigits".to_string(),
    ] {
        assert_eq!(scan::mask(&name), (name.clone(), 0));
    }
}

#[test]
fn text_with_no_secret_is_stored_as_it_is_and_masks_nothing() {
    let (text, count) = scan::mask("max_tokens: 4096 and a plain line, token_count=1234");
    assert_eq!(count, 0);
    assert_eq!(text, "max_tokens: 4096 and a plain line, token_count=1234");
    let (again, n) = scan::mask("secret=[masked] \"password\": \"[masked]\"");
    assert_eq!(
        (n, again.as_str()),
        (0, "secret=[masked] \"password\": \"[masked]\"")
    );
}

#[test]
fn masking_keeps_json_valid_when_the_value_is_quoted() {
    let (store, outputs, dir) = rig();
    let saved = outputs
        .save(
            &store,
            &new("spec", JSON, "r1"),
            &Extra::default(),
            br#"{"api_key":"abcdef123456","size":"S"}"#,
        )
        .unwrap();
    let blob = String::from_utf8(outputs.read(&saved.sha).unwrap()).unwrap();
    assert_eq!(blob, r#"{"api_key":"[masked]","size":"S"}"#);
    assert_eq!(saved.masked, 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn log_text_inside_json_is_masked_string_by_string_and_stays_json() {
    let log =
        "error: \"token: expired\"\nsaw \"token: abcdef123456\"\npassword = \"hunter2hunter2\"";
    let value = serde_json::json!({
        "feedback": [log],
        "secret": "it\"s hidden",
        "nested": {"apiToken": ["kept", FAKE_OLD_TOKEN]},
        FAKE_OLD_TOKEN: 1,
    });
    let (store, outputs, dir) = rig();
    let saved = outputs
        .save(
            &store,
            &new("resume", JSON, "r1"),
            &Extra::default(),
            value.to_string().as_bytes(),
        )
        .unwrap();
    let blob = String::from_utf8(outputs.read(&saved.sha).unwrap()).unwrap();
    let back: serde_json::Value = serde_json::from_str(&blob).unwrap();
    assert_eq!(
        back["feedback"][0],
        "error: \"token: expired\"\nsaw \"token: [masked]\"\npassword = \"[masked]\""
    );
    assert_eq!(back["secret"], MASK);
    assert_eq!(back["nested"]["apiToken"][0], "kept");
    assert!(!blob.contains(FAKE_OLD_TOKEN), "{blob}");
    assert_eq!(saved.masked, 5);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_repeated_key_hides_no_secret_behind_its_last_value() {
    for held in [
        format!(r#"{{"note":"saw {FAKE_TOKEN}","note":"fine"}}"#),
        format!(r#"{{"a":[{{"note":{{"b":"{FAKE_OLD_TOKEN}"}},"note":1}}]}}"#),
        r#"{"password":"hunter2","password":""}"#.to_string(),
        r#"{"note":"\u0070assword = \"hunter2\"","note":"fine"}"#.to_string(),
    ] {
        let (out, count) = scan::mask_json(&held).unwrap();
        assert_eq!(count, 1, "{held}");
        assert!(out.contains(MASK) && !out.contains("hunter2"), "{out}");
        assert!(!out.contains(FAKE_TOKEN) && !out.contains(FAKE_OLD_TOKEN));
        assert!(scan::shape_ok("spec", &out), "{out}");
    }
    assert_eq!(
        scan::mask_json(r#"{"token":"hunter2","n":1,"token":"abcd","n":2}"#),
        Some((
            r#"{"token":"[masked]","n":1,"token":"[masked]","n":2}"#.to_string(),
            2
        ))
    );
    let plain = r#"{ "n": 1, "n": [2, null], "note": "fine" }"#;
    assert_eq!(scan::mask_json(plain), Some((plain.to_string(), 0)));
}

#[test]
fn masking_json_leaves_every_other_value_as_it_was_written() {
    let numbers = r#"[123456789012345678901234567890,1.50,-0.0,1e2,true,null,"\u00e9"]"#;
    let (out, count) =
        scan::mask_json(&format!(r#"{{"secret":"hunter2","kept":{numbers}}}"#)).unwrap();
    let want = format!(r#"{{"secret":"[masked]","kept":{numbers}}}"#);
    assert_eq!((out, count), (want, 1));
}

#[test]
fn json_that_cannot_be_read_whole_is_masked_as_plain_text() {
    let deep = format!(
        r#"{{"a":{}"{FAKE_TOKEN}"{}}}"#,
        "[".repeat(100_000),
        "]".repeat(100_000)
    );
    for held in [
        deep,
        format!(r#"{{"a":"{FAKE_TOKEN}","b":"\ud800"}}"#),
        format!(r#"{{"a":"{FAKE_TOKEN}""#),
    ] {
        let (out, count) = scan::mask_json(&held).unwrap();
        assert_eq!((out, count), scan::mask(&held));
        assert_eq!(count, 1);
    }
}

const ESCAPES: [&str; 5] = [r"\n", r"\t", r"\u000a", r"\\n", r"\\\\\n"];

#[test]
fn a_token_after_an_escape_is_masked_in_json_nobody_can_walk() {
    for escape in ESCAPES {
        for held in [
            format!(r#"{{"a":"x{escape}{FAKE_OLD_TOKEN}"}} tail"#),
            format!("\u{feff}{{\"a\":\"x{escape}{FAKE_OLD_TOKEN}\"}}"),
            format!(r#"{{"a":"x{escape}{FAKE_OLD_TOKEN}","b":"\ud800"}}"#),
            format!(
                r#"{{"a":{}"x{escape}{FAKE_OLD_TOKEN}"{}}}"#,
                "[".repeat(200),
                "]".repeat(200)
            ),
        ] {
            let (out, count) = scan::mask_json(&held).unwrap();
            assert_eq!(count, 1, "{held}");
            assert!(out.contains(MASK), "{out}");
            assert!(!out.contains(FAKE_OLD_TOKEN), "{out}");
        }
    }
}

#[test]
fn every_kind_of_output_hides_a_token_behind_an_escape() {
    let (store, outputs, dir) = rig();
    let mut n = 0;
    for escape in ESCAPES {
        let walked = format!(r#"{{"a":"x{escape}{FAKE_OLD_TOKEN}"}}"#);
        let bare = format!("left: \"x{escape}{FAKE_OLD_TOKEN}\"");
        for (kind, mime, text) in [
            ("spec", JSON, walked.clone()),
            ("review_report", JSON, format!("{walked} tail")),
            ("report", "text/markdown", bare.clone()),
            ("log", "text/plain", walked.clone()),
            ("log", "text/plain", format!("{walked}\n{walked}")),
            ("log", "text/plain", bare),
        ] {
            n += 1;
            let run = format!("r{n}");
            let saved = outputs
                .save(
                    &store,
                    &new(kind, mime, &run),
                    &Extra::default(),
                    text.as_bytes(),
                )
                .unwrap();
            let blob = String::from_utf8(outputs.read(&saved.sha).unwrap()).unwrap();
            assert!(saved.masked >= 1, "{kind} {text}");
            assert!(!blob.contains(FAKE_OLD_TOKEN), "{kind} {blob}");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&blob).is_ok(),
                text == walked
            );
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_named_value_behind_escaped_quotes_is_masked_whole() {
    for held in [
        r#"said: {\"password\":\"hunter2hunter2\"}"#,
        r#"{"note":"password = \"hunter2hunter2\""} tail"#,
        r#"{"password":"abcd\"hunter2hunter2"} tail"#,
        r#"{"note":"Bearer\thunter2hunter2hunter2hunter2"} tail"#,
    ] {
        let (out, count) = scan::mask(held);
        assert_eq!(count, 1, "{held}");
        assert!(out.contains(MASK) && !out.contains("hunter2"), "{out}");
    }
}

#[test]
fn text_with_escapes_and_no_secret_stays_as_it_was_written() {
    for plain in [
        r"C:\new\table and \d+ and \\server\share",
        r#"left: "a\nb\u000ac", right: \"[masked]\""#,
        r#"{\"token\": \"[masked]\"} \ud83d\ude00 \ud800 \u12"#,
        "a line that ends in \\",
    ] {
        assert_eq!(scan::mask(plain), (plain.to_string(), 0));
    }
}

#[test]
fn text_with_escapes_too_deep_to_read_is_refused_and_never_kept() {
    let deep = format!("\\{}n{FAKE_OLD_TOKEN}", "u005c".repeat(40));
    assert_eq!(scan::mask(&deep), (MASK.to_string(), 1));
    let (store, outputs, dir) = rig();
    for (kind, mime) in [
        ("log", "text/plain"),
        ("report", "text/markdown"),
        ("review_report", JSON),
    ] {
        let new = new(kind, mime, "r1");
        let saved = outputs.save(&store, &new, &Extra::default(), deep.as_bytes());
        assert_eq!(saved, Err(OutputError::Shape), "{kind}");
    }
    let held = serde_json::json!({ "note": deep }).to_string();
    let saved = outputs.save(
        &store,
        &new("spec", JSON, "r1"),
        &Extra::default(),
        held.as_bytes(),
    );
    assert_eq!(saved, Err(OutputError::Shape));
    assert_eq!(blobs(&outputs), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_typed_result_that_fails_its_shape_after_masking_is_refused() {
    let (store, outputs, dir) = rig();
    let save = |kind: &str, bytes: &[u8]| {
        outputs.save(&store, &new(kind, JSON, "r1"), &Extra::default(), bytes)
    };
    assert_eq!(save("spec", b"not json"), Err(OutputError::Shape));
    assert_eq!(save("spec", b"[1,2]"), Err(OutputError::Shape));
    assert_eq!(
        save("verdict", b"{\"token\": 123456789abc}"),
        Err(OutputError::Shape)
    );
    assert!(save("spec", br#"{"ok":true}"#).is_ok());
    assert!(save("review_report", b"hello").is_ok());
    assert_eq!(blobs(&outputs), 2);
    assert_eq!(store.outputs_of_run("r1").unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn text_only_and_known_mimes() {
    let (store, outputs, dir) = rig();
    assert_eq!(
        outputs.save(
            &store,
            &new("log", LOG, "r1"),
            &Extra::default(),
            &[0xff, 0xfe]
        ),
        Err(OutputError::NotText)
    );
    assert_eq!(
        outputs.save(
            &store,
            &new("page", "text/html", "r1"),
            &Extra::default(),
            b"<b>x"
        ),
        Err(OutputError::Kind)
    );
    assert_eq!(
        outputs.save(
            &store,
            &new("log", "image/png", "r1"),
            &Extra::default(),
            b"x"
        ),
        Err(OutputError::Kind)
    );
    assert!(store.outputs_of_run("r1").unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn caps_by_kind_json_markdown_refuse_and_a_log_is_cut_in_the_middle() {
    let (store, outputs, dir) = rig();
    let json_ok = format!("{{\"a\":\"{}\"}}", "x".repeat(scan::JSON_CAP - 10));
    assert!(outputs
        .save(
            &store,
            &new("spec", JSON, "r1"),
            &Extra::default(),
            json_ok.as_bytes()
        )
        .is_ok());
    let json_big = format!("{{\"a\":\"{}\"}}", "x".repeat(scan::JSON_CAP));
    assert_eq!(
        outputs.save(
            &store,
            &new("spec", JSON, "r1"),
            &Extra::default(),
            json_big.as_bytes()
        ),
        Err(OutputError::TooBig)
    );
    let md_ok = "m".repeat(scan::MARKDOWN_CAP);
    assert!(outputs
        .save(
            &store,
            &new("report", MD, "r1"),
            &Extra::default(),
            md_ok.as_bytes()
        )
        .is_ok());
    let md_big = "m".repeat(scan::MARKDOWN_CAP + 1);
    assert_eq!(
        outputs.save(
            &store,
            &new("report", MD, "r1"),
            &Extra::default(),
            md_big.as_bytes()
        ),
        Err(OutputError::TooBig)
    );
    let log = format!(
        "HEAD{}MIDDLE{}TAIL",
        "a".repeat(3 * 1024 * 1024),
        "b".repeat(3 * 1024 * 1024)
    );
    let saved = outputs
        .save(
            &store,
            &new("log", LOG, "r1"),
            &Extra::default(),
            log.as_bytes(),
        )
        .unwrap();
    assert!(saved.cut);
    let blob = String::from_utf8(outputs.read(&saved.sha).unwrap()).unwrap();
    assert!(blob.len() <= scan::LOG_CAP);
    assert!(blob.starts_with("HEAD") && blob.ends_with("TAIL"));
    assert!(blob.contains(scan::CUT_MARK));
    assert!(!blob.contains("MIDDLE"));
    let small = outputs
        .save(&store, &new("log", LOG, "r2"), &Extra::default(), b"short")
        .unwrap();
    assert!(!small.cut);
    let huge = vec![b'a'; scan::MAX_INPUT + 1];
    assert_eq!(
        outputs.save(&store, &new("log", LOG, "r3"), &Extra::default(), &huge),
        Err(OutputError::TooBig)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cut_middle_keeps_char_boundaries() {
    let text = "é".repeat(1000);
    let (cut, was) = scan::cut_middle(&text, 101);
    assert!(was);
    assert!(cut.len() <= 101);
    assert!(cut.contains(scan::CUT_MARK));
}

#[test]
fn remove_keeps_the_row_and_the_blob_while_another_live_row_names_it() {
    let (store, outputs, dir) = rig();
    let a = outputs
        .save(
            &store,
            &new("report", MD, "r1"),
            &Extra::default(),
            b"same text",
        )
        .unwrap();
    let b = outputs
        .save(
            &store,
            &new("report", MD, "r2"),
            &Extra::default(),
            b"same text",
        )
        .unwrap();
    assert_eq!(blobs(&outputs), 1);
    assert!(outputs.remove(&store, a.n, 99).unwrap());
    assert!(!outputs.remove(&store, a.n, 100).unwrap());
    let row = store.output(a.n).unwrap().unwrap();
    assert_eq!(row.removed_ms, Some(99));
    assert_eq!(blobs(&outputs), 1);
    assert!(outputs.read(&a.sha).is_ok());
    assert!(outputs.remove(&store, b.n, 101).unwrap());
    assert_eq!(blobs(&outputs), 0);
    assert_eq!(outputs.read(&a.sha), Err(OutputError::Missing));
    assert_eq!(store.output(b.n).unwrap().unwrap().removed_ms, Some(101));
    assert_eq!(outputs.remove(&store, 999, 1), Err(OutputError::Missing));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn storing_removed_bytes_again_brings_the_row_and_the_blob_back() {
    let (store, outputs, dir) = rig();
    let a = outputs
        .save(&store, &new("report", MD, "r1"), &Extra::default(), b"back")
        .unwrap();
    outputs.remove(&store, a.n, 5).unwrap();
    assert_eq!(blobs(&outputs), 0);
    let again = outputs
        .save(&store, &new("report", MD, "r1"), &Extra::default(), b"back")
        .unwrap();
    assert_eq!(again.n, a.n);
    assert!(again.fresh);
    assert_eq!(store.output(a.n).unwrap().unwrap().removed_ms, None);
    assert_eq!(outputs.read(&a.sha).unwrap(), b"back");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn trust_pin_and_the_queries() {
    let (store, outputs, dir) = rig();
    let mut base = new("spec", JSON, "r1");
    base.item = Some("w-1");
    base.trust = Trust::Outside;
    let spec = outputs
        .save(
            &store,
            &base,
            &Extra {
                trigger: Some("t-1"),
                ..Extra::default()
            },
            br#"{"a":1}"#,
        )
        .unwrap();
    let mut md = new("report", MD, "r1");
    md.item = Some("w-1");
    md.trust = Trust::Outside;
    outputs
        .save(&store, &md, &Extra::default(), b"readable")
        .unwrap();
    let row = store.output(spec.n).unwrap().unwrap();
    assert_eq!(row.trust, "outside");
    assert_eq!(row.trigger.as_deref(), Some("t-1"));
    assert_eq!(row.keep, "json");
    assert_eq!(row.place, "home");
    assert_eq!(
        store
            .set_item_outputs_trust("w-1", &["spec"], Trust::Owner)
            .unwrap(),
        1
    );
    assert_eq!(store.output(spec.n).unwrap().unwrap().trust, "owner");
    assert_eq!(
        store
            .set_item_outputs_trust("w-1", &["spec"], Trust::Owner)
            .unwrap(),
        0
    );
    assert!(store.set_output_trust(spec.n, Trust::Code).unwrap());
    assert_eq!(store.output(spec.n).unwrap().unwrap().trust, "code");
    assert!(store.set_output_pinned(spec.n, true).unwrap());
    assert_eq!(store.pinned_bytes("p1").unwrap(), row.size);
    assert!(!store.set_output_pinned(777, true).unwrap());
    let q = |f: &dyn Fn(&mut OutputQuery)| {
        let mut q = OutputQuery {
            limit: 50,
            ..OutputQuery::default()
        };
        f(&mut q);
        store.outputs(&q).unwrap().len()
    };
    assert_eq!(q(&|_| {}), 2);
    assert_eq!(q(&|q| q.pinned = Some(true)), 1);
    assert_eq!(q(&|q| q.kinds = vec!["report".to_string()]), 1);
    assert_eq!(q(&|q| q.item = Some("w-1".into())), 2);
    assert_eq!(q(&|q| q.item = Some("w-2".into())), 0);
    assert_eq!(q(&|q| q.before = Some(spec.n)), 0);
    assert_eq!(q(&|q| q.limit = 1), 1);
    assert_eq!(store.count_outputs_of_run("r1").unwrap(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sweep_removes_an_items_outputs_thirty_days_after_it_closed_unless_pinned() {
    let (store, outputs, dir) = rig();
    let now = 100 * DAY_MS;
    add_item(
        &store,
        "w-done",
        "p1",
        "done",
        Some(now - RETENTION_MS - 1),
        now,
    );
    add_item(
        &store,
        "w-fresh",
        "p1",
        "closed",
        Some(now - 5 * DAY_MS),
        now,
    );
    add_item(&store, "w-open", "p1", "building", None, now - 90 * DAY_MS);
    add_item(&store, "w-nostamp", "p1", "closed", None, now - 40 * DAY_MS);
    let put = |item: Option<&str>, text: &[u8], run: &str, at: i64| {
        let mut n = new("report", MD, run);
        n.item = item;
        n.created_ms = at;
        outputs.save(&store, &n, &Extra::default(), text).unwrap()
    };
    let done = put(Some("w-done"), b"done", "r1", now - 50 * DAY_MS);
    let pinned = put(Some("w-done"), b"pinned", "r2", now - 50 * DAY_MS);
    let fresh = put(Some("w-fresh"), b"fresh", "r3", now - 50 * DAY_MS);
    let open = put(Some("w-open"), b"open", "r4", now - 90 * DAY_MS);
    let nostamp = put(Some("w-nostamp"), b"nostamp", "r5", now - 90 * DAY_MS);
    let loose_old = put(None, b"loose old", "r6", now - RETENTION_MS - 1);
    let loose_new = put(None, b"loose new", "r7", now - DAY_MS);
    store.set_output_pinned(pinned.n, true).unwrap();
    let swept = outputs.sweep(&store, now, &Keep::standard()).unwrap();
    assert_eq!((swept.expired, swept.trimmed), (3, 0));
    for gone in [&done, &nostamp, &loose_old] {
        assert!(
            store.output(gone.n).unwrap().unwrap().removed(),
            "{}",
            gone.n
        );
        assert!(outputs.read(&gone.sha).is_err());
    }
    for kept in [&pinned, &fresh, &open, &loose_new] {
        assert!(
            !store.output(kept.n).unwrap().unwrap().removed(),
            "{}",
            kept.n
        );
        assert!(outputs.read(&kept.sha).is_ok());
    }
    let again = outputs.sweep(&store, now, &Keep::standard()).unwrap();
    assert_eq!((again.expired, again.trimmed), (0, 0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_blob_another_live_row_names_is_not_deleted_by_a_sweep() {
    let (store, outputs, dir) = rig();
    let now = 100 * DAY_MS;
    add_item(&store, "w-done", "p1", "done", Some(now - 40 * DAY_MS), now);
    let mut old = new("report", MD, "r1");
    old.item = Some("w-done");
    old.created_ms = now - 40 * DAY_MS;
    let a = outputs
        .save(&store, &old, &Extra::default(), b"shared")
        .unwrap();
    let mut young = new("report", MD, "r2");
    young.created_ms = now - DAY_MS;
    let b = outputs
        .save(&store, &young, &Extra::default(), b"shared")
        .unwrap();
    assert_eq!(a.sha, b.sha);
    let swept = outputs.sweep(&store, now, &Keep::standard()).unwrap();
    assert_eq!(swept.expired, 1);
    assert!(store.output(a.n).unwrap().unwrap().removed());
    assert!(!store.output(b.n).unwrap().unwrap().removed());
    assert!(outputs.read(&b.sha).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn over_a_project_quota_the_oldest_unpinned_go_first() {
    let (store, outputs, dir) = rig();
    let keep = Keep {
        retention_ms: i64::MAX / 4,
        project_quota: 25,
        total_quota: 1000,
        ..Keep::standard()
    };
    let put = |project: &str, text: &str, run: &str, at: i64| {
        let mut n = new("report", MD, run);
        n.project = project;
        n.created_ms = at;
        outputs
            .save(&store, &n, &Extra::default(), text.as_bytes())
            .unwrap()
    };
    let oldest = put("p1", "0123456789", "r1", 1);
    let pinned = put("p1", "abcdefghij", "r2", 2);
    let third = put("p1", "ABCDEFGHIJ", "r3", 3);
    let newest = put("p1", "klmnopqrst", "r4", 4);
    let other = put("p2", "uvwxyzuvwx", "r5", 1);
    store.set_output_pinned(pinned.n, true).unwrap();
    let swept = outputs.sweep(&store, 10, &keep).unwrap();
    assert_eq!(swept.trimmed, 2);
    assert!(store.output(oldest.n).unwrap().unwrap().removed());
    assert!(store.output(third.n).unwrap().unwrap().removed());
    assert!(!store.output(pinned.n).unwrap().unwrap().removed());
    assert!(!store.output(newest.n).unwrap().unwrap().removed());
    assert!(!store.output(other.n).unwrap().unwrap().removed());
    assert_eq!(live(&store).len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn over_the_total_quota_the_oldest_unpinned_of_any_project_go_first() {
    let (store, outputs, dir) = rig();
    let keep = Keep {
        retention_ms: i64::MAX / 4,
        project_quota: 1000,
        total_quota: 25,
        ..Keep::standard()
    };
    let put = |project: &str, text: &str, run: &str, at: i64| {
        let mut n = new("report", MD, run);
        n.project = project;
        n.created_ms = at;
        outputs
            .save(&store, &n, &Extra::default(), text.as_bytes())
            .unwrap()
    };
    let a = put("p1", "0123456789", "r1", 1);
    let b = put("p2", "abcdefghij", "r2", 2);
    let c = put("p3", "ABCDEFGHIJ", "r3", 3);
    let swept = outputs.sweep(&store, 10, &keep).unwrap();
    assert_eq!(swept.trimmed, 1);
    assert!(store.output(a.n).unwrap().unwrap().removed());
    assert!(!store.output(b.n).unwrap().unwrap().removed());
    assert!(!store.output(c.n).unwrap().unwrap().removed());
    let standard = Keep::standard();
    assert_eq!(standard.project_quota, 2 * 1024 * 1024 * 1024);
    assert_eq!(standard.total_quota, 10 * 1024 * 1024 * 1024);
    assert_eq!(standard.retention_ms, 30 * DAY_MS);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_shared_blob_counts_once_toward_a_quota() {
    let (store, outputs, dir) = rig();
    let keep = Keep {
        retention_ms: i64::MAX / 4,
        project_quota: 12,
        total_quota: 1000,
        ..Keep::standard()
    };
    for (run, at) in [("r1", 1), ("r2", 2)] {
        let mut n = new("report", MD, run);
        n.created_ms = at;
        outputs
            .save(&store, &n, &Extra::default(), b"0123456789")
            .unwrap();
    }
    let swept = outputs.sweep(&store, 10, &keep).unwrap();
    assert_eq!(swept.trimmed, 0);
    assert_eq!(live(&store).len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}
