#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::cli::{self, Deps};
use notchling_agent::model_options::Effort;
use notchling_agent::provider::{openai::build_body, ChatRequest};
use notchling_agent::repl::Input;
use notchling_agent::secrets::MapEnv;
use notchling_agent::transcript;
use notchling_engine::bridge::net::crypto::base64_decode;
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::{json, Value};
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const PNG64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aY1sAAAAASUVORK5CYII=";

struct Rig {
    folder: tempfile::TempDir,
    home: tempfile::TempDir,
    http: Arc<ScriptedStream>,
    retry: Vec<Duration>,
}

impl Rig {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            home: tempfile::tempdir().unwrap(),
            http: fake(),
            retry: Vec::new(),
        }
    }

    fn run(&self, model: &str, args: &[&str], terminal: Option<Input>) -> (i32, String, String) {
        let mut deps = Deps {
            env: Box::new(MapEnv::default()),
            http: self.http.clone(),
            cancel: cancel(),
            default_home: self.home.path().into(),
            retry: Some(self.retry.clone()),
            interactive: false,
            vault: None,
            terminal: terminal.map(|input| (input, Box::new(Vec::new()) as _)),
        };
        let mut all = vec![self.folder.path().display().to_string()];
        all.extend(
            [
                "--base-url",
                "http://127.0.0.1:8000/v1",
                "--model",
                model,
                "--timeout",
                "5",
            ]
            .into_iter()
            .chain(args.iter().copied())
            .map(str::to_string),
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = cli::run(&all, &mut deps, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    fn prompt(&self, model: &str, args: &[&str]) -> Value {
        let (code, out, err) = self.run(model, args, None);
        assert_eq!(code, 0, "{err}");
        serde_json::from_str(&out).unwrap()
    }

    fn posts(&self) -> Vec<Value> {
        self.http
            .requests()
            .into_iter()
            .filter_map(|r| r.body)
            .map(|body| serde_json::from_slice(&body).unwrap())
            .collect()
    }

    fn write(&self, path: &str, data: impl AsRef<[u8]>) {
        fs::write(self.folder.path().join(path), data).unwrap();
    }

    fn transcript(&self, id: &str) -> Vec<Value> {
        let info = notchling_agent::store::find(self.home.path(), id).unwrap();
        let text = fs::read_to_string(info.path).unwrap();
        assert!(!text.contains("base64"));
        let schema = schema::load();
        text.lines()
            .map(|line| {
                let row = serde_json::from_str(line).unwrap();
                schema::check(&schema, &schema, &row, "$").unwrap();
                row
            })
            .collect()
    }
}

fn models(model: &str, window: u64) -> ScriptedAnswer {
    ScriptedAnswer::new(
        200,
        &json!({"data": [{"id": model, "max_model_len": window}]}).to_string(),
    )
}

fn names(body: &Value) -> Vec<&str> {
    body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect()
}

#[test]
fn effort_maps_by_family_and_qwen_coding_sampling_depends_on_thinking() {
    for (input, expected) in [
        (Effort::Low, "low"),
        (Effort::Medium, "medium"),
        (Effort::High, "high"),
        (Effort::Off, "none"),
    ] {
        let body = build_body(&ChatRequest {
            model: "openai/GPT-5.1-2025-11-13".into(),
            effort: Some(input),
            ..Default::default()
        });
        assert_eq!(body["reasoning_effort"], expected);
        assert!(body.get("chat_template_kwargs").is_none());
        for model in ["Qwen/Qwen3-8B", "qwq:32b", "Qwen/Qwen3.5-9B"] {
            let body = build_body(&ChatRequest {
                model: model.into(),
                effort: Some(input),
                ..Default::default()
            });
            assert_eq!(
                body["chat_template_kwargs"]["enable_thinking"],
                input != Effort::Off
            );
            assert!(body.get("reasoning_effort").is_none());
            if model.ends_with("9B") {
                let (temperature, top_p) = if input == Effort::Off {
                    (0.7, 0.8)
                } else {
                    (0.6, 0.95)
                };
                assert_eq!(body["temperature"], temperature);
                assert_eq!(body["top_p"], top_p);
                assert_eq!(body["top_k"], 20);
            } else {
                assert!(body.get("top_k").is_none());
            }
        }
    }
    for (model, effort, expected) in [
        ("gpt-5", Some(Effort::Off), json!("minimal")),
        ("o3-mini", Some(Effort::Off), json!("low")),
        ("deepseek/deepseek-r1", Some(Effort::Low), Value::Null),
        ("gpt-4o", Some(Effort::High), Value::Null),
        ("gpt-5.1", None, Value::Null),
    ] {
        let body = build_body(&ChatRequest {
            model: model.into(),
            effort,
            ..Default::default()
        });
        assert_eq!(body["reasoning_effort"], expected);
        assert!(body.get("chat_template_kwargs").is_none());
        if expected.is_null() {
            assert!(body.get("reasoning_effort").is_none());
        }
    }
    for flag in ["--effort", "--images", "--tools"] {
        assert!(cli::parse(&[flag.into(), "unknown".into()]).is_err());
    }
}

#[test]
fn one_shot_uses_the_served_window_and_explicit_profiles_override_it() {
    for (window, options, small) in [
        (Some(32_768), &[][..], true),
        (Some(32_769), &[][..], false),
        (None, &[][..], false),
        (None, &["--tools", "full"][..], false),
        (None, &["--tools", "native", "--tools", "small"][..], true),
    ] {
        let rig = Rig::new();
        if options.is_empty() {
            rig.http.push(Ok(match window {
                Some(n) => models("gpt-5.1", n),
                None => ScriptedAnswer::new(404, "No models API"),
            }));
        }
        rig.http.push(Ok(text_answer("ok")));
        let mut args = vec!["-p", "hello", "--effort", "high", "--json"];
        args.extend_from_slice(options);
        let result = rig.prompt("gpt-5.1", &args);
        let body = rig.posts().pop().unwrap();
        let expected = if small {
            vec!["Read", "Edit", "Bash", "Glob"]
        } else {
            vec![
                "Read",
                "Write",
                "Edit",
                "Glob",
                "Grep",
                "Bash",
                "WebFetch",
                "TodoWrite",
                "Ask",
                "Skill",
            ]
        };
        assert_eq!(names(&body), expected);
        assert_eq!(body["reasoning_effort"], "high");
        assert!(body["messages"][1]["content"]
            .as_str()
            .unwrap()
            .ends_with("hello"));
        assert_eq!(
            rig.transcript(result["session"].as_str().unwrap())[0]["profile"],
            if small { "small" } else { "full" }
        );
        if small {
            let spec = &body["tools"][0]["function"];
            assert_eq!(
                spec["parameters"]["required"],
                json!(["file_path", "offset", "limit"])
            );
            assert!(spec["parameters"]["properties"]["file_path"]
                .get("description")
                .is_none());
            assert!(spec["description"].as_str().unwrap().len() < 80);
        }
    }
}

#[test]
fn one_shot_deadline_includes_model_discovery() {
    let mut rig = Rig::new();
    rig.retry = vec![Duration::from_secs(3)];
    rig.http.push(Ok(ScriptedAnswer::new(503, "busy")));
    rig.http.push(Ok(models("local", 8192)));
    rig.http.push(Ok(text_answer("too late")));

    let (code, _, _) = rig.run("local", &["-p", "hello", "--timeout", "1"], None);
    assert_eq!(code, cli::TIMED_OUT);
    let requests = rig.http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert!(requests[0].url.ends_with("/models"));
}

#[test]
fn repl_attaches_a_file_and_uses_the_small_profile_for_a_short_window() {
    let rig = Rig::new();
    rig.write("notes.md", "meeting notes");
    rig.http.push(Ok(models("local", 8000)));
    rig.http.push(Ok(text_answer("ok")));
    let input = Box::new(Cursor::new(b"inspect @notes.md\n/exit\n"));
    let (code, _, err) = rig.run("local", &[], Some(input));
    assert_eq!(code, 0, "{err}");
    let body = rig.posts().pop().unwrap();
    assert_eq!(names(&body), ["Read", "Edit", "Bash", "Glob"]);
    assert!(body["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("meeting notes"));
}

#[test]
fn prompt_text_has_one_budget_across_files_and_repeated_mentions_are_deduplicated() {
    let rig = Rig::new();
    rig.write("a.txt", format!("text from A\n{}", "a".repeat(32 * 1024)));
    rig.write("b.txt", format!("text from B\n{}", "b".repeat(32 * 1024)));
    rig.http.push(Ok(ScriptedAnswer::new(404, "Not Ollama")));
    rig.http.push(Ok(text_answer("ok")));
    rig.prompt(
        "local",
        &["-p", "@a.txt @a.txt @b.txt", "--tools", "off", "--json"],
    );
    let posts = rig.posts();
    let content = posts[0]["messages"][1]["content"].as_str().unwrap();
    assert_eq!(content.matches("text from A").count(), 1);
    assert!(!content.contains("text from B"));
    assert!(content.contains("Couldn't attach \"b.txt\"."));
}

#[test]
fn the_small_profile_refuses_calls_to_unadvertised_tools() {
    let rig = Rig::new();
    rig.http.push(Ok(tool_answer(
        "c1",
        "Write",
        r#"{"file_path":"new.txt","content":"oops"}"#,
    )));
    rig.http.push(Ok(text_answer("ok")));
    rig.prompt("local", &["-p", "hello", "--tools", "small", "--json"]);
    let posts = rig.posts();
    assert_eq!(
        posts[1]["messages"][3]["content"],
        "There is no tool named Write."
    );
    assert!(!rig.folder.path().join("new.txt").exists());
}

#[cfg(unix)]
#[test]
fn prompt_files_are_bounded_and_refuse_secrets_aliases_and_outside_paths() {
    let rig = Rig::new();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("outside.md"), "OUTSIDE DATA").unwrap();
    fs::write(rig.home.path().join("private.md"), "PRIVATE DATA").unwrap();
    rig.write("ok with spaces.txt", "OK DATA");
    rig.write(".env.local", "ENV DATA");
    rig.write("id_rsa", "ID DATA");
    rig.write("some.PEM", "PEM DATA");
    rig.write("large.txt", vec![b'x'; 50 * 1024 + 1]);
    rig.write("binary.txt", b"bad\0data");
    fs::create_dir(rig.folder.path().join(".ssh")).unwrap();
    rig.write(".ssh/config", "SSH DATA");
    for (target, link) in [
        (outside.path().join("outside.md"), "outside.md"),
        (rig.home.path().join("private.md"), "private.md"),
        (rig.folder.path().join(".env.local"), "safe.md"),
    ] {
        std::os::unix::fs::symlink(target, rig.folder.path().join(link)).unwrap();
    }
    rig.http.push(Ok(text_answer("ok")));
    rig.prompt("local", &[
        "-p", r#"Email me@example.com and read @"ok with spaces.txt", @outside.md, @private.md, @safe.md, @.env.local, @id_rsa, @some.PEM, @large.txt."#,
        "--tools", "off", "--json",
    ]);
    let posts = rig.posts();
    let text = posts[0]["messages"][1]["content"].as_str().unwrap();
    assert!(text.contains("OK DATA"));
    assert!(text.contains("outside the folder"));
    assert!(text.contains("Access to private.md is denied."));
    assert!(text.contains("Access to safe.md is denied."));
    assert!(text.contains("larger than 50 KiB"));
    assert!(!text.contains("Couldn't attach \"example.com\""));
    for value in ["OUTSIDE", "PRIVATE", "ENV", "ID", "PEM"] {
        assert!(!text.contains(&format!("{value} DATA")));
    }
    rig.http.push(Ok(text_answer("ok")));
    rig.prompt(
        "local",
        &[
            "-p",
            "check @.ssh/config @binary.txt",
            "--tools",
            "off",
            "--json",
        ],
    );
    let posts = rig.posts();
    let text = posts[1]["messages"][1]["content"].as_str().unwrap();
    assert!(text.contains("Access to .ssh/config is denied."));
    assert!(text.contains("binary.txt is not a text file."));
    assert!(!text.contains("SSH DATA"));
}

fn refused_mention(rig: &Rig, mention: &str, rule: &str) -> Value {
    let before = rig.posts().len();
    rig.http.push(Ok(text_answer("ok")));
    let prompt = format!("read @{mention}");
    rig.prompt(
        "qwen4-35b-a3b",
        &["-p", &prompt, "--deny", rule, "--tools", "off", "--json"],
    );
    let content = rig.posts()[before]["messages"][1]["content"].clone();
    let refusal = format!("Access to {mention} is denied.");
    assert!(content.to_string().contains(&refusal), "{content}");
    content
}

#[test]
fn a_mentioned_text_file_follows_read_deny_rules() {
    let rig = Rig::new();
    rig.write("secret.txt", "HIDDEN DATA");
    let content = refused_mention(&rig, "secret.txt", "Read(secret.txt)");
    assert!(!content.to_string().contains("HIDDEN DATA"));
}

#[test]
fn a_mentioned_picture_follows_read_deny_rules() {
    let rig = Rig::new();
    rig.write("secret.png", base64_decode(PNG64).unwrap());
    let content = refused_mention(&rig, "secret.png", "Read(secret.png)");
    assert!(!content.to_string().contains(PNG64));
    assert!(!rig.home.path().join("attachments").exists());
}

#[test]
fn a_mentioned_link_follows_read_deny_rules_for_both_of_its_names() {
    let rig = Rig::new();
    rig.write("secret.txt", "HIDDEN DATA");
    std::os::unix::fs::symlink(
        rig.folder.path().join("secret.txt"),
        rig.folder.path().join("link.txt"),
    )
    .unwrap();
    for rule in ["Read(secret.txt)", "Read(link.txt)"] {
        let content = refused_mention(&rig, "link.txt", rule);
        assert!(!content.to_string().contains("HIDDEN DATA"), "{rule}");
    }
}

#[test]
fn a_mentioned_file_no_rule_denies_is_still_attached() {
    let rig = Rig::new();
    rig.write("open.txt", "OPEN DATA");
    let before = rig.posts().len();
    rig.http.push(Ok(text_answer("ok")));
    rig.prompt(
        "local",
        &[
            "-p",
            "read @open.txt",
            "--deny",
            "Read(secret.txt)",
            "--tools",
            "off",
            "--json",
        ],
    );
    let content = rig.posts()[before]["messages"][1]["content"].clone();
    assert!(content.to_string().contains("OPEN DATA"), "{content}");
}

fn drop_picture(rig: &Rig, folder: &str, name: &str) -> String {
    let dir = rig.home.path().join("drops").join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), base64_decode(PNG64).unwrap()).unwrap();
    dir.join(name).display().to_string()
}

fn sent(rig: &Rig, model: &str, prompt: &str) -> Value {
    let before = rig.posts().len();
    rig.http.push(Ok(text_answer("ok")));
    rig.prompt(model, &["-p", prompt, "--tools", "off", "--json"]);
    rig.posts()[before]["messages"][1]["content"].clone()
}

#[test]
fn a_picture_attached_in_chat_reaches_the_model_as_a_picture() {
    let rig = Rig::new();
    let shot = drop_picture(
        &rig,
        "1782139267000",
        "Screenshot 2026-12-22 at 9.41.07\u{202f}PM.png",
    );
    let outside = tempfile::tempdir().unwrap();
    let photo = outside.path().join("photo.png");
    fs::write(&photo, base64_decode(PNG64).unwrap()).unwrap();
    let url = json!({"url": format!("data:image/png;base64,{PNG64}")});
    for model in ["qwen4-35b-a3b", "Qwen/Qwen4-35B-A3B", "gemini-4-carbon"] {
        let content = sent(&rig, model, &format!("what's wrong here?\n\n'{shot}'"));
        assert_eq!(content[1]["image_url"], url, "{model}");
        let text = content[0]["text"].as_str().unwrap();
        assert!(text.contains("Screenshot 2026-12-22 at 9.41.07 PM.png is attached"));
    }
    let both = format!("'{shot}' {}", photo.display());
    let content = sent(&rig, "qwen4-35b-a3b", &both);
    assert_eq!(content.as_array().unwrap().len(), 3);
}

#[test]
fn a_model_without_pictures_is_told_to_say_so() {
    let rig = Rig::new();
    let shot = drop_picture(&rig, "1782139267000", "shot.png");
    let content = sent(&rig, "local", &format!("look\n\n{shot}"));
    let text = content.as_str().unwrap();
    assert!(text.contains("This model can't see images."), "{text}");
    assert!(text.contains("Tell the user"), "{text}");
}

#[test]
fn only_the_pictures_attached_to_the_message_leave_the_data_folder() {
    let rig = Rig::new();
    drop_picture(&rig, "1782139267000", "other-session.png");
    let picture = base64_decode(PNG64).unwrap();
    fs::write(rig.home.path().join("private.png"), &picture).unwrap();
    fs::create_dir_all(rig.home.path().join("drops/notes")).unwrap();
    fs::write(rig.home.path().join("drops/notes/a.png"), &picture).unwrap();
    fs::create_dir_all(rig.home.path().join("drops/17/deeper")).unwrap();
    fs::write(rig.home.path().join("drops/17/deeper/a.png"), &picture).unwrap();
    std::os::unix::fs::symlink(
        rig.home.path().join("private.png"),
        rig.home.path().join("drops/17/link.png"),
    )
    .unwrap();
    for path in [
        "private.png",
        "drops/notes/a.png",
        "drops/17/deeper/a.png",
        "drops/17/link.png",
        "drops/17/../../private.png",
    ] {
        let full = rig.home.path().join(path).display().to_string();
        let content = sent(&rig, "qwen4-35b-a3b", &format!("look\n\n{full}"));
        let text = content.as_str().unwrap_or_else(|| panic!("{path}"));
        assert!(text.contains("is denied."), "{path}: {text}");
    }
    let content = sent(&rig, "qwen4-35b-a3b", "look at my last screenshot");
    assert!(content.is_string());
}

#[cfg(target_os = "macos")]
#[test]
fn another_spelling_of_the_data_folder_is_still_the_data_folder() {
    let rig = Rig::new();
    let picture = base64_decode(PNG64).unwrap();
    fs::write(rig.home.path().join("private.png"), picture).unwrap();
    let real = rig.home.path().canonicalize().unwrap();
    let other = format!("/System/Volumes/Data{}/private.png", real.display());
    assert!(Path::new(&other).is_file());
    let content = sent(&rig, "qwen4-35b-a3b", &other);
    let text = content.as_str().unwrap();
    assert!(text.contains("is denied."), "{text}");
}

#[test]
fn queued_messages_joined_into_one_keep_their_pictures() {
    let rig = Rig::new();
    let first = drop_picture(&rig, "1782139267000", "it's one.png").replace('\'', "'\\''");
    let second = drop_picture(&rig, "1782139268000", "two.png");
    let prompt = format!("look\n\n'{first}'\n\nand this\n\n{second}\n\nthanks");
    let content = sent(&rig, "qwen4-35b-a3b", &prompt);
    assert_eq!(content.as_array().unwrap().len(), 3);
}

#[test]
fn a_sentence_that_names_a_picture_attaches_nothing() {
    let rig = Rig::new();
    let shot = drop_picture(&rig, "1782139267000", "shot.png");
    let prompt = format!("{shot} returns 404, why?");
    let content = sent(&rig, "qwen4-35b-a3b", &prompt);
    assert_eq!(content.as_str().unwrap().matches("shot.png").count(), 1);
}

#[test]
fn a_ninth_picture_a_large_one_and_a_denied_one_are_reported() {
    let rig = Rig::new();
    let all: Vec<String> = (0..9)
        .map(|n| drop_picture(&rig, &format!("178213926700{n}"), "shot.png"))
        .collect();
    let content = sent(&rig, "qwen4-35b-a3b", &all.join(" "));
    assert_eq!(content.as_array().unwrap().len(), 9);
    let text = content[0]["text"].as_str().unwrap();
    assert!(
        text.contains("Only the first 8 attached pictures"),
        "{text}"
    );
    let large = rig.home.path().join("drops/1/large.png");
    fs::create_dir_all(large.parent().unwrap()).unwrap();
    fs::write(&large, vec![0u8; 5 * 1024 * 1024 + 1]).unwrap();
    let content = sent(&rig, "qwen4-35b-a3b", &large.display().to_string());
    let text = content.as_str().unwrap();
    assert!(
        text.contains("The picture is larger than 5 MiB. Tell the user."),
        "{text}"
    );
    let outside = tempfile::tempdir().unwrap();
    let photo = outside.path().canonicalize().unwrap().join("photo.png");
    fs::write(&photo, base64_decode(PNG64).unwrap()).unwrap();
    rig.http.push(Ok(text_answer("ok")));
    let before = rig.posts().len();
    let deny = format!("Read(/{})", photo.display());
    let path = photo.display().to_string();
    rig.prompt(
        "qwen4-35b-a3b",
        &["-p", &path, "--deny", &deny, "--tools", "off", "--json"],
    );
    let content = rig.posts()[before]["messages"][1]["content"].clone();
    assert!(
        content.as_str().unwrap().contains("is denied."),
        "{content}"
    );
}

#[test]
fn prompt_images_use_the_override_and_resume_from_a_verified_snapshot() {
    let rig = Rig::new();
    rig.write("pic.png", base64_decode(PNG64).unwrap());
    rig.write("pic.txt", "ORIGINAL TEXT");
    rig.http.push(Ok(text_answer("ok")));
    let result = rig.prompt(
        "alias",
        &[
            "-p",
            "review @pic.png and @pic.txt",
            "--images",
            "on",
            "--tools",
            "off",
            "--json",
        ],
    );
    let id = result["session"].as_str().unwrap();
    let posts = rig.posts();
    let parts = &posts[0]["messages"][1]["content"];
    assert!(parts[0]["text"].as_str().unwrap().contains("ORIGINAL TEXT"));
    assert_eq!(
        parts[1],
        json!({"type":"image_url", "image_url":{"url": format!("data:image/png;base64,{PNG64}")}})
    );
    let log = rig.transcript(id);
    let copy = Path::new(log[1]["attachments"][0]["path"].as_str().unwrap());
    assert!(copy.starts_with(
        rig.home
            .path()
            .canonicalize()
            .unwrap()
            .join("attachments")
            .join(id)
    ));
    assert_eq!(fs::read(copy).unwrap(), base64_decode(PNG64).unwrap());
    fs::remove_file(rig.folder.path().join("pic.png")).unwrap();
    rig.write("pic.txt", "CHANGED AFTER FIRST PROMPT");
    rig.http.push(Ok(text_answer("again")));
    rig.prompt(
        "alias",
        &[
            "--resume", id, "-p", "again", "--images", "on", "--tools", "off", "--json",
        ],
    );
    let posts = rig.posts();
    assert_eq!(posts[1]["messages"][1]["content"][1], parts[1]);
    assert!(posts[1]["messages"][1]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("ORIGINAL TEXT"));
    fs::write(copy, b"\x89PNG\r\n\x1a\nchanged").unwrap();
    rig.http.push(Ok(text_answer("again")));
    rig.prompt(
        "alias",
        &[
            "--resume",
            id,
            "-p",
            "once more",
            "--images",
            "on",
            "--tools",
            "off",
            "--json",
        ],
    );
    assert!(rig.posts()[2]["messages"][1]["content"].is_string());
}

#[test]
fn read_images_follow_all_tool_results_and_nonvision_models_get_text() {
    for (model, vision) in [("openai/gpt-4o", true), ("deepseek-r1", false)] {
        let rig = Rig::new();
        rig.write("pic.png", base64_decode(PNG64).unwrap());
        rig.write("other.txt", "TEXT FILE");
        rig.http.push(Ok(answer(&[
            call_chunk(
                0,
                Some("pic"),
                Some("Read"),
                r#"{"file_path":"pic.png","offset":null,"limit":null}"#,
            ),
            call_chunk(
                1,
                Some("txt"),
                Some("Read"),
                r#"{"file_path":"other.txt","offset":null,"limit":null}"#,
            ),
            finish_chunk("tool_calls"),
        ])));
        rig.http.push(Ok(text_answer("ok")));
        let result = rig.prompt(model, &["-p", "show @pic.png", "--tools", "full", "--json"]);
        let posts = rig.posts();
        let messages = posts[1]["messages"].as_array().unwrap();
        assert_eq!(messages[3]["tool_call_id"], "pic");
        assert!(messages[3]["content"].is_string());
        assert_eq!(messages[4]["tool_call_id"], "txt");
        assert_eq!(
            messages[4]["content"].as_str().unwrap(),
            "     1\tTEXT FILE"
        );
        if vision {
            assert_eq!(messages[5]["role"], "user");
            assert_eq!(
                messages[5]["content"][1]["image_url"]["url"],
                format!("data:image/png;base64,{PNG64}")
            );
            let log = rig.transcript(result["session"].as_str().unwrap());
            let image = log
                .iter()
                .find(|row| row["t"] == "tool_result" && row["call"] == "pic")
                .unwrap();
            assert_eq!(image["content"][1]["type"], "image");
            let session = result["session"].as_str().unwrap();
            let path =
                transcript::session_path(rig.home.path(), session, log[0]["ts"].as_u64().unwrap());
            assert!(path.is_file());
            rig.http.push(Ok(text_answer("ok")));
            rig.prompt(
                model,
                &[
                    "--resume", session, "-p", "again", "--tools", "off", "--json",
                ],
            );
            assert_eq!(
                rig.posts()[2]["messages"][5]["content"][1],
                messages[5]["content"][1]
            );
        } else {
            assert_eq!(messages.len(), 5);
            assert_eq!(messages[3]["content"], "This model can't see images.");
            assert!(messages[1]["content"]
                .as_str()
                .unwrap()
                .contains("This model can't see images."));
        }
    }
}

#[test]
fn picture_size_and_format_are_checked_before_building_a_request() {
    let rig = Rig::new();
    let png = base64_decode(PNG64).unwrap();
    rig.write("large.png", &png);
    fs::OpenOptions::new()
        .write(true)
        .open(rig.folder.path().join("large.png"))
        .unwrap()
        .set_len(5 * 1024 * 1024 + 1)
        .unwrap();
    rig.write("fake.png", "text pretending to be an image");
    rig.http.push(Ok(tool_answer(
        "c1",
        "Read",
        r#"{"file_path":"large.png","offset":null,"limit":null}"#,
    )));
    rig.http.push(Ok(text_answer("ok")));
    rig.prompt(
        "gpt-4o",
        &["-p", "@large.png @fake.png", "--tools", "full", "--json"],
    );
    let posts = rig.posts();
    let text = posts[0]["messages"][1]["content"].as_str().unwrap();
    assert!(text.contains("larger than 5 MiB"));
    assert!(text.contains("does not match its image format"));
    assert!(posts[1]["messages"][3]["content"]
        .as_str()
        .unwrap()
        .contains("larger than 5 MiB"));
}

#[test]
fn the_skill_index_budget_follows_the_served_window() {
    for (window, all_listed) in [(32_769, false), (120_000, true)] {
        let rig = Rig::new();
        for n in 0..50 {
            let dir = rig.home.path().join("skills").join(format!("skill-{n:02}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("SKILL.md"),
                format!(
                    "---\nname: skill-{n:02}\ndescription: {}\n---\nbody\n",
                    "d".repeat(250)
                ),
            )
            .unwrap();
        }
        rig.http.push(Ok(models("gpt-5.1", window)));
        if all_listed {
            rig.http.push(Ok(ScriptedAnswer::new(404, "")));
        }
        rig.http.push(Ok(text_answer("ok")));
        rig.prompt("gpt-5.1", &["-p", "hello", "--json"]);
        let body = rig.posts().pop().unwrap();
        let system = body["messages"][0]["content"].as_str().unwrap();
        assert_eq!(system.contains("- skill-49:"), all_listed, "{window}");
        assert_eq!(system.contains("more skills are not listed"), !all_listed);
    }
}

#[test]
fn an_isolated_run_attaches_no_file_and_asks_the_endpoint_for_nothing_but_the_answer() {
    let used = |input: u64| {
        answer(&[
            text_chunk("ok"),
            finish_chunk("stop"),
            usage_chunk(input, 3),
        ])
    };
    let args = [
        "-p",
        "see @a.txt",
        "--tools",
        "off",
        "--context",
        "9000",
        "--json",
    ];
    let rig = Rig::new();
    rig.write("a.txt", "text from A");
    rig.http.push(Ok(used(6000)));
    rig.http.push(Ok(ScriptedAnswer::new(404, "Not Ollama")));
    rig.prompt("local", &args);
    let posts = rig.posts();
    assert!(posts[0]["messages"][1]["content"]
        .as_str()
        .unwrap()
        .contains("text from A"));
    assert_eq!(rig.http.requests().len(), 2);

    let rig = Rig::new();
    rig.write("a.txt", "text from A");
    rig.http.push(Ok(used(6000)));
    let mut isolated = args.to_vec();
    isolated.push("--isolated");
    let result = rig.prompt("local", &isolated);
    assert_eq!(result["stop"], "done");
    let posts = rig.posts();
    assert_eq!(rig.http.requests().len(), 1);
    let content = posts[0]["messages"][1]["content"].as_str().unwrap();
    assert!(content.contains("@a.txt"));
    assert!(!content.contains("text from A") && !content.contains("Couldn't"));
}

#[test]
fn an_isolated_run_needs_tools_off_and_a_new_session() {
    for extra in [
        vec!["--tools", "full"],
        vec!["--continue", "--tools", "off"],
    ] {
        let rig = Rig::new();
        let mut args = vec!["-p", "x", "--isolated"];
        args.extend(extra);
        let (code, _, err) = rig.run("local", &args, None);
        assert_eq!(code, 2);
        assert!(err.contains("--isolated is for one prompt"), "{err}");
    }
}

#[test]
fn an_isolated_run_is_refused_for_a_terminal_session_a_probe_and_the_protocol_server() {
    for args in [
        vec!["--isolated", "--tools", "off"],
        vec!["--isolated", "--tools", "off", "--probe"],
    ] {
        let rig = Rig::new();
        let (code, _, err) = rig.run("local", &args, None);
        assert_eq!(code, 2, "{args:?}");
        assert!(err.contains("--isolated is for one prompt"), "{err}");
        assert!(rig.http.requests().is_empty());
    }
    let rig = Rig::new();
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: rig.http.clone(),
        cancel: cancel(),
        default_home: rig.home.path().into(),
        retry: Some(rig.retry.clone()),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args: Vec<String> = ["acp", "--isolated"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let code = cli::run(&args, &mut deps, &mut out, &mut err);
    assert_eq!(code, 2, "{}", String::from_utf8_lossy(&err));
    assert!(String::from_utf8_lossy(&err).contains("--isolated is for one prompt"));
}
