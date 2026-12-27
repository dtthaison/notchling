use super::*;
use notchling_engine::catalog::acp_options::{EFFORT_IDS, MODEL_ID};

const OPTION_WAIT: Duration = Duration::from_secs(10);
const OPTION_LOOK: Duration = Duration::from_millis(20);
const NO_FOLDER_HERE: &str =
    "Antigravity is set to its sidecar, which starts sessions in a folder of its own. Choose another channel for Antigravity in Settings to start one in this folder.";

fn on(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool) == Some(true)
}

fn picked<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(v)) if !v.is_empty() => Ok(Some(v)),
        Some(_) => Err(bad(format!("{key} is text"))),
    }
}

impl AgyOps {
    pub(super) fn start_new(&self, args: &Value, text: &str) -> Result<Value, ApiError> {
        let folder = self.new_folder(args)?;
        let (check, wait) = (on(args, "check"), on(args, "wait"));
        if self.sidecar_chosen() {
            if check || wait {
                return Err(bad(NO_FOLDER_HERE).with_data(json!({"why": CHANNEL_WHY})));
            }
            return self.sidecar_start(args, text);
        }
        let (model, effort) = (picked(args, "model")?, picked(args, "effort")?);
        if check {
            return match self.setup.binary {
                Some(_) => Ok(json!({"checked": true})),
                None => Err(failed(agy::runner::NO_BINARY).with_reason("not_installed")),
            };
        }
        let limit = match args.get("draft") {
            Some(Value::String(_)) => self.setup.slow_start_wait,
            _ if wait => self.setup.slow_start_wait,
            _ => self.setup.start_wait,
        };
        let started = self.runner.start(&folder, limit);
        self.settle();
        let session = started.map_err(run_error)?;
        for (ids, value) in [(&[MODEL_ID][..], model), (&EFFORT_IDS[..], effort)] {
            let Some(value) = value else {
                continue;
            };
            if let Err(refused) = self.set_first(&session, ids, value) {
                self.runner.close(&session);
                return Err(refused);
            }
        }
        lock(&self.shared.started).insert(
            session.clone(),
            Started {
                name: summaries::title(text),
                folder: folder.clone(),
                at: now_secs(),
            },
        );
        let sent = self.runner.prompt(&session, text, &folder);
        self.settle();
        sent.map_err(run_error)?;
        Ok(json!({"id": row_id(&session), "sent": true}))
    }

    fn new_folder(&self, args: &Value) -> Result<String, ApiError> {
        let folder =
            text_arg(args, "draft_folder").map_err(|_| bad("id or draft_folder is needed"))?;
        let path = Path::new(folder);
        let gone = || bad("draft_folder is an absolute path to a folder that exists");
        if !path.is_absolute() || !path.is_dir() {
            return Err(gone());
        }
        let real = std::fs::canonicalize(path).map_err(|_| gone())?;
        if broad_folder(&real, &self.setup.home) {
            return Err(bad(
                "a new session never starts in the root or the home folder",
            ));
        }
        Ok(folder.to_string())
    }

    fn set_first(&self, session: &str, ids: &[&str], value: &str) -> Result<(), ApiError> {
        let found = || {
            let config = self.runner.config(session);
            config.into_iter().find(|o| ids.contains(&o.id.as_str()))
        };
        let option = found()
            .ok_or_else(|| bad(format!("This Antigravity offers no {} to pick.", ids[0])))?;
        if option.current == value {
            return Ok(());
        }
        self.runner
            .set_option(session, &option.id, value)
            .map_err(run_error)?;
        let end = Instant::now() + OPTION_WAIT;
        while Instant::now() < end {
            if found().is_some_and(|o| o.current == value) {
                return Ok(());
            }
            std::thread::sleep(OPTION_LOOK);
        }
        Err(failed(format!("Antigravity didn't take {value}.")))
    }
}

#[cfg(test)]
#[path = "start_tests.rs"]
mod tests;
