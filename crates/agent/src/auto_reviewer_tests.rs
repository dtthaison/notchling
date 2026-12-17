use super::*;
use crate::provider::{Completion, Delta, ModelEntry, ProviderError};

enum Script {
    Text(&'static str),
    Fail,
    Hang,
}

struct Fake {
    script: Script,
    seen: std::sync::Mutex<Vec<ChatRequest>>,
}

impl Fake {
    fn new(script: Script) -> Arc<Fake> {
        Arc::new(Fake {
            script,
            seen: Default::default(),
        })
    }
}

impl Provider for Fake {
    fn complete(
        &self,
        request: &ChatRequest,
        cancel: &Arc<AtomicBool>,
        _on_delta: &mut dyn FnMut(Delta),
    ) -> Result<Completion, ProviderError> {
        self.seen.lock().unwrap().push(request.clone());
        match self.script {
            Script::Text(text) => Ok(Completion {
                text: text.to_string(),
                ..Completion::default()
            }),
            Script::Fail => Err(ProviderError::Status {
                code: 500,
                message: "server error".into(),
            }),
            Script::Hang => {
                while !cancel.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(ProviderError::Cancelled)
            }
        }
    }

    fn models(&self, _cancel: &Arc<AtomicBool>) -> Result<Vec<ModelEntry>, ProviderError> {
        Ok(Vec::new())
    }
}

fn review_of(input: &str) -> Review<'_> {
    Review {
        tool: "Bash",
        detail: "npm install [without sandbox]",
        input,
    }
}

#[test]
fn the_reviewer_sends_one_short_request_and_reads_the_verdict() {
    let fake = Fake::new(Script::Text(
        "{\"decision\": \"allow\", \"reason\": \"Installs the project's dependencies.\"}",
    ));
    let reviewer = ChatReviewer::new(fake.clone(), "small-model");
    let ruling = reviewer
        .review(&review_of("{\"command\":\"npm install\"}"))
        .unwrap();
    assert_eq!(
        ruling,
        Ruling::Allow("Installs the project's dependencies.".into())
    );
    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].model, "small-model");
    assert!(seen[0].tools.is_empty());
    assert_eq!(seen[0].messages[0].content, SYSTEM);
    assert!(seen[0].messages[1].content.contains("npm install"));
}

#[test]
fn a_fenced_verdict_is_read() {
    let fake = Fake::new(Script::Text(
        "```json\n{\"decision\":\"deny\",\"reason\":\"Deletes the home folder.\"}\n```",
    ));
    let ruling = ChatReviewer::new(fake, "m")
        .review(&review_of("{}"))
        .unwrap();
    assert_eq!(ruling, Ruling::Deny("Deletes the home folder.".into()));
}

#[test]
fn an_unparsable_answer_is_an_error() {
    for text in [
        "Sure, this looks fine.",
        "{\"decision\": \"maybe\"}",
        "{\"verdict\": \"allow\"}",
        "I think {\"decision\": \"allow\"} is right",
        "",
    ] {
        let fake = Fake::new(Script::Text(text));
        assert!(
            ChatReviewer::new(fake, "m")
                .review(&review_of("{}"))
                .is_err(),
            "{text}"
        );
    }
}

#[test]
fn a_provider_error_is_an_error() {
    let fake = Fake::new(Script::Fail);
    let error = ChatReviewer::new(fake, "m")
        .review(&review_of("{}"))
        .unwrap_err();
    assert!(error.contains("server error"), "{error}");
}

#[test]
fn a_slow_reviewer_times_out_and_is_cancelled() {
    let fake = Fake::new(Script::Hang);
    let started = std::time::Instant::now();
    let error = ChatReviewer::new(fake, "m")
        .with_timeout(Duration::from_millis(50))
        .review(&review_of("{}"))
        .unwrap_err();
    assert!(error.contains("no answer"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn long_arguments_are_cut() {
    let fake = Fake::new(Script::Text("{\"decision\":\"ask\",\"reason\":\"\"}"));
    let long = "x".repeat(INPUT_MAX * 2);
    ChatReviewer::new(fake.clone(), "m")
        .review(&review_of(&long))
        .unwrap();
    let seen = fake.seen.lock().unwrap();
    assert!(seen[0].messages[1].content.len() < INPUT_MAX + 200);
}

#[test]
fn the_choice_comes_from_the_agent_home_and_flags_win() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Choice::from_home(dir.path()), Choice::default());
    std::fs::write(
        dir.path().join("settings.json"),
        r#"{"permissions":{"allow":[]},"reviewer":{"endpoint":"gpu","model":"qwen-small"}}"#,
    )
    .unwrap();
    let saved = Choice::from_home(dir.path());
    assert_eq!(saved.endpoint.as_deref(), Some("gpu"));
    assert_eq!(saved.model.as_deref(), Some("qwen-small"));
    let flags = Choice {
        endpoint: None,
        model: Some("other".into()),
    };
    let chosen = saved.over(&flags);
    assert_eq!(chosen.endpoint.as_deref(), Some("gpu"));
    assert_eq!(chosen.model.as_deref(), Some("other"));
}

#[test]
fn a_damaged_settings_file_chooses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), "{oops").unwrap();
    assert_eq!(Choice::from_home(dir.path()), Choice::default());
}
